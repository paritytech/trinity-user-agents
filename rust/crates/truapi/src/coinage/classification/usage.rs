//! What this layer's transactions did with an asset, and whether the chain
//! holds it. Coins and entries share both.

use crate::{
	coinage::{Asset, Snapshot, ledger::Subject, operation::OpKey, registration::RecordFacts},
	durable::DurableTxStatus,
};

/// What this layer's transactions did with an asset.
pub enum Usage {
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
pub fn usage(asset: &Asset, view: &Snapshot) -> Usage {
	let registrations = view.registrations();
	if registrations.creator(asset).is_some_and(has_failed) {
		return Usage::Void;
	}
	let consumers: Vec<&RecordFacts> =
		registrations.consumers(asset).filter(|facts| !has_failed(facts)).collect();
	if consumers.iter().any(|facts| has_finally_succeeded(facts)) {
		return Usage::Consumed;
	}
	consumers.first().map_or(Usage::Unused, |facts| Usage::InUse(facts.operation.clone()))
}

/// Whether the chain holds an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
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
pub fn presence(asset: &Asset, view: &Snapshot) -> Presence {
	let observation = view.observation(&Subject::Asset(*asset));
	let Some(observation) = observation.filter(|observation| observation.value.is_some()) else {
		return Presence::Expected;
	};
	if observation.shows_asset() {
		return Presence::OnChain;
	}
	match view.registrations().creator(asset) {
		None => Presence::Gone,
		Some(facts) if has_finally_succeeded(facts) && observation.first_seen.is_some() => {
			Presence::Gone
		},
		Some(_) => Presence::Expected,
	}
}

/// Whether a record's transaction succeeded finally.
pub fn has_finally_succeeded(facts: &RecordFacts) -> bool {
	matches!(facts.state.status, DurableTxStatus::FinalizedSuccess { .. })
}

/// Whether a record's transaction failed.
pub fn has_failed(facts: &RecordFacts) -> bool {
	matches!(facts.state.status, DurableTxStatus::Failure(_))
}
