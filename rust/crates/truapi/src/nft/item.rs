//! Allocating item keys inside one write.

use core::num::NonZeroU32;

use rusqlite::Transaction;
use truapi::latest::GenericError;

use super::{
	dao,
	keys::{ItemIndex, ItemKey, ItemKeyDeriver, ItemSlot},
	ledger::SessionEnded,
	purse::{PurseId, UnknownPurse},
};
use crate::{
	installation::{InstallationId, InstallationNotActive},
	runtime::AuthorityError,
	store::DbError,
};

/// Why items could not be allocated.
#[derive(Debug, thiserror::Error)]
pub enum AllocateItemsError {
	/// No purse has this id.
	#[error(transparent)]
	UnknownPurse(#[from] UnknownPurse),
	/// The purse's indices under this installation would pass `u32::MAX`.
	#[error("purse {purse:?} has {next} items under this installation, cannot add {count}")]
	IndicesExhausted {
		/// The purse.
		purse: PurseId,
		/// Its next free index.
		next: u32,
		/// How many items were asked for.
		count: u32,
	},
	/// The current installation could not be obtained.
	#[error("current installation unavailable: {}", .0.reason)]
	InstallationUnavailable(GenericError),
	/// Deriving a key failed, for example without a session.
	#[error(transparent)]
	Derive(#[from] AuthorityError),
	/// The session ended while the call waited for the purses to be ready.
	#[error(transparent)]
	SessionEnded(#[from] SessionEnded),
	/// This installation stopped being the active one before the write.
	#[error(transparent)]
	NotActive(#[from] InstallationNotActive),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// Which page of a purse's items to read. Its size is already checked
/// against the bounds a call allows.
#[derive(Clone)]
pub struct PageRequest {
	/// Zero-based page index.
	pub index: u32,
	/// Items per page.
	pub size: NonZeroU32,
}

/// One page of items, and whether a later page holds more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemPage {
	/// The items, ordered by slot.
	pub items: Vec<ItemKey>,
	/// Whether a later page holds more.
	pub has_next: bool,
}

impl ItemPage {
	/// The page of `size` items in `overread`, which holds one item more
	/// when a later page follows.
	pub fn from_overread(mut overread: Vec<ItemKey>, size: usize) -> Self {
		let has_next = overread.len() > size;
		overread.truncate(size);
		Self { items: overread, has_next }
	}
}

/// `count` new items of `purse` under `installation`.
pub struct Allocation {
	/// The purse they go into.
	pub purse: PurseId,
	/// The installation they are derived under.
	pub installation: InstallationId,
	/// The number of items to allocate.
	pub count: NonZeroU32,
}

impl Allocation {
	/// Returns the slots of this allocation, starting at index `next`.
	fn slots_from(&self, next: u32) -> Result<Vec<ItemSlot>, AllocateItemsError> {
		let count = self.count.get();
		let exhausted = AllocateItemsError::IndicesExhausted { purse: self.purse, next, count };
		let end = next.checked_add(count).ok_or(exhausted)?;
		let slot = |index| ItemSlot {
			purse: self.purse,
			installation: self.installation,
			index: ItemIndex(index),
		};
		Ok((next..end).map(slot).collect())
	}
}

/// Derives and records `allocation` in `tx`. The outer error is the
/// database's; the inner one says why nothing was allocated.
pub fn allocate_items_in(
	tx: &Transaction<'_>,
	allocation: Allocation,
	keys: &dyn ItemKeyDeriver,
) -> Result<Result<Vec<ItemKey>, AllocateItemsError>, DbError> {
	let slots = match free_slots(tx, &allocation)? {
		Ok(slots) => slots,
		Err(refused) => return Ok(Err(refused)),
	};
	let items = match derive_keyed_slots(keys, slots) {
		Ok(items) => items,
		Err(error) => return Ok(Err(error.into())),
	};
	dao::insert_items(tx, &items)?;
	Ok(Ok(items.into_iter().map(|(_, key)| key).collect()))
}

/// Each of `slots` with the key derived at it.
pub fn derive_keyed_slots(
	keys: &dyn ItemKeyDeriver,
	slots: Vec<ItemSlot>,
) -> Result<Vec<(ItemSlot, ItemKey)>, AuthorityError> {
	let derived = keys.derive_item_keys(&slots)?;
	pair_slots_with_keys(slots, derived)
}

/// Pairs each of `slots` with its key from `derived`, in order. Fails when the
/// two have different lengths.
pub fn pair_slots_with_keys(
	slots: Vec<ItemSlot>,
	derived: Vec<ItemKey>,
) -> Result<Vec<(ItemSlot, ItemKey)>, AuthorityError> {
	if derived.len() != slots.len() {
		let reason = format!("derived {} keys for {} slots", derived.len(), slots.len());
		return Err(AuthorityError::Unavailable { reason });
	}
	Ok(slots.into_iter().zip(derived).collect())
}

/// The next free slots for `allocation`, or why there are none.
fn free_slots(
	tx: &Transaction<'_>,
	allocation: &Allocation,
) -> Result<Result<Vec<ItemSlot>, AllocateItemsError>, DbError> {
	if dao::purse(tx, allocation.purse)?.is_none() {
		return Ok(Err(UnknownPurse(allocation.purse).into()));
	}
	let next = dao::next_item_index(tx, allocation.purse, &allocation.installation)?;
	Ok(allocation.slots_from(next))
}
