//! What this layer's transactions did with an asset, and whether the chain
//! holds it. Coins and entries share both.

use crate::coinage::{
	Asset, Snapshot,
	ledger::{AssetRead, Observation},
	operation::OpKey,
	registration::RecordFacts,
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
	if registrations.creator(asset).is_some_and(RecordFacts::has_failed) {
		return Usage::Void;
	}
	// Registration refuses an input that is in use, so at most one consumer has not
	// failed.
	let consumer = registrations.consumers(asset).find(|facts| !facts.has_failed());
	match consumer {
		Some(facts) if facts.has_finally_succeeded() => Usage::Consumed,
		Some(facts) => Usage::InUse(facts.operation.clone()),
		None => Usage::Unused,
	}
}

/// Whether no later block can change what became of `asset`, so the chain need not be read
/// for it any more. That is so once the transaction that creates it failed, one that
/// consumes it succeeded finally, or its payee's claim is final. An asset that another
/// device spent is not settled, because a reorganisation can bring it back.
pub fn is_settled(asset: &Asset, view: &Snapshot) -> bool {
	matches!(usage(asset, view), Usage::Void | Usage::Consumed) || view.claimed_at(asset).is_some()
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

/// The presence of `asset`, whose stored observation is `observation`.
///
/// An absent asset can still arrive while its creating transaction is not
/// final. After that, a block that does not show it yet may only be too old,
/// so it counts as gone only once some block has shown it. Without a creating
/// transaction nothing can bring it.
///
/// A coin of another instance at the account of a transaction that succeeded is what the
/// transaction moved there. The payer had exchanged the coin before the claim landed.
/// So the coin that the ledger expects will never come.
pub fn presence<Read: AssetRead>(
	asset: &Asset,
	observation: Option<&Observation<Read>>,
	view: &Snapshot,
) -> Presence {
	let Some(observation) = observation else { return Presence::Expected };
	if observation.value.shows_asset() {
		return Presence::OnChain;
	}
	let Some(creator) = view.registrations().creator(asset) else { return Presence::Gone };
	let has_left = creator.has_finally_succeeded() && observation.first_seen.is_some();
	let was_exchanged = creator.has_succeeded() && observation.value.shows_unusable_asset();
	if has_left || was_exchanged { Presence::Gone } else { Presence::Expected }
}
