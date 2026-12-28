//! [`Judge`]: the rules that say what one head proves about one transaction.

use std::collections::HashSet;

use super::chain_reads::ChainReads;
use crate::{
	coinage::{Asset, Exponent, Snapshot, chain::AliasState, registration::RecordFacts},
	durable::DurableTxId,
	runtime::membership::MemberInclusion,
};

/// What one head proves about one transaction. It can prove neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proof {
	/// The transaction took effect.
	pub completed: bool,
	/// The transaction did not take effect.
	pub not_completed: bool,
}

/// What the rules take from the store and the clock. It is the same for both heads.
pub struct StoredEvidence<'a> {
	/// The ledger.
	pub view: &'a Snapshot,
	/// The transactions that created an input for good, see `read_settled_mints`.
	pub settled_mints: HashSet<DurableTxId>,
	/// The transactions whose loaded entries the chain must still list, see
	/// `find_young_records`.
	pub young_records: HashSet<DurableTxId>,
	/// The current time, in Unix seconds.
	pub now: u64,
}

/// Judges one transaction at one head.
pub struct Judge<'a> {
	/// The transaction.
	pub facts: &'a RecordFacts,
	/// What the store says.
	pub evidence: &'a StoredEvidence<'a>,
	/// What the head shows for its inputs and outputs.
	pub reads: &'a ChainReads,
}

/// Whether the head shows an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
	/// It is there, with the denomination that the ledger knows.
	Present,
	/// It is not there.
	Absent,
	/// The read failed, or the chain shows another denomination. This proves nothing.
	Unknown,
}

