//! What state each coin and entry of a purse is in.
//!
//! No asset has a stored status. [`classify_purse`] computes it each time from the
//! [`WalletFacts`]: the records that create and consume the asset, its disclosure
//! mark and observation, the policy and the time. An entry can become selectable by
//! the clock alone.

mod coins;
mod entries;
mod recycling;
mod shown_coin;
mod usage;

pub use coins::export_status;
pub use entries::{find_ready_time, is_left_to_rescue};
pub use shown_coin::{ShownCoin, classify_shown_coin, find_expected_coin};
pub use usage::is_settled;

use std::collections::HashSet;

use self::{coins::coin_state_without_recycling, entries::entry_state, recycling::find_due_coins};
use super::{
	Asset, ChainParams, PurseId, Snapshot, ledger::AssetRecord, operation::OpKey,
	tokens::UnloadQuota,
};

/// What the state of a wallet's assets is computed from.
#[derive(Clone, Copy)]
pub struct WalletFacts<'a> {
	/// The ledger, in one committed state.
	pub view: &'a Snapshot,
	/// The unload quota of the current period, or none while it is not known.
	pub quota: Option<&'a UnloadQuota>,
	/// The current time, in Unix seconds.
	pub now: u64,
	/// The limits of the chain and the configuration.
	pub params: &'a ChainParams,
}

/// What became of a coin. Where several variants fit, the one listed first counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoinClass {
	/// Its secret was handed out.
	Exported,
	/// The transaction that creates it failed, so its account was never funded.
	Void,
	/// A transaction that consumes it succeeded finally.
	Spent,
	/// It is an input of a transaction, of this operation, that has not failed.
	InUse(OpKey),
	/// The best block does not show it, and the transaction that creates it has not
	/// failed. A coin that somebody else has put at its account does not count. Nor does our
	/// own coin with another value than the ledger has, until the ledger is corrected.
	Minting,
	/// The best block shows it, and nothing consumes it. The transaction that creates
	/// it may not be final yet.
	Available,
	/// The best block does not show it, and no transaction of this layer can still
	/// bring it. Another device spent it, or it was imported or found and is not on
	/// chain, or its payer exchanged it for a coin of another instance.
	Gone,
}

/// What became of an entry. Where several variants fit, the one listed first counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryClass {
	/// The transaction that creates it failed.
	Void,
	/// A transaction that consumes it succeeded finally.
	Consumed,
	/// It is an input of a transaction, of this operation, that has not failed.
	InUse(OpKey),
	/// The chain marks it as unloaded, and no transaction of this layer unloaded it.
	/// Another device did.
	UnloadedElsewhere,
	/// Its ring reached its end while nothing had consumed the entry. Also an entry that
	/// was imported or found and is not on chain.
	Expired,
	/// The best block does not show it, and the transaction that creates it has not
	/// failed.
	Minting,
	/// The best block shows it, and nothing consumes it.
	Available,
}

/// The class of a coin or an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetClass {
	/// Of a coin.
	Coin(CoinClass),
	/// Of a recycler entry.
	Entry(EntryClass),
}

/// Why the policy keeps an asset from being spent, to gain privacy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldBack {
	/// The policy wants an entry to wait in its ring for some time, and that time has not
	/// passed yet.
	MinimumWait,
	/// No readiness rule holds, and none will by time alone.
	RingBelowThreshold,
	/// The recycling sweep takes it.
	RecycleDue,
}

/// Why an asset cannot be spent yet, whatever the policy says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arriving {
	/// No read of it has returned.
	NeverObserved,
	/// The best block does not show it yet, or its key is in no ring yet.
	Minting,
	/// A chain lock has not elapsed.
	Locked,
	/// Its key is not yet included in its ring's root.
	NotIncluded,
	/// Its ring is within the rescue margin of expiry.
	RescueMargin,
	/// The coin is at or past the age cutoff.
	AgeCutoff,
}

/// Whether an asset may be selected now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selectability {
	/// It may.
	Now,
	/// The policy keeps it back.
	HeldBack(HeldBack),
	/// It cannot be spent yet.
	Arriving(Arriving),
	/// Its class is neither `Minting` nor `Available`, so it counts in no balance.
	Never,
}

/// What became of a coin whose secret was handed out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ExportStatus {
	/// The transaction that creates it is not final yet, whether or not the best block
	/// shows the coin.
	NotYetMinted,
	/// Nobody has moved it.
	AwaitingPayee,
	/// The payee moved it.
	Claimed {
		/// Whether that is final.
		stable: bool,
	},
	/// A reclaim of this layer moved it back.
	Reclaimed {
		/// Whether that is final.
		stable: bool,
	},
	/// The transaction that creates it failed, so the secret controls nothing.
	NeverMinted,
}

/// The state of one asset.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AssetState {
	class: AssetClass,
	selectability: Selectability,
}

/// An asset of a purse and its state. Only [`classify_purse`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassifiedAsset {
	record: AssetRecord,
	state: AssetState,
}

impl ClassifiedAsset {
	/// The coin or entry.
	pub fn record(&self) -> &AssetRecord {
		&self.record
	}

	/// What became of it.
	pub fn class(&self) -> &AssetClass {
		&self.state.class
	}

	/// Whether it may be selected now.
	pub fn selectability(&self) -> Selectability {
		self.state.selectability
	}
}

/// The state of every asset of `purse`.
///
/// Which coins are due for recycling depends on the whole purse. So the states of
/// a purse are computed together, and the due coins only once.
pub fn classify_purse(facts: WalletFacts<'_>, purse: PurseId) -> Vec<ClassifiedAsset> {
	let mut assets = classify_without_recycling(facts, purse);
	let due_coins: HashSet<Asset> = find_due_coins(&assets, facts).into_iter().collect();
	for ClassifiedAsset { record, state } in &mut assets {
		if state.selectability == Selectability::Now && due_coins.contains(&record.asset) {
			state.selectability = Selectability::HeldBack(HeldBack::RecycleDue);
		}
	}
	assets
}

/// The coins of `purse` that the policy wants recycled now, in the order the recycling sweep
/// takes them. While the unload quota is not known, the sweep takes only those at the age cutoff.
/// A coin inside a chain lock or at the age cutoff can be among them.
pub fn coins_due_for_recycling(facts: WalletFacts<'_>, purse: PurseId) -> Vec<Asset> {
	find_due_coins(&classify_without_recycling(facts, purse), facts)
}

/// The state that every asset of `purse` would have if no coin were due for
/// recycling.
fn classify_without_recycling(facts: WalletFacts<'_>, purse: PurseId) -> Vec<ClassifiedAsset> {
	let classify = |record: &AssetRecord| {
		let asset = &record.asset;
		let state = if asset.is_entry() {
			entry_state(asset, facts)
		} else {
			coin_state_without_recycling(asset, facts)
		};
		ClassifiedAsset { record: *record, state }
	};
	facts.view.assets(purse).map(classify).collect()
}

#[cfg(test)]
mod tests;
