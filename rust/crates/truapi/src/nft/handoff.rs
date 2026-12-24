//! Handing items off: their secrets leave the host, so their keys are spent
//! for good. Layer 1 only records the handoff under an opaque tag; what the
//! secrets are sealed into is the caller's business.

use std::collections::BTreeSet;

use rusqlite::Connection;

use super::{
	dao,
	keys::{ItemKey, ItemSecret},
	ledger::SessionEnded,
	purse::PurseId,
	revoke_hint::RevokeDetectionHint,
	scarcity::MoveBudget,
	standing::{IdleItem, ItemRefusal, idle_items},
};
use crate::{
	chain::StorageWatchError, installation::InstallationNotActive, runtime::AuthorityError,
	store::DbError,
};

/// Opaque bytes naming one handoff, shared by every key handed off together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffTag(pub Vec<u8>);

uniffi::custom_type!(HandoffTag, Vec<u8>, {
	lower: |tag| tag.0,
	try_lift: |bytes| Ok(HandoffTag(bytes)),
});

/// Keys of one purse to hand off together under one tag.
#[derive(Clone)]
pub struct HandoffRequest {
	/// The purse every key is handed off from.
	pub from: PurseId,
	/// The keys, in the order their secrets are given to the seal.
	pub keys: BTreeSet<ItemKey>,
	/// Names the handoff. No other handoff may use it.
	pub tag: HandoffTag,
}

/// The secret of one handed-off item, as the seal receives it.
pub struct HandedOffItem {
	/// The item's secret.
	pub secret: ItemSecret,
	/// Where the item's NFT stands at its key, for the recipient to tell a
	/// revoke that took the NFT from an NFT that has not arrived. `None` before the
	/// tracker recorded the NFT's revision.
	pub revoke_hint: Option<RevokeDetectionHint>,
}

/// Why a handoff did not happen. Nothing was written.
#[derive(Debug, thiserror::Error)]
pub enum HandoffError<E> {
	/// The handoff names no key.
	#[error("a handoff needs at least one item, got none")]
	NoItems,
	/// A handoff was already recorded under the same tag.
	#[error("a handoff with tag {} is already recorded", hex::encode(&.0.0))]
	TagInUse(HandoffTag),
	/// A key is not in the purse, holds no NFT, or is already spent.
	#[error(transparent)]
	Item(#[from] ItemRefusal),
	/// The item secrets could not be exported.
	#[error("item secrets are unavailable: {0}")]
	Secrets(AuthorityError),
	/// The caller's seal refused the secrets.
	#[error("sealing the item secrets failed: {0}")]
	Seal(E),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
	/// The session ended while the call waited for the purses to be ready.
	#[error(transparent)]
	SessionEnded(#[from] SessionEnded),
	/// This installation stopped being the active one before the write.
	#[error(transparent)]
	NotActive(#[from] InstallationNotActive),
	/// These items have no fee-less move left for the recipient's import.
	#[error("{} items have no fee-less move left, expected one for the import", .0.len())]
	ItemsMovesExhausted(Vec<ItemKey>),
	/// The fee-less move budget could not be read.
	#[error("the fee-less move budget could not be read: {0}")]
	Budget(#[source] StorageWatchError),
}

/// Checks that the tag of `request` is unused, every key is idle in its
/// purse and its NFT has a fee-less move left under `budget` for the
/// recipient's import, and returns each key as it stands, in order.
pub fn validate_handoff<E>(
	conn: &Connection,
	request: &HandoffRequest,
	budget: &MoveBudget,
) -> Result<Vec<IdleItem>, HandoffError<E>> {
	if dao::handoff_tag_in_use(conn, &request.tag)? {
		return Err(HandoffError::TagInUse(request.tag.clone()));
	}
	let items = idle_items::<HandoffError<E>>(conn, request.from, &request.keys)?;
	validate_item_movable_by_recipient(&items, budget)?;
	Ok(items)
}

/// Checks that every one of `items` has a fee-less move left under `budget`
/// for the recipient's import. Refuses the first item whose moves the tracker
/// has not recorded yet as unavailable for now, and otherwise names every
/// item with no fee-less move left.
fn validate_item_movable_by_recipient<E>(
	items: &[IdleItem],
	budget: &MoveBudget,
) -> Result<(), HandoffError<E>> {
	let mut exhausted = Vec::new();
	for item in items {
		let moves = item.moves.ok_or(ItemRefusal::Unavailable(item.key))?;
		if budget.is_exhausted(moves) {
			exhausted.push(item.key);
		}
	}
	if exhausted.is_empty() {
		return Ok(());
	}
	Err(HandoffError::ItemsMovesExhausted(exhausted))
}

/// Records each key of `sealed` as handed off at the revision the cheque was
/// sealed with. Checks again first that the tag of `request` is unused and
/// every key is idle with a fee-less move left.
pub fn record_handoff<E>(
	tx: &rusqlite::Transaction<'_>,
	request: &HandoffRequest,
	budget: &MoveBudget,
	sealed: &[IdleItem],
) -> Result<(), HandoffError<E>> {
	validate_handoff::<E>(tx, request, budget)?;
	for item in sealed {
		dao::insert_handoff(tx, &item.key, item.revision, &request.tag)?;
	}
	Ok(())
}

#[cfg(test)]
mod tests;
