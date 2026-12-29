//! The purses whose state nobody knows, because an asset of theirs was not read.

use std::collections::BTreeSet;

use crate::coinage::{
	Asset, PurseId, Snapshot, classification::is_settled, ledger::Observed,
	registration::RecordFacts,
};

/// The purses with an asset that can still change and whose last read failed, or that was
/// never read. A purse that is being deleted counts as the one that it drains into.
pub fn find_unread_purses(view: &Snapshot) -> BTreeSet<PurseId> {
	let purses = view.purses().map(|purse| purse.id);
	purses
		.filter(|purse| view.assets(*purse).any(|record| lacks_a_read(&record.asset, view)))
		.map(|purse| view.resolve_purse(purse))
		.collect()
}

/// Whether nobody knows the state of `asset`, although a block could show it. An asset whose
/// transaction is still open does not count, because it may not exist yet.
fn lacks_a_read(asset: &Asset, view: &Snapshot) -> bool {
	let creator = view.registrations().creator(asset);
	let is_being_created = creator.is_some_and(RecordFacts::is_open);
	!is_up_to_date(asset, view) && !is_settled(asset, view) && !is_being_created
}

fn is_up_to_date(asset: &Asset, view: &Snapshot) -> bool {
	let observed = if asset.is_entry() {
		view.entry_observation(asset).map(|entry| entry.observation.observed)
	} else {
		view.coin_observation(asset).map(|coin| coin.observed)
	};
	observed == Some(Observed::UpToDate)
}
