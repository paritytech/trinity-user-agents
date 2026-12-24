//! B1 · Asset classification: one coin's or entry's state, computed from one
//! snapshot, the current time and the chain parameters.
//!
//! No asset has a stored status. Its state is computed from facts that each
//! have one owner: the records that create and consume it (the durability
//! layer, with C1's rows), its disclosure mark and observation (B2), and the
//! effective policy (A4). Selectability is recomputed at every read, because
//! four of an entry's conditions change with the clock alone (invariant 3).

mod coins;
mod entries;
mod recycling;
mod usage;

pub use recycling::recycle_due;

use self::{
	coins::{coin_class, coin_selectability, export_status},
	entries::{EntryState, entry_state},
};
use super::{
	Asset, ChainParams, Snapshot,
	ledger::{Observation, Observed, Subject},
	operation::OpKey,
	policy::effective,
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

/// An entry's place in its ring, as observed.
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
	/// unloaded it: another device did.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(uniffi::Enum)]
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
	/// Whether the chain has reported on it.
	pub observed: Observed,
	/// Whether, and why not, it may be selected now.
	pub selectability: Selectability,
	/// For an exported coin, what became of it.
	pub export: Option<ExportStatus>,
}

/// One asset's state at `now`. `classify` is never asked about a peer's
/// coin, and answers `Never` for one.
pub fn classify(asset: &Asset, view: &Snapshot, now: u64, params: &ChainParams) -> AssetState {
	let observation = view.observation(&Subject::Asset(*asset));
	let observed = observation.map_or(Observed::Never, |observation| observation.observed);
	let (class, selectability) = match asset {
		Asset::PeerCoin(_) => (Class::Coin(CoinClass::Available), Selectability::Never),
		Asset::Coin { .. } => {
			let class = coin_class(asset, view);
			let selectability = coin_selectability(asset, &class, view, now, params);
			(Class::Coin(class), selectability)
		},
		Asset::Entry { .. } => {
			let policy = effective(view.policy(), params);
			let EntryState { ring, local, selectability } =
				entry_state(asset, view, &policy, now, params);
			(Class::Entry { ring, local }, selectability)
		},
	};
	let is_exported = class == Class::Coin(CoinClass::Exported);
	let export = is_exported.then(|| export_status(asset, view));
	AssetState { class, observed, selectability, export }
}

/// Whether no block has reported on a subject yet.
fn is_never_observed(observation: Option<&Observation>) -> bool {
	observation.is_none_or(|observation| observation.observed == Observed::Never)
}

#[cfg(test)]
mod tests;