impl Judge<'_> {
	/// What the head proves.
	pub fn proof(&self) -> Proof {
		Proof { completed: self.is_completed(), not_completed: self.is_not_completed() }
	}

	fn is_completed(&self) -> bool {
		let inputs = &self.facts.assets.inputs;
		let has_unloaded_input = inputs.iter().any(|input| self.is_unloaded(input));
		let are_inputs_spent =
			!inputs.is_empty() && inputs.iter().all(|input| self.is_settled_and_gone(input));
		self.shows_an_output() || has_unloaded_input || are_inputs_spent || self.is_output_spent()
	}

	fn is_not_completed(&self) -> bool {
		let assets = &self.facts.assets;
		!self.may_have_failed_dispatch() &&
			(assets.inputs.iter().any(|input| self.is_unspent(input)) ||
				assets.outputs.iter().any(|output| self.was_never_created(output)) ||
				self.has_failed_mint())
	}

	/// Whether the head shows an output, which only this transaction creates.
	fn shows_an_output(&self) -> bool {
		let mut outputs = self.facts.assets.outputs.iter();
		outputs.any(|output| self.shown(output) == Shown::Present)
	}

	/// Whether a transaction that spends an output succeeded finally.
	fn is_output_spent(&self) -> bool {
		let registrations = self.evidence.view.registrations();
		let outputs = self.facts.assets.outputs.iter();
		let mut consumers = outputs.flat_map(|output| registrations.consumers(output));
		consumers.any(RecordFacts::has_finally_succeeded)
	}

	/// Whether the coin `input` existed for good and is gone. This transaction has spent
	/// it then, because the layer never handed out its secret, and no other transaction
	/// of the layer may take it.
	fn is_settled_and_gone(&self, input: &Asset) -> bool {
		let view = self.evidence.view;
		let mint = view.registrations().creator(input);
		let is_settled =
			mint.is_some_and(|mint| self.evidence.settled_mints.contains(&mint.record));
		matches!(input, Asset::Coin { .. }) &&
			view.disclosure(input).is_none() &&
			is_settled &&
			self.shown(input) == Shown::Absent
	}

	/// Whether a coin input may be locked by a failed dispatch of this transaction. Its
	/// block can still be found, and it tells more than the coin. The lock ends, so this
	/// holds the answer back only for a time. A failed unload leaves nothing on its
	/// entries, so it counts as one that never reached a block.
	fn may_have_failed_dispatch(&self) -> bool {
		let mut coins = self.facts.assets.inputs.iter().filter(|input| !input.is_entry());
		coins.any(|coin| match self.shown(coin) {
			Shown::Present => self.is_locked(coin),
			Shown::Absent => false,
			Shown::Unknown => true,
		})
	}

	fn is_locked(&self, coin: &Asset) -> bool {
		let on_chain = self.reads.coins.get(coin).copied().flatten();
		let locked_until = on_chain.and_then(|coin| coin.locked_until);
		locked_until.is_some_and(|until| until > self.evidence.now)
	}

	/// Whether the head shows `input` unspent. A peer's coin and one that was handed out
	/// prove nothing. Somebody else has their key too, and can have spent the coin and
	/// sent another one to the same account.
	fn is_unspent(&self, input: &Asset) -> bool {
		let is_known_by_others = self.evidence.view.disclosure(input).is_some();
		let is_there = self.shown(input) == Shown::Present;
		match input {
			Asset::Coin { .. } => is_there && !is_known_by_others,
			Asset::Entry { .. } => is_there && !is_known_by_others && self.can_be_unloaded(input),
			Asset::PeerCoin(_) => false,
		}
	}

	/// Whether `output` is absent although nothing can have removed it.
	fn was_never_created(&self, output: &Asset) -> bool {
		let view = self.evidence.view;
		let must_be_listed = match output {
			Asset::Coin { .. } => true,
			Asset::Entry { .. } => self.evidence.young_records.contains(&self.facts.record),
			Asset::PeerCoin(_) => false,
		};
		let mut consumers = view.registrations().consumers(output);
		must_be_listed &&
			self.shown(output) == Shown::Absent &&
			view.disclosure(output).is_none() &&
			consumers.all(RecordFacts::has_failed)
	}

	/// Whether the transaction that creates an input failed for good. The input never
	/// existed then, so no block can hold this transaction.
	fn has_failed_mint(&self) -> bool {
		let registrations = self.evidence.view.registrations();
		let inputs = self.facts.assets.inputs.iter();
		let mut mints = inputs.filter_map(|input| registrations.creator(input));
		mints.any(RecordFacts::has_failed)
	}

	/// Whether the head shows `asset`. For an entry it is enough that the chain lists its
	/// key, whether or not it was unloaded.
	fn shown(&self, asset: &Asset) -> Shown {
		let on_chain: Option<Option<i8>> = match asset {
			Asset::Entry { .. } => self.reads.loaded_exponents.get(asset).copied(),
			Asset::Coin { .. } | Asset::PeerCoin(_) => {
				self.reads.coins.get(asset).map(|coin| coin.map(|coin| coin.value))
			},
		};
		let record = self.evidence.view.asset(asset);
		let expected: Option<i8> = record.map(|record| Exponent::to_chain(record.exponent));
		match on_chain {
			None => Shown::Unknown,
			Some(None) => Shown::Absent,
			Some(found) if found == expected => Shown::Present,
			Some(Some(_)) => Shown::Unknown,
		}
	}

	/// Whether an unload has consumed `entry`.
	fn is_unloaded(&self, entry: &Asset) -> bool {
		let on_chain = self.reads.entries.get(entry);
		on_chain.is_some_and(|entry| entry.alias == Some(AliasState::Unloaded))
	}

	/// Whether no unload has consumed `entry`. An onboarding entry was never in a ring, so
	/// none can have. For a suspended entry the chain keeps no ring to look its alias up
	/// in, so it may have been unloaded before.
	fn can_be_unloaded(&self, entry: &Asset) -> bool {
		let Some(on_chain) = self.reads.entries.get(entry) else { return false };
		match on_chain.inclusion {
			Some(MemberInclusion::Onboarding) => true,
			Some(MemberInclusion::Included { .. }) => on_chain.alias != Some(AliasState::Unloaded),
			Some(MemberInclusion::Suspended) | None => false,
		}
	}
}
