//! B1 · Asset classification: one coin's or entry's state, computed from one
//! snapshot, the current time and the chain parameters.
//!
//! No asset has a stored status. Its state is computed from facts that each
//! have one owner: the records that create and consume it (the durability
//! layer, with C1's rows), its disclosure mark and observation (B2), and the
//! effective policy (A4). Selectability is recomputed at every read, because
//! four of an entry's conditions change with the clock alone (invariant 3).

mod entries;

use self::entries::{EntryState, entry_state};
use super::{
	Asset, ChainParams, PurseId, RecycleAge, Snapshot,
	ledger::{Observation, Observed, Subject},
	operation::{OpKey, OpKind},
	policy::effective,
	registration::RecordFacts,
	tokens,
};
use crate::durable::DurableTxStatus;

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
	let policy = effective(view.policy(), params);
	let observation = view.observation(&Subject::Asset(*asset));
	let observed = observation.map_or(Observed::Never, |observation| observation.observed);
	let state = |class, selectability, export| AssetState { class, observed, selectability, export };
	match asset {
		Asset::PeerCoin(_) => state(Class::Coin(CoinClass::Available), Selectability::Never, None),
		Asset::Coin { purse, .. } => {
			let class = coin_class(asset, view);
			let export = (class == CoinClass::Exported).then(|| export_status(asset, view, observation));
			let selectability = coin_selectability(asset, &class, view, now, params, || {
				recycle_due(view, *purse, now, params).contains(asset)
			});
			state(Class::Coin(class), selectability, export)
		},
		Asset::Entry { .. } => {
			let EntryState { ring, local, selectability } =
				entry_state(asset, view, &policy, now, params);
			state(Class::Entry { ring, local }, selectability, None)
		},
	}
}

/// The coins of `purse` the recycling sweep takes now, in the order it takes
/// them: none while the token supply runs low; otherwise the available coins
/// old enough to recycle, oldest first, admitted while the purse's
/// unavailable value is below the policy's share of its total.
pub fn recycle_due(view: &Snapshot, purse: PurseId, now: u64, params: &ChainParams) -> Vec<Asset> {
	if tokens::running_low(&tokens::supply(now, view, params)) {
		return Vec::new();
	}
	let policy = effective(view.policy(), params);
	let RecycleAge::Age(recycle_at) = policy.recycle_at else { return Vec::new() };
	let mut total = 0u128;
	let mut unavailable = 0u128;
	let mut candidates = Vec::new();
	for record in view.assets(purse) {
		let value = u128::from(record.exponent.value());
		match record.asset {
			Asset::Coin { .. } => match coin_class(&record.asset, view) {
				CoinClass::Exported
				| CoinClass::Void
				| CoinClass::Spent
				| CoinClass::InUse(_)
				| CoinClass::Gone => {},
				CoinClass::Minting => {
					total += value;
					unavailable += value;
				},
				CoinClass::Available => {
					total += value;
					if let Some(coin) = view.coin_on_chain(&record.asset) &&
						coin.age >= recycle_at
					{
						candidates.push((coin.age, record));
					}
				},
			},
			Asset::Entry { .. } => {
				let EntryState { selectability, .. } =
					entry_state(&record.asset, view, &policy, now, params);
				if selectability != Selectability::Never {
					total += value;
				}
				if !matches!(selectability, Selectability::Never | Selectability::Now) {
					unavailable += value;
				}
			},
			Asset::PeerCoin(_) => {},
		}
	}
	candidates.sort_by(|(age, record), (other_age, other)| {
		other_age.cmp(age).then_with(|| record.asset.cmp(&other.asset))
	});
	let cap = total * u128::from(policy.max_unavailable_share);
	let mut due = Vec::new();
	for (_, record) in candidates {
		if unavailable * 100 >= cap {
			break;
		}
		unavailable += u128::from(record.exponent.value());
		due.push(record.asset);
	}
	due
}

/// A coin's class, the first line that applies.
fn coin_class(coin: &Asset, view: &Snapshot) -> CoinClass {
	if view.mark(coin).is_some() {
		return CoinClass::Exported;
	}
	match usage(coin, view) {
		Usage::Void => CoinClass::Void,
		Usage::Consumed => CoinClass::Spent,
		Usage::InUse(operation) => CoinClass::InUse(operation),
		Usage::Unused => match presence(coin, view) {
			Presence::OnChain => CoinClass::Available,
			Presence::Expected => CoinClass::Minting,
			Presence::Gone => CoinClass::Gone,
		},
	}
}

