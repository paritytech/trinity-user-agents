//! [`Decision`]: what happens to one waiting transaction now.

use std::collections::HashMap;

use futures::future::join_all;

use super::{
	BuildRound,
	planned::{PlannedBuild, PlannedUnload},
};
use crate::{
	coinage::{
		Snapshot,
		ledger::Disclosure,
		plugins::CoinageWaitTag,
		record_params::{Call, RecordParams},
		registration::RecordFacts,
	},
	durable::{DeferredDurableTx, DurableTxId, GiveUpReason, Preparation, WaitCondition},
};

/// The policy's decision about one transaction.
pub enum Decision {
	/// It ends.
	End(EndReason),
	/// It waits.
	Wait(WaitCondition),
	/// It is built now.
	Build(Box<PlannedBuild>),
	/// It is built now if a free token can be picked for it.
	Unload(Box<PlannedUnload>),
}

/// Why the policy ends a transaction.
#[derive(derive_more::Display)]
pub enum EndReason {
	/// Only the registration writes the parameters, so they never become readable.
	#[display("its stored parameters do not decode")]
	UndecodableParams,
	/// The user cancelled its operation, or the caller of an export released it.
	#[display("its operation was cancelled or released")]
	Cancelled,
	/// It names no input, although its call needs one.
	#[display("it has no input")]
	NoInput,
	/// The layer can never spend a coin of another coinage instance.
	#[display("a coin belongs to another coinage instance")]
	OtherInstance,
	/// The coin that it waits for will never exist.
	#[display("the transaction that creates its coin failed")]
	MintFailed,
	/// An input did not come in time, or is gone.
	#[display("an input is missing after the deadline")]
	InputMissing,
	/// The key of a peer's coin was deleted, which happens at the end of its claim, or the
	/// key of an own coin cannot be derived.
	#[display("there is no key for its coin")]
	NoCoinKey,
	/// The rescue sweep has to unload its entries.
	#[display("the ring of its entries ends soon")]
	RingEndsSoon,
	/// No free unload token was left at its deadline.
	#[display("no free token is left for it at its deadline")]
	NoFreeToken,
	/// The top-up that it belongs to has ended.
	#[display("its deadline has passed")]
	TopUpEnded,
	/// It may not wait, and its payer cannot sign or pay now.
	#[display("its payer cannot pay at the first look")]
	PayerCannotPay,
	/// The signer of a top-up's payer does not want to sign.
	#[display("its payer declined to sign")]
	PayerDeclined,
	/// Its call does not fit its inputs and outputs. No later build can change that, and it
	/// would hold its inputs for ever.
	#[display("it was planned wrongly")]
	WronglyPlanned,
}

impl Decision {
	/// The transaction waits for nothing that anyone signals.
	pub fn ask_again() -> Self {
		Self::Wait(WaitCondition::AskAgain)
	}

	/// The transaction waits because the core contradicts itself: `finding` cannot be. It is
	/// logged as an error, and the transaction is asked about again.
	pub fn wait_after_contradiction(record: DurableTxId, finding: &'static str) -> Self {
		tracing::error!(id = record.0, finding, "a coinage transaction cannot be decided");
		Self::ask_again()
	}

	/// The transaction waits until `tag` is fired.
	pub fn wait_for(tag: CoinageWaitTag) -> Self {
		Self::Wait(WaitCondition::Tag(tag.into()))
	}
}

/// The decisions about a batch, by what has to be done next.
#[derive(Default)]
pub struct DecidedBatch {
	/// The transactions that end or wait.
	pub answers: HashMap<DurableTxId, Preparation>,
	/// The transactions that are built.
	pub builds: Vec<PlannedBuild>,
	/// The unloads that a token has to be picked for.
	pub unloads: Vec<PlannedUnload>,
}

impl BuildRound {
	/// Decides each transaction of `batch` from itself, all at the same time.
	pub async fn decide_batch(&self, batch: &[DeferredDurableTx]) -> DecidedBatch {
		let decisions = join_all(batch.iter().map(|waiting| self.decide(waiting))).await;
		let mut decided = DecidedBatch::default();
		for (waiting, decision) in batch.iter().zip(decisions) {
			match decision {
				Decision::End(reason) => {
					let ended = end_transaction(waiting.id, reason, &self.view);
					decided.answers.insert(waiting.id, ended);
				},
				Decision::Wait(condition) => {
					decided.answers.insert(waiting.id, Preparation::Wait(condition));
				},
				Decision::Build(planned) => decided.builds.push(*planned),
				Decision::Unload(planned) => decided.unloads.push(*planned),
			}
		}
		decided
	}

	async fn decide(&self, waiting: &DeferredDurableTx) -> Decision {
		let Some(facts) = self.view.registrations().record(waiting.id) else {
			return Decision::ask_again();
		};
		let Some(params) = RecordParams::from_params(&waiting.plan.params) else {
			return Decision::End(EndReason::UndecodableParams);
		};
		if is_cancelled(facts, &self.view) {
			return Decision::End(EndReason::Cancelled);
		}
		match params.call() {
			Call::Split | Call::Transfer | Call::Recycle => {
				self.decide_coin_spend(facts, params).await
			},
			Call::UnloadToCoins | Call::UnloadToExternal(_) => {
				self.decide_unload(facts, params).await
			},
			Call::Load(payer) => self.decide_load(facts, params, payer).await,
		}
	}

	/// Whether `facts` creates coins of an export that its caller has not committed yet.
	/// The payee has no keys then, and the caller can still release the export.
	pub fn awaits_commit(&self, facts: &RecordFacts) -> bool {
		let mut disclosures =
			facts.assets.outputs.iter().filter_map(|output| self.view.disclosure(output));
		disclosures.any(|disclosure| disclosure == Disclosure::Uncommitted)
	}
}

/// Whether the operation of `facts` was cancelled or released.
pub fn is_cancelled(facts: &RecordFacts, view: &Snapshot) -> bool {
	let operation = view.operation(&facts.operation);
	operation.is_some_and(|operation| operation.cancel_requested || operation.released)
}

/// The answer that ends the transaction `record`. Logs the reason, without a key, an
/// account or an amount.
pub fn end_transaction(record: DurableTxId, reason: EndReason, view: &Snapshot) -> Preparation {
	let facts = view.registrations().record(record);
	let operation = facts.and_then(|facts| view.operation(&facts.operation));
	let kind = operation.map(|operation| operation.kind);
	tracing::warn!(id = record.0, ?kind, %reason, "a coinage transaction is given up");
	Preparation::GiveUp(GiveUpReason::default())
}
