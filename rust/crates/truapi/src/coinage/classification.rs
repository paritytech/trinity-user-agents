//! What state each coin and entry of a purse is in, computed from one snapshot, the
//! current time, the unload quota and the chain parameters.
//!
//! No asset has a stored status. Its state is computed from facts that each
//! have one owner: the records that create and consume it, its disclosure mark
//! and observation, and the policy. [`classify_purse`] computes it at every read,
//! because an entry can become selectable by the clock alone.

mod coins;
mod entries;
mod recycling;
mod usage;

pub use coins::export_status;
pub use recycling::coins_due_for_recycling;

use std::collections::HashSet;

use self::{
	coins::{coin_class, coin_selectability},
	entries::{EntryState, entry_state},
};
use super::{
	Asset, ChainParams, PurseId, Snapshot, ledger::AssetRecord, operation::OpKey,
	tokens::UnloadQuota,
};

/// A coin's class: the first line that applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoinClass {
	/// Its secret was handed out.
	Exported,
	/// Its creating transaction failed; the account was never funded.
	Void,
	/// Its consumer succeeded finally.
	Spent,
	/// It is an input of a transaction, of this operation, that has not
	/// failed.
	InUse(OpKey),
	/// The best block does not show it, and its creating transaction has not
	/// failed.
	Minting,
	/// The best block shows it, and nothing consumes it. Its creating
	/// transaction may not be final yet.
	Available,
	/// The best block does not show it, and no transaction of this layer can
	/// still bring it. Another device spent it, or it was imported or found and
	/// is not on chain.
	Gone,
}

/// How far an entry is in its ring, as observed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingAxis {
	/// The key is in no ring yet.
	Missing,
	/// No readiness rule holds yet.
	Waiting,
	/// A readiness rule holds.
	Ready,
	/// The ring closed with this many members, and no rule will hold by time
	/// alone.
	Degraded(u32),
	/// The ring was cleaned up while the entry was unconsumed. Also an entry
	/// that was imported or found and is not on chain.
	Expired,
}

/// An entry's local axis, computed like a coin's class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryLocal {
	/// The best block does not show it, and its creating transaction has not
	/// failed.
	Minting,
	/// The best block shows it, and nothing consumes it.
	Available,
	/// It is an input of a transaction, of this operation, that has not
	/// failed.
	InUse(OpKey),
	/// Its consumer succeeded finally.
	Consumed,
	/// Its creating transaction failed.
	Void,
	/// The chain marks it as unloaded, and no transaction of this layer
	/// unloaded it. Another device did.
	UnloadedElsewhere,
}

/// A coin's class, or an entry's two axes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Class {
	/// A coin.
	Coin(CoinClass),
	/// A recycler entry.
	Entry {
		/// Its ring axis.
		ring: RingAxis,
		/// Its local axis.
		local: EntryLocal,
	},
}

/// Why an asset is unavailable on purpose, to gain privacy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldBack {
	/// No readiness rule holds yet, and one will once enough time has passed.
	Dwell,
	/// No readiness rule holds, and none will by time alone.
	RingBelowThreshold,
	/// The recycling sweep takes it.
	RecycleDue,
}

/// Why an asset is unavailable, by no one's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arriving {
	/// The chain has never reported on it.
	NeverObserved,
	/// It is still being minted, or its key is in no ring yet.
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

/// Whether, and why not, an asset may be selected now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selectability {
	/// Selectable now.
	Now,
	/// Unavailable on purpose.
	HeldBack(HeldBack),
	/// Unavailable by no one's choice.
	Arriving(Arriving),
	/// In no bucket: in use, spent, void, exported, expired, consumed, gone or
	/// unloaded elsewhere.
	Never,
}

/// What became of an exported coin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ExportStatus {
	/// The transaction creating it has not succeeded finally.
	NotYetMinted,
	/// It is on chain, unclaimed.
	AwaitingPayee,
	/// The payee moved it.
	Claimed {
		/// The move is stable.
		stable: bool,
	},
	/// This layer's reclaim moved it back.
	Reclaimed {
		/// The reclaim is stable.
		stable: bool,
	},
	/// Its creating transaction failed, or a reclaim cancelled it; the
	/// secret controls nothing.
	NeverMinted,
}

/// One asset's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetState {
	/// Its class or axes.
	pub class: Class,
	/// Whether, and why not, it may be selected now.
	pub selectability: Selectability,
}

/// An asset of a purse and its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassifiedAsset {
	/// The coin or entry.
	pub record: AssetRecord,
	/// Its state.
	pub state: AssetState,
}

/// The state of every asset of `purse` at `now`. `quota` is the quota of the
/// current period, or none while it is not known.
///
/// Which coins are due for recycling depends on the whole purse. So the states of
/// a purse are computed together, and the due coins only once.
pub fn classify_purse(
	view: &Snapshot,
	purse: PurseId,
	quota: Option<&UnloadQuota>,
	now: u64,
	params: &ChainParams,
) -> Vec<ClassifiedAsset> {
	let due_coins = coins_due_for_recycling(view, purse, quota, now, params);
	let due_coins: HashSet<Asset> = due_coins.into_iter().collect();
	let classify = |record: &AssetRecord| ClassifiedAsset {
		record: *record,
		state: classify(&record.asset, view, &due_coins, now, params),
	};
	view.assets(purse).map(classify).collect()
}

/// The state of `asset`, when `due_coins` are the coins of its purse that are due
/// for recycling.
fn classify(
	asset: &Asset,
	view: &Snapshot,
	due_coins: &HashSet<Asset>,
	now: u64,
	params: &ChainParams,
) -> AssetState {
	if asset.is_entry() {
		let EntryState { ring, local, selectability } = entry_state(asset, view, now, params);
		return AssetState { class: Class::Entry { ring, local }, selectability };
	}
	let class = coin_class(asset, view);
	let selectability = coin_selectability(asset, &class, due_coins, view, now, params);
	AssetState { class: Class::Coin(class), selectability }
}

#[cfg(test)]
mod tests;