/// What this layer's transactions did with an asset.
enum Usage {
	/// The transaction that creates it failed.
	Void,
	/// A transaction that consumes it succeeded finally.
	Consumed,
	/// It is an input of a transaction, of this operation, that has not failed.
	InUse(OpKey),
	/// None of the above.
	Unused,
}

/// The usage of `asset`, from the record that creates it and the records that
/// consume it.
fn usage(asset: &Asset, view: &Snapshot) -> Usage {
	let registrations = view.registrations();
	if registrations.creator(asset).is_some_and(failed) {
		return Usage::Void;
	}
	let consumers: Vec<&RecordFacts> =
		registrations.consumers(asset).filter(|facts| !failed(facts)).collect();
	if consumers.iter().any(|facts| finally_succeeded(facts)) {
		return Usage::Consumed;
	}
	consumers.first().map_or(Usage::Unused, |facts| Usage::InUse(facts.operation.clone()))
}

/// Whether the chain holds an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
	/// The best block shows it.
	OnChain,
	/// The best block does not show it, or was not read yet, and it can still
	/// arrive.
	Expected,
	/// The best block does not show it, and it can no longer arrive.
	Gone,
}

/// The presence of `asset`.
///
/// An absent asset can still arrive while its creating transaction is not
/// final. After that, a block that does not show it yet may only be too old,
/// so it counts as gone only once some block has shown it. Without a creating
/// transaction nothing can bring it.
fn presence(asset: &Asset, view: &Snapshot) -> Presence {
	let observation = view.observation(&Subject::Asset(*asset));
	let Some(observation) = observation.filter(|observation| observation.value.is_some()) else {
		return Presence::Expected;
	};
	if observation.shows_asset() {
		return Presence::OnChain;
	}
	match view.registrations().creator(asset) {
		None => Presence::Gone,
		Some(facts) if finally_succeeded(facts) && observation.first_seen.is_some() => {
			Presence::Gone
		},
		Some(_) => Presence::Expected,
	}
}

fn finally_succeeded(facts: &RecordFacts) -> bool {
	matches!(facts.state.status, DurableTxStatus::FinalizedSuccess { .. })
}

fn failed(facts: &RecordFacts) -> bool {
	matches!(facts.state.status, DurableTxStatus::Failure(_))
}

/// Whether no block has reported on a subject yet.
fn is_never_observed(observation: Option<&Observation>) -> bool {
	observation.is_none_or(|observation| observation.observed == Observed::Never)
}

/// A coin's selectability: the first condition that fails, the arriving ones
/// before the held-back one.
fn coin_selectability(
	coin: &Asset,
	class: &CoinClass,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
	recycle_due: impl FnOnce() -> bool,
) -> Selectability {
	if !matches!(class, CoinClass::Minting | CoinClass::Available) {
		return Selectability::Never;
	}
	if is_never_observed(view.observation(&Subject::Asset(*coin))) {
		return Selectability::Arriving(Arriving::NeverObserved);
	}
	let Some(coin) = view.coin_on_chain(coin) else {
		return Selectability::Arriving(Arriving::Minting);
	};
	if coin.locked_until.is_some_and(|until| until > now) {
		return Selectability::Arriving(Arriving::Locked);
	}
	if coin.age >= u32::from(params.age_cutoff()) {
		return Selectability::Arriving(Arriving::AgeCutoff);
	}
	if recycle_due() {
		return Selectability::HeldBack(HeldBack::RecycleDue);
	}
	Selectability::Now
}

/// What became of an exported coin: the first status that applies.
fn export_status(asset: &Asset, view: &Snapshot, observation: Option<&Observation>) -> ExportStatus {
	let registrations = view.registrations();
	let creator = registrations.creator(asset);
	if creator.is_some_and(failed) {
		return ExportStatus::NeverMinted;
	}
	if creator.is_some_and(|facts| !finally_succeeded(facts)) {
		return ExportStatus::NotYetMinted;
	}
	for consumer in registrations.consumers(asset) {
		let stable = match consumer.state.status {
			DurableTxStatus::FinalizedSuccess { .. } => true,
			DurableTxStatus::PendingSuccess { .. } => false,
			_ => continue,
		};
		match view.operation(&consumer.operation).map(|operation| operation.kind) {
			Some(OpKind::Reclaim) => return ExportStatus::Reclaimed { stable },
			_ => return ExportStatus::Claimed { stable },
		}
	}
	let was_seen = observation.is_some_and(|observation| observation.first_seen.is_some());
	if was_seen && view.coin_on_chain(asset).is_none() {
		return ExportStatus::Claimed { stable: view.claimed_at(asset).is_some() };
	}
	ExportStatus::AwaitingPayee
}

#[cfg(test)]
mod tests;
