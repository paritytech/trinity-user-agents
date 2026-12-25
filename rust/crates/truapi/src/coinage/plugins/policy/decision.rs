//! What happens to one waiting transaction: it is built, waits or ends
//! (invariant 5).

use std::collections::HashMap;

use super::{
	build::{BuildSource, EntryRing, PlannedBuild, PlannedUnload},
	retries::{Term, retry_for_attempt},
	round::Round,
};
use crate::{
	coinage::{
		Asset, Snapshot,
		assembly::Transaction,
		asset_reader::{AssetReader, UnloadedCounts},
		classification::is_left_to_rescue,
		input_state::{InputState, judge_inputs, stored_reads},
		ledger::{EntryRead, Mark, ReadOutcome, read_peer_secret},
		operation::OpKind,
		plugins::CoinageWaitTag,
		record_params::{Call, RecordParams},
		registration::RecordFacts,
	},
	durable::{DeferredDurableTx, WaitCondition},
};

/// The policy's decision about one transaction.
pub enum Decision {
	/// It ends.
	GiveUp,
	/// It waits.
	Wait(WaitCondition),
	/// It is built now.
	Build(Box<PlannedBuild>),
	/// It is built now if a free token can be picked for it.
	Unload(Box<PlannedUnload>),
}

impl Decision {
	/// The transaction waits for nothing that anyone signals.
	pub fn ask_again() -> Self {
		Self::Wait(WaitCondition::AskAgain)
	}

	/// The transaction waits until `tag` is fired.
	fn wait_for(tag: CoinageWaitTag) -> Self {
		Self::Wait(WaitCondition::Tag(tag.into()))
	}
}

/// What the state of its inputs means for a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputVerdict {
	/// Every input can be spent now, however late it is.
	Spendable,
	/// This input cannot be spent yet.
	WaitFor(Asset),
	/// The transaction ends, for this reason.
	End(&'static str),
}

/// The verdict on `inputs` at `proven_time` (see [`Round`]). A transaction ends
/// when its deadline has passed and an input is absent. `inputs` must come from a
/// read of the round's best block then.
pub fn input_verdict(inputs: &[(Asset, InputState)], term: Term, proven_time: u64) -> InputVerdict {
	let any_is = |state: InputState| inputs.iter().any(|(_, input)| *input == state);
	if any_is(InputState::OtherInstance) {
		return InputVerdict::End("a coin belongs to another coinage instance");
	}
	let missing = inputs.iter().find(|(_, state)| *state != InputState::Usable);
	let Some((missing, _)) = missing else { return InputVerdict::Spendable };
	if term == Term::MintFailed {
		return InputVerdict::End("the transaction that creates its coin failed");
	}
	if term.has_passed(proven_time) && any_is(InputState::Absent) {
		return InputVerdict::End("an input is absent after the deadline");
	}
	InputVerdict::WaitFor(*missing)
}

impl Round {
	/// What happens to `waiting` now.
	pub async fn decide(&self, waiting: &DeferredDurableTx) -> Decision {
		let Some(facts) = self.view.registrations().record(waiting.id) else {
			return Decision::ask_again();
		};
		let Some(params) = RecordParams::from_params(&waiting.plan.params) else {
			return self.give_up(facts, "its stored parameters do not decode");
		};
		if is_cancelled(facts, &self.view) {
			return self.give_up(facts, "its operation was cancelled or released");
		}
		match params.call {
			Call::Load(payer) => self.decide_load(facts, params, payer).await,
			Call::Split |
			Call::Transfer |
			Call::Recycle |
			Call::UnloadToCoins |
			Call::UnloadToExternal(_) => self.decide_spend(facts, params).await,
		}
	}

	/// Ends the transaction `facts` and logs why. The log names no key, account or
	/// amount.
	pub fn give_up(&self, facts: &RecordFacts, reason: &'static str) -> Decision {
		let kind = self.view.operation(&facts.operation).map(|operation| operation.kind);
		tracing::warn!(id = facts.record.0, ?kind, reason, "a coinage transaction is given up");
		Decision::GiveUp
	}

	async fn decide_spend(&self, facts: &RecordFacts, params: RecordParams) -> Decision {
		if params.call.is_unload() && self.leaves_entries_to_rescue(facts) {
			return self.give_up(facts, "the ring of its entries ends soon");
		}
		let term = self.waiting_term(params.retry, facts);
		let reads = self.read_inputs(facts, params.call, term).await;
		let mut inputs = judge_inputs(&facts.assets.inputs, &reads, self.now, self.params());
		let ring = first_ring(&facts.assets.inputs, &reads);
		mark_entries_in_other_rings(ring, &mut inputs, &reads);
		match input_verdict(&inputs, term, self.proven_time) {
			InputVerdict::End(reason) => self.give_up(facts, reason),
			InputVerdict::WaitFor(input) => Decision::wait_for(CoinageWaitTag::Input(input)),
			InputVerdict::Spendable if self.awaits_commit(facts) => {
				Decision::wait_for(CoinageWaitTag::Commit(facts.operation.clone()))
			},
			InputVerdict::Spendable => self.plan_spend(facts, params, term, ring).await,
		}
	}

	/// Whether the rescue sweep has to move the entries of the waiting unload
	/// `facts`. The unload would hold them until their ring is gone.
	fn leaves_entries_to_rescue(&self, facts: &RecordFacts) -> bool {
		let operation = self.view.operation(&facts.operation);
		let is_rescue = operation.is_some_and(|operation| operation.kind == OpKind::Rescue);
		let mut in_ring =
			facts.assets.inputs.iter().filter_map(|entry| self.view.entry_in_ring(entry));
		!is_rescue && in_ring.any(|entry| is_left_to_rescue(entry, self.now, self.params()))
	}

