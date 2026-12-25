//! [`Judge`]: the oracle's rules for one record at one head.

use std::collections::HashMap;

use super::{asset_keys::ChainKeys, chain_reads::ChainReads};
use crate::{
	coinage::{
		Asset, Snapshot, assembly::chain_exponent, chain::ChainCoin, registration::RecordFacts,
	},
	durable::{DurableTxId, Window},
};

/// What one head proves about one record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proof {
	/// The transaction took effect.
	pub completed: bool,
	/// The transaction did not take effect.
	pub not_completed: bool,
}

/// The validity windows of the mints of a pass's inputs.
pub struct MintWindows {
	/// The window of each record that finally minted an input.
	pub windows: HashMap<DurableTxId, Window>,
	/// The finalized head's number.
	pub finalized: u64,
}

impl MintWindows {
	/// Whether the window of `mint` is closed at the finalized head: one
	/// block past its death, as the durability layer closes a window.
	fn is_closed(&self, mint: DurableTxId) -> bool {
		self.windows.get(&mint).is_some_and(|window| self.finalized > window.death())
	}
}

/// The oracle's rules for one record at one head.
pub struct Judge<'a> {
	/// The record.
	pub facts: &'a RecordFacts,
	/// The ledger.
	pub view: &'a Snapshot,
	/// The keys of its assets.
	pub keys: &'a ChainKeys,
	/// What the head shows for them.
	pub reads: &'a ChainReads,
	/// The current time, in Unix seconds.
	pub now: u64,
	/// The validity windows of the mints of its inputs.
	pub mint_windows: &'a MintWindows,
	/// Whether no ring that the record loaded an entry into can have been cleaned
	/// up yet. An entry that the chain does not list was never loaded then.
	pub is_young: bool,
}

impl Judge<'_> {
	/// What the head proves.
	pub fn proof(&self) -> Proof {
		Proof { completed: self.is_completed(), not_completed: self.is_not_completed() }
	}

	/// The coin at `asset`'s account: some(some) present with the expected
	/// exponent, some(none) absent, none when unknown.
	fn coin(&self, asset: &Asset) -> Option<Option<ChainCoin>> {
		let account = self.keys.accounts.get(asset)?;
		let found = *self.reads.coins.as_ref()?.get(account)?;
		match found {
			Some(coin) if Some(coin.value) == self.expected_exponent(asset) => Some(Some(coin)),
			Some(_) => None,
			None => Some(None),
		}
	}

	fn expected_exponent(&self, asset: &Asset) -> Option<i8> {
		self.view.asset(asset).map(|record| chain_exponent(record.exponent))
	}

	/// The exponent that `entry` was loaded under: some(none) when the chain does
	/// not list it, none when unknown.
	fn loaded_exponent(&self, entry: &Asset) -> Option<Option<i8>> {
		let member = self.keys.entries.get(entry)?.member;
		self.reads.members.as_ref()?.get(&member).copied()
	}

	fn is_member(&self, entry: &Asset) -> bool {
		let loaded = self.loaded_exponent(entry).flatten();
		loaded.is_some() && loaded == self.expected_exponent(entry)
	}

	/// Whether `entry`'s alias is unloaded; none when unknown.
	fn alias_unloaded(&self, entry: &Asset) -> Option<bool> {
		self.reads.unloaded.get(entry).copied()
	}

	fn is_completed(&self) -> bool {
		let inputs = &self.facts.assets.inputs;
		let has_unloaded_input =
			inputs.iter().any(|input| self.alias_unloaded(input) == Some(true));
		let are_inputs_spent =
			!inputs.is_empty() && inputs.iter().all(|input| self.is_settled_and_gone(input));
		self.shows_an_output() || has_unloaded_input || are_inputs_spent || self.is_output_spent()
	}

	/// Whether the head shows an asset that only this record creates.
	fn shows_an_output(&self) -> bool {
		self.facts.assets.outputs.iter().any(|output| match output {
			Asset::Entry { .. } => self.is_member(output),
			Asset::Coin { .. } | Asset::PeerCoin(_) => matches!(self.coin(output), Some(Some(_))),
		})
	}

	/// Whether a transaction that spends an output finally succeeded.
	fn is_output_spent(&self) -> bool {
		let outputs = &self.facts.assets.outputs;
		let mut consumers =
			outputs.iter().flat_map(|output| self.view.registrations().consumers(output));
		consumers.any(RecordFacts::has_finally_succeeded)
	}

	/// Whether the coin `input` existed for good and is gone, so this record spent
	/// it. This holds for a coin this layer minted, never disclosed, whose minter
	/// succeeded finally and whose minter's window is closed.
	fn is_settled_and_gone(&self, input: &Asset) -> bool {
		let mint = self.view.registrations().creator(input);
		let is_mint_settled = mint.is_some_and(|mint| {
			mint.has_finally_succeeded() && self.mint_windows.is_closed(mint.record)
		});
		matches!(input, Asset::Coin { .. }) &&
			self.view.mark(input).is_none() &&
			is_mint_settled &&
			matches!(self.coin(input), Some(None))
	}

	fn is_not_completed(&self) -> bool {
		let assets = &self.facts.assets;
		!self.may_have_failed_dispatch() &&
			(assets.inputs.iter().any(|input| self.is_unspent(input)) ||
				assets.outputs.iter().any(|output| self.was_never_created(output)) ||
				self.has_failed_mint())
	}

	/// Whether a coin input may be locked by a failed dispatch of this record. The
	/// block search can still find out then. The lock ends, so this holds the answer
	/// back only for a time. A failed dispatch of an unload leaves nothing on its
	/// entries, so it counts as an unload that never reached a block.
	fn may_have_failed_dispatch(&self) -> bool {
		let is_unlocked = |coin: ChainCoin| coin.locked_until.is_none_or(|until| until <= self.now);
		let mut coins = self.facts.assets.inputs.iter().filter(|input| !input.is_entry());
		coins.any(|input| match self.coin(input) {
			Some(coin) => !coin.is_none_or(is_unlocked),
			None => true,
		})
	}

	/// Whether the head shows `input` unspent. A peer's coin and a disclosed one
	/// prove nothing, because somebody else holds their keys too.
	fn is_unspent(&self, input: &Asset) -> bool {
		if self.view.mark(input).is_some() {
			return false;
		}
		match input {
			Asset::PeerCoin(_) => false,
			Asset::Entry { .. } => {
				self.is_member(input) && self.alias_unloaded(input) == Some(false)
			},
			Asset::Coin { .. } => matches!(self.coin(input), Some(Some(_))),
		}
	}

	/// Whether `output` is absent although nothing can have removed it.
	fn was_never_created(&self, output: &Asset) -> bool {
		let mut consumers = self.view.registrations().consumers(output);
		let is_absent = match output {
			Asset::Coin { .. } => self.coin(output) == Some(None),
			Asset::Entry { .. } => self.is_young && self.loaded_exponent(output) == Some(None),
			Asset::PeerCoin(_) => false,
		};
		is_absent && self.view.mark(output).is_none() && consumers.all(RecordFacts::has_failed)
	}

	/// Whether the transaction that creates an input failed for good. The input
	/// never existed then, so no block can hold this record's transaction.
	fn has_failed_mint(&self) -> bool {
		let mut mints = self
			.facts
			.assets
			.inputs
			.iter()
			.filter_map(|input| self.view.registrations().creator(input));
		mints.any(RecordFacts::has_failed)
	}
}
