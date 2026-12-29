//! [`Judge`]: the rules that say what one head proves about one transaction.

use super::{evidence::StoredEvidence, head_reads::HeadReads};
use crate::{
	coinage::{Asset, chain::AliasState, registration::RecordFacts},
	runtime::membership::MemberInclusion,
};

/// What one head proves about one transaction. It can prove neither.
#[derive(Clone, Copy)]
pub struct Proof {
	/// The transaction took effect.
	pub completed: bool,
	/// The transaction did not take effect until this head. It can still do so in a later
	/// block. The durability layer ends it only when its validity window has closed as well.
	pub not_completed: bool,
}

/// Judges one transaction at one head.
pub struct Judge<'a> {
	/// The transaction.
	pub facts: &'a RecordFacts,
	/// What the store says.
	pub evidence: &'a StoredEvidence<'a>,
	/// What the head shows for its inputs and outputs.
	pub reads: &'a HeadReads,
}

/// Whether the head shows an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
	/// It is there, with the denomination that the ledger knows.
	Present,
	/// It is not there.
	Absent,
	/// Another coin is at its account, or another entry was loaded with its key. It has
	/// another denomination or belongs to another coinage instance. Somebody else may have
	/// put it there. Or our claim moved it there, after the payer had exchanged the coin that
	/// the ledger expects. Nobody can tell which, so it proves nothing.
	Other,
	/// It could not be read, or the ledger does not know its denomination. So nobody can say
	/// whether what is there is the asset.
	Unknown,
}

impl Judge<'_> {
	/// What the head proves.
	pub fn proof(&self) -> Proof {
		Proof { completed: self.is_completed(), not_completed: self.is_not_completed() }
	}

	fn is_completed(&self) -> bool {
		self.shows_an_output() ||
			self.has_unloaded_an_input() ||
			self.has_spent_all_inputs() ||
			self.is_an_output_spent()
	}

	fn is_not_completed(&self) -> bool {
		!self.may_have_failed_dispatch() &&
			(self.shows_an_unspent_input() ||
				self.lacks_an_output_it_must_show() ||
				self.has_failed_mint())
	}

	/// Whether the head shows an output, which only this transaction creates.
	fn shows_an_output(&self) -> bool {
		let mut outputs = self.facts.assets.outputs.iter();
		outputs.any(|output| self.shown(output) == Shown::Present)
	}

	/// Whether the chain marks an input entry as unloaded. One entry is enough. Only an
	/// unload that succeeded marks an alias, and an entry is the input of at most one
	/// transaction that has not failed.
	fn has_unloaded_an_input(&self) -> bool {
		self.facts.assets.inputs.iter().any(|input| self.is_unloaded(input))
	}

	/// Whether every input is a coin that existed for good and is gone.
	fn has_spent_all_inputs(&self) -> bool {
		let inputs = &self.facts.assets.inputs;
		!inputs.is_empty() && inputs.iter().all(|input| self.is_settled_and_gone(input))
	}

	/// Whether a transaction that spends an output succeeded finally.
	fn is_an_output_spent(&self) -> bool {
		let registrations = self.evidence.view.registrations();
		let outputs = self.facts.assets.outputs.iter();
		let mut consumers = outputs.flat_map(|output| registrations.consumers(output));
		consumers.any(RecordFacts::has_finally_succeeded)
	}

	fn shows_an_unspent_input(&self) -> bool {
		self.facts.assets.inputs.iter().any(|input| self.is_unspent(input))
	}

	fn lacks_an_output_it_must_show(&self) -> bool {
		self.facts.assets.outputs.iter().any(|output| self.was_never_created(output))
	}

	/// Whether the transaction that creates an input failed for good. The input never
	/// existed then, so no block can hold this transaction.
	fn has_failed_mint(&self) -> bool {
		let registrations = self.evidence.view.registrations();
		let inputs = self.facts.assets.inputs.iter();
		let mut mints = inputs.filter_map(|input| registrations.creator(input));
		mints.any(RecordFacts::has_failed)
	}

	/// Whether a coin input may be locked by a failed dispatch of this transaction. Its
	/// block can still be found, and it tells more than the coin. The lock ends, so this
	/// holds the answer back only for a time.
	///
	/// A failed unload leaves nothing on its entries. So it counts as one that never reached
	/// a block, also while the app is open and nobody saw its block.
	fn may_have_failed_dispatch(&self) -> bool {
		let mut coins = self.facts.assets.inputs.iter().filter(|input| !input.is_entry());
		coins.any(|coin| self.may_be_locked(coin))
	}

	fn may_be_locked(&self, coin: &Asset) -> bool {
		match self.reads.coins.get(coin) {
			// Nobody knows what is at the account.
			None => true,
			Some(None) => false,
			// A failed dispatch leaves the coin that it wanted to spend, and not another one.
			Some(Some(_)) if self.shown(coin) == Shown::Other => false,
			Some(Some(found)) => found.locked_until.is_some_and(|until| until > self.evidence.now),
		}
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

	/// Whether the head shows `asset`. For an entry it is enough that the chain lists its
	/// key, whether or not it was unloaded.
	fn shown(&self, asset: &Asset) -> Shown {
		match asset {
			Asset::Entry { .. } => match self.reads.loaded_entries.get(asset) {
				None => Shown::Unknown,
				Some(None) => Shown::Absent,
				Some(Some(found)) => self.compare(asset, found.instance, found.exponent),
			},
			Asset::Coin { .. } | Asset::PeerCoin(_) => match self.reads.coins.get(asset) {
				None => Shown::Unknown,
				Some(None) => Shown::Absent,
				Some(Some(found)) => self.compare(asset, found.instance, found.value),
			},
		}
	}

	/// Whether something of `exponent` in `instance`, which the chain holds under the key of
	/// `asset`, is that asset. The ledger knows the denomination of the layer's own assets
	/// only, so for a peer's coin this is always unknown.
	fn compare(&self, asset: &Asset, instance: u32, exponent: i8) -> Shown {
		if instance != self.evidence.instance {
			return Shown::Other;
		}
		match self.evidence.view.asset(asset) {
			None => Shown::Unknown,
			Some(record) if record.exponent.to_chain() == exponent => Shown::Present,
			Some(_) => Shown::Other,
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
