//! The state of a coin: what became of it, whether it may be selected, and what
//! happened to it once it was handed out.

use super::{
	Arriving, AssetClass, AssetState, CoinClass, ExportStatus, Selectability, WalletFacts,
	shown_coin::{ShownCoin, classify_shown_coin, find_expected_coin},
	usage::{Presence, Usage, presence_of_absent, usage},
};
use crate::{
	coinage::{Asset, Snapshot, registration::RecordFacts},
	durable::DurableTxStatus,
};

/// The state that `coin` would have if no coin were due for recycling.
///
/// A coin that may be selected by this can still be held back.
/// [`classify_purse`](super::classify_purse) marks the due coins afterwards, because
/// which ones are due depends on the whole purse.
pub fn coin_state_without_recycling(coin: &Asset, facts: WalletFacts<'_>) -> AssetState {
	let class = coin_class(coin, facts.view);
	let selectability = if matches!(class, CoinClass::Minting | CoinClass::Available) {
		arriving_coin(coin, facts).map_or(Selectability::Now, Selectability::Arriving)
	} else {
		Selectability::Never
	};
	AssetState { class: AssetClass::Coin(class), selectability }
}

fn coin_class(coin: &Asset, view: &Snapshot) -> CoinClass {
	if view.disclosure(coin).is_some() {
		return CoinClass::Exported;
	}
	match usage(coin, view) {
		Usage::Void => CoinClass::Void,
		Usage::Consumed => CoinClass::Spent,
		Usage::InUse(operation) => CoinClass::InUse(operation),
		Usage::Unused => match coin_presence(coin, view) {
			Presence::OnChain => CoinClass::Available,
			Presence::Expected => CoinClass::Minting,
			Presence::Gone => CoinClass::Gone,
		},
	}
}

fn coin_presence(coin: &Asset, view: &Snapshot) -> Presence {
	let Some(observation) = view.coin_observation(coin) else { return Presence::Expected };
	match classify_shown_coin(coin, &observation.value, view) {
		ShownCoin::Expected(_) => Presence::OnChain,
		ShownCoin::OtherValue(_) => Presence::Expected,
		ShownCoin::Worthless => Presence::Gone,
		ShownCoin::Nothing | ShownCoin::Foreign => {
			presence_of_absent(coin, observation.first_seen.is_some(), view)
		},
	}
}

/// Why a coin that nothing consumes cannot be spent yet whatever the policy says, if
/// there is a reason.
fn arriving_coin(coin: &Asset, facts: WalletFacts<'_>) -> Option<Arriving> {
	let WalletFacts { view, now, params, .. } = facts;
	if view.coin_observation(coin).is_none() {
		return Some(Arriving::NeverObserved);
	}
	let Some(coin) = find_expected_coin(coin, view) else { return Some(Arriving::Minting) };
	if coin.locked_until.is_some_and(|until| until > now) {
		return Some(Arriving::Locked);
	}
	(coin.age >= u32::from(params.age_cutoff())).then_some(Arriving::AgeCutoff)
}

/// What became of a coin that was handed out. None for a coin without a disclosure
/// mark, because nobody else has its secret.
pub fn export_status(coin: &Asset, view: &Snapshot) -> Option<ExportStatus> {
	view.disclosure(coin)?;
	let registrations = view.registrations();
	let creator = registrations.creator(coin);
	if creator.is_some_and(RecordFacts::has_failed) {
		return Some(ExportStatus::NeverMinted);
	}
	if creator.is_some_and(|facts| !facts.has_finally_succeeded()) {
		return Some(ExportStatus::NotYetMinted);
	}
	let mut consumers = registrations.consumers(coin);
	let reclaimed = consumers.find_map(reclaim_status);
	Some(reclaimed.unwrap_or_else(|| claim_status(coin, view)))
}

/// The status of an exported coin that this layer has not moved back. The payee's claim is
/// no transaction of this layer, so only the chain shows it.
fn claim_status(coin: &Asset, view: &Snapshot) -> ExportStatus {
	let observation = view.coin_observation(coin);
	let was_seen = observation.is_some_and(|observation| observation.first_seen.is_some());
	if view.claimed_at(coin).is_some() {
		ExportStatus::Claimed { stable: true }
	} else if was_seen && view.coin_on_chain(coin).is_none() {
		ExportStatus::Claimed { stable: false }
	} else {
		ExportStatus::AwaitingPayee
	}
}

/// The status of an exported coin that `consumer` moves back; none before it succeeded.
///
/// A transaction of this layer that consumes an exported coin is always a reclaim. The
/// registration refuses any other one, because the coin has a disclosure mark.
fn reclaim_status(consumer: &RecordFacts) -> Option<ExportStatus> {
	match consumer.state.status {
		DurableTxStatus::FinalizedSuccess { .. } => Some(ExportStatus::Reclaimed { stable: true }),
		DurableTxStatus::PendingSuccess { .. } => Some(ExportStatus::Reclaimed { stable: false }),
		DurableTxStatus::PendingSubmission |
		DurableTxStatus::Pending |
		DurableTxStatus::Failure(_) => None,
	}
}
