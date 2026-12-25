//! The state of a coin: its class, whether it may be selected, and what became
//! of it once it was handed out.

use super::{
	Arriving, CoinClass, ExportStatus, HeldBack, Selectability, coins_due_for_recycling,
	is_never_observed,
	usage::{Presence, Usage, presence, usage},
};
use crate::{
	coinage::{
		Asset, ChainParams, Snapshot, ledger::Subject, operation::OpKind, registration::RecordFacts,
	},
	durable::DurableTxStatus,
};

/// A coin's class, the first line that applies.
pub fn coin_class(coin: &Asset, view: &Snapshot) -> CoinClass {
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

/// A coin's selectability: the first condition that fails, the arriving ones
/// before the held-back one.
pub fn coin_selectability(
	asset: &Asset,
	class: &CoinClass,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Selectability {
	if !matches!(class, CoinClass::Minting | CoinClass::Available) {
		return Selectability::Never;
	}
	if let Some(arriving) = arriving_coin(asset, view, now, params) {
		return Selectability::Arriving(arriving);
	}
	let is_due_for_recycling = view
		.holding_purse(asset)
		.is_some_and(|purse| coins_due_for_recycling(view, purse, now, params).contains(asset));
	if is_due_for_recycling {
		Selectability::HeldBack(HeldBack::RecycleDue)
	} else {
		Selectability::Now
	}
}

/// Why a coin that nothing consumes is unavailable whatever the policy says, if
/// it is.
fn arriving_coin(
	asset: &Asset,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Option<Arriving> {
	if is_never_observed(view.observation(&Subject::Asset(*asset))) {
		return Some(Arriving::NeverObserved);
	}
	let Some(coin) = view.coin_on_chain(asset) else { return Some(Arriving::Minting) };
	if coin.locked_until.is_some_and(|until| until > now) {
		return Some(Arriving::Locked);
	}
	(coin.age >= u32::from(params.age_cutoff())).then_some(Arriving::AgeCutoff)
}

/// What became of an exported coin: the first status that applies.
pub fn export_status(coin: &Asset, view: &Snapshot) -> ExportStatus {
	let registrations = view.registrations();
	let creator = registrations.creator(coin);
	if creator.is_some_and(RecordFacts::has_failed) {
		return ExportStatus::NeverMinted;
	}
	if creator.is_some_and(|facts| !facts.has_finally_succeeded()) {
		return ExportStatus::NotYetMinted;
	}
	if let Some(status) = registrations
		.consumers(coin)
		.find_map(|consumer| own_move_status(consumer, view))
	{
		return status;
	}
	observed_claim(coin, view)
}

/// The status of an exported coin that has been minted and that no transaction of
/// this layer moved.
fn observed_claim(coin: &Asset, view: &Snapshot) -> ExportStatus {
	let observation = view.observation(&Subject::Asset(*coin));
	let was_seen = observation.is_some_and(|observation| observation.first_seen.is_some());
	if view.claimed_at(coin).is_some() {
		ExportStatus::Claimed { stable: true }
	} else if was_seen && view.coin_on_chain(coin).is_none() {
		ExportStatus::Claimed { stable: false }
	} else {
		ExportStatus::AwaitingPayee
	}
}

/// The status that `consumer`, a transaction of this layer, gives the exported
/// coin it moves; none before it succeeded.
fn own_move_status(consumer: &RecordFacts, view: &Snapshot) -> Option<ExportStatus> {
	let stable = match consumer.state.status {
		DurableTxStatus::FinalizedSuccess { .. } => true,
		DurableTxStatus::PendingSuccess { .. } => false,
		_ => return None,
	};
	let kind = view.operation(&consumer.operation).map(|operation| operation.kind);
	Some(match kind {
		Some(OpKind::Reclaim) => ExportStatus::Reclaimed { stable },
		_ => ExportStatus::Claimed { stable },
	})
}
