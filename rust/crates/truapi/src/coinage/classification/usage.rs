//! What this layer's transactions did with an asset, and whether the chain
//! holds it. Coins and entries share both.

use crate::coinage::{Asset, Snapshot, operation::OpKey, registration::RecordFacts};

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

/// The presence of `asset`, which the best block does not show. `was_shown` says whether an
/// earlier one did.
///
/// The asset can still arrive while its creating transaction is not final. After that, a
/// block that does not show it yet may only be too old, so it counts as gone only once some
/// block has shown it. Without a creating transaction nothing can bring it.
pub fn presence_of_absent(asset: &Asset, was_shown: bool, view: &Snapshot) -> Presence {
	match view.registrations().creator(asset) {
		None => Presence::Gone,
		Some(creator) if creator.has_finally_succeeded() && was_shown => Presence::Gone,
		Some(_) => Presence::Expected,
	}
}