	/// Whether the caller of an export has not committed it yet. Its payee has no
	/// keys then, and the export can still be released.
	fn awaits_commit(&self, facts: &RecordFacts) -> bool {
		let mut marks = facts.assets.outputs.iter().map(|output| self.view.mark(output));
		marks.any(|mark| mark == Some(Mark::Uncommitted))
	}

	/// What the chain shows for the inputs of `facts`.
	///
	/// Before the deadline the values F1 stored are enough. Once it has passed they
	/// are not, because they can be from before the app was closed, so the best
	/// block is read now. An unload reads it before each build. The chain checks an
	/// alias only at dispatch, where a failure still spends the free token.
	async fn read_inputs(
		&self,
		facts: &RecordFacts,
		call: Call,
		term: Term,
	) -> HashMap<Asset, ReadOutcome> {
		let inputs = &facts.assets.inputs;
		let stored = stored_reads(inputs, &self.view);
		let judged = judge_inputs(inputs, &stored, self.now, self.params());
		let looks_spendable = judged.iter().all(|(_, state)| *state == InputState::Usable);
		if !term.has_passed(self.proven_time) && !(call.is_unload() && looks_spendable) {
			return stored;
		}
		let reader = AssetReader {
			chain: &*self.deps.people,
			members: &*self.deps.members,
			people_genesis: self.deps.people_genesis,
			at: self.heads.best.hash,
			keys: &self.keys,
			view: &self.view,
			params: self.params(),
			unloaded_counts: UnloadedCounts::Skip,
		};
		reader.read(inputs).await
	}

	/// What happens to `unload`, which no free token is left for. Tokens come back
	/// with the next period, which can be after the deadline. Whoever waited for
	/// the unload has given it up then, so it must not land any more.
	pub fn decide_without_token(&self, unload: &PlannedUnload) -> Decision {
		let facts = self.view.registrations().record(unload.record);
		match facts.filter(|_| unload.term.has_passed(self.proven_time)) {
			Some(facts) => self.give_up(facts, "no free token is left for it at its deadline"),
			None => Decision::ask_again(),
		}
	}

	/// The build of `facts`, whose inputs are all there. `ring` is the ring of its
	/// entries.
	async fn plan_spend(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
		term: Term,
		ring: Option<u32>,
	) -> Decision {
		let Some(tx) = self.transaction(facts, params.call) else { return Decision::ask_again() };
		let retry = retry_for_attempt(params.retry, term, self.now);
		let (record, params) = (facts.record, RecordParams { retry, ..params });
		let Some(input) = tx.inputs.first().copied() else {
			return self.give_up(facts, "it has no input");
		};
		if params.call.is_unload() {
			let exponent = self.view.asset(&input).map(|entry| entry.exponent);
			let Some((exponent, ring)) = exponent.zip(ring) else { return Decision::ask_again() };
			let ring = EntryRing { exponent, ring };
			return Decision::Unload(Box::new(PlannedUnload { record, tx, params, ring, term }));
		}
		match self.coin_source(facts, &input).await {
			Ok(source) => Decision::Build(Box::new(PlannedBuild { record, tx, params, source })),
			Err(decision) => decision,
		}
	}

	/// The secret that signs for `coin`, or what happens to the transaction without
	/// it.
	async fn coin_source(
		&self,
		facts: &RecordFacts,
		coin: &Asset,
	) -> Result<BuildSource, Decision> {
		let Asset::PeerCoin(account) = *coin else {
			let own = self.keys.coin(coin).map(|(secret, _)| BuildSource::Coin(secret));
			return own.map_err(|_| self.give_up(facts, "its coin has no key"));
		};
		let claim = facts.operation.clone();
		let read = self.deps.store.read(move |conn| read_peer_secret(conn, &claim, &account));
		match read.await {
			Ok(Some(secret)) => Ok(BuildSource::Coin(secret)),
			Ok(None) => Err(self.give_up(facts, "the key of its coin is not stored")),
			Err(_) => Err(Decision::ask_again()),
		}
	}

	/// The transaction that `facts` records, from C1's rows and its call. None when
	/// the ledger does not know an output.
	pub fn transaction(&self, facts: &RecordFacts, call: Call) -> Option<Transaction> {
		let outputs = facts.assets.outputs.iter().map(|output| self.view.asset(output).copied());
		Some(Transaction {
			call,
			inputs: facts.assets.inputs.clone(),
			outputs: outputs.collect::<Option<_>>()?,
		})
	}
}

/// Whether the operation of `facts` was cancelled or released.
pub fn is_cancelled(facts: &RecordFacts, view: &Snapshot) -> bool {
	let operation = view.operation(&facts.operation);
	operation.is_some_and(|operation| operation.cancel_requested || operation.released)
}

/// The ring that `reads` show for the first entry of `inputs`.
fn first_ring(inputs: &[Asset], reads: &HashMap<Asset, ReadOutcome>) -> Option<u32> {
	inputs.iter().find_map(|input| included_ring(reads.get(input)?))
}

fn included_ring(read: &ReadOutcome) -> Option<u32> {
	match read {
		ReadOutcome::Entry(EntryRead::Included(entry)) => Some(entry.ring),
		_ => None,
	}
}

/// Marks each entry of `inputs` that is in another ring than `ring` as absent.
/// One unload proves all its entries in one ring, so it can never be built once
/// they are apart, and has to end at its deadline.
fn mark_entries_in_other_rings(
	ring: Option<u32>,
	inputs: &mut [(Asset, InputState)],
	reads: &HashMap<Asset, ReadOutcome>,
) {
	for (input, state) in inputs {
		let own_ring = reads.get(input).and_then(included_ring);
		if own_ring.is_some() && own_ring != ring {
			*state = InputState::Absent;
		}
	}
}
