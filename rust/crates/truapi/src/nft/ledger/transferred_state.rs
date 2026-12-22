//! What a device transfer carries of the ledger: read on the phone the user
//! leaves, stored on the one that replaces it.

use core::{iter, ops::Range};

use rusqlite::{Connection, Transaction};

use super::NftLedger;
use crate::{
	installation::{InstallationId, InstallationStatus},
	nft::{
		dao,
		handoff::HandoffTag,
		item::{derive_keyed_slots, pair_slots_with_keys},
		keys::{ItemIndex, ItemKey, ItemKeyDeriver, ItemSlot},
		operation::nft_domain,
		purse::{PurseId, PurseRecord},
		scarcity::InstanceRevision,
	},
	runtime::AuthorityError,
	store::DbError,
};

/// Everything the purse ledger itself owns that another phone of the user
/// needs.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredLedger {
	/// Every purse but the main one, which every phone has.
	pub purses: Vec<PurseRecord>,
	/// How far each purse's keys go under each installation.
	pub highest_indices: Vec<TransferredIndex>,
	/// Every item handed off in a cheque.
	pub handoffs: Vec<TransferredHandoff>,
}

/// The highest index with a key, for one purse under one installation. The
/// receiving phone derives and watches every key up to it, so it also finds
/// an NFT that arrives later at a key a product gave out.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredIndex {
	/// The purse.
	pub purse: PurseId,
	/// The installation its keys were allocated under.
	pub installation: InstallationId,
	/// The highest index allocated there.
	pub highest_index: ItemIndex,
}

/// One item handed off, which its purse must not spend. It names no key: the
/// receiving phone derives the key from the slot.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredHandoff {
	/// Where the item's key sits in the derivation tree.
	pub slot: ItemSlot,
	/// The handoff it belongs to.
	pub tag: HandoffTag,
	/// What the key held when it was handed off, when that was recorded.
	pub revision: Option<InstanceRevision>,
}

/// Why the state for another phone was not read.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum ReadTransferError {
	/// This installation is not handing over, so purses can still change.
	#[error("this installation is {0:?}, expected HandingOver")]
	NotHandingOver(InstallationStatus),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// Why received state was not stored. Nothing of it was.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum ApplyTransferError {
	/// Deriving the received keys failed, for example without a session.
	#[error("deriving the received keys failed: {0}")]
	Derive(#[from] AuthorityError),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

impl NftLedger {
	/// The ledger's state for the phone that replaces this one. Refused unless
	/// this installation is handing over.
	///
	/// Reads on the writer, so every write queued before it is included, and
	/// every later one is refused because the installation is not active. Does
	/// not wait for the purses to be ready, because they are not during a
	/// handover.
	pub async fn transferred_state(&self) -> Result<TransferredLedger, ReadTransferError> {
		let installation = self.installation.clone();
		self.db
			.write_interactive(move |tx| match installation.current_status() {
				InstallationStatus::HandingOver => Ok(read_transferred_ledger(tx)?),
				status => Err(ReadTransferError::NotHandingOver(status)),
			})
			.await
	}

	/// Stores `state`, received from the phone this one replaces, in one write
	/// after deriving its keys. Storing the same state again changes nothing.
	///
	/// A received purse replaces the name and owner of one at the same id,
	/// unless the received one has no owner. Keys and handoffs already
	/// recorded stay as they are. Does not wait for the purses to be ready,
	/// because the state arrives before this installation is active.
	pub async fn apply_transferred_state(
		&self,
		state: TransferredLedger,
	) -> Result<(), ApplyTransferError> {
		let TransferredLedger { purses, highest_indices, handoffs } = state;
		let missing = self
			.db
			.read(move |conn| find_missing_slot_ranges(conn, &highest_indices))
			.await?;
		let items = derive_slot_ranges(self.keys.as_ref(), missing)?;
		let handoff_keys = derive_handoff_keys(self.keys.as_ref(), &handoffs)?;
		let stored = self.db.write(move |tx| {
			dao::upsert_received_purses(tx, &purses)?;
			dao::insert_missing_items(tx, &items)?;
			insert_missing_handoffs(tx, &handoff_keys, &handoffs)
		});
		Ok(stored.await?)
	}

	/// How many moves of NFTs are waiting to be sent or not final yet. Does not
	/// wait for the purses to be ready, because the user is told before the
	/// handover.
	pub async fn count_moves_in_flight(&self) -> Result<u32, DbError> {
		self.db.read(|conn| dao::count_live_transactions(conn, &nft_domain())).await
	}
}

fn read_transferred_ledger(conn: &Connection) -> Result<TransferredLedger, DbError> {
	Ok(TransferredLedger {
		purses: dao::purses_except_main(conn)?,
		highest_indices: dao::highest_indices(conn)?,
		handoffs: dao::handoffs(conn)?,
	})
}

/// Consecutive indices of one purse under one installation.
struct SlotRange {
	purse: PurseId,
	installation: InstallationId,
	indices: Range<u32>,
}

/// The indices up to each of `highest_indices` that no item is recorded at.
fn find_missing_slot_ranges(
	conn: &Connection,
	highest_indices: &[TransferredIndex],
) -> Result<Vec<SlotRange>, DbError> {
	let mut missing = Vec::new();
	for highest in highest_indices {
		let recorded = dao::recorded_indices(conn, highest)?;
		let ranges = missing_index_ranges(&recorded, highest.highest_index);
		missing.extend(ranges.into_iter().map(|indices| SlotRange {
			purse: highest.purse,
			installation: highest.installation,
			indices,
		}));
	}
	Ok(missing)
}

/// The indices from 0 to `highest` not in `recorded`, which is sorted and
/// holds none past `highest`.
fn missing_index_ranges(recorded: &[u32], highest: ItemIndex) -> Vec<Range<u32>> {
	let next_index = |index: u32| index.saturating_add(1);
	let starts = iter::once(0).chain(recorded.iter().copied().map(next_index));
	let ends = recorded.iter().copied().chain([next_index(highest.0)]);
	starts
		.zip(ends)
		.map(|(start, end)| start..end)
		.filter(|range| !range.is_empty())
		.collect()
}

/// Every slot of `ranges` with its key.
fn derive_slot_ranges(
	keys: &dyn ItemKeyDeriver,
	ranges: Vec<SlotRange>,
) -> Result<Vec<(ItemSlot, ItemKey)>, AuthorityError> {
	let mut items = Vec::new();
	for SlotRange { purse, installation, indices } in ranges {
		let derived = keys.derive_item_key_range(purse, installation, indices.clone())?;
		let slot = |index| ItemSlot { purse, installation, index: ItemIndex(index) };
		let slots = indices.map(slot).collect();
		items.extend(pair_slots_with_keys(slots, derived)?);
	}
	Ok(items)
}

/// The key of each of `handoffs`, in order.
fn derive_handoff_keys(
	keys: &dyn ItemKeyDeriver,
	handoffs: &[TransferredHandoff],
) -> Result<Vec<ItemKey>, AuthorityError> {
	let slots = handoffs.iter().map(|handoff| handoff.slot).collect();
	let keyed_slots = derive_keyed_slots(keys, slots)?;
	Ok(keyed_slots.into_iter().map(|(_, key)| key).collect())
}

/// Records each of `handoffs`, whose keys are `keys` in the same order.
fn insert_missing_handoffs(
	tx: &Transaction<'_>,
	keys: &[ItemKey],
	handoffs: &[TransferredHandoff],
) -> Result<(), DbError> {
	keys.iter()
		.zip(handoffs)
		.try_for_each(|(key, handoff)| dao::insert_missing_handoff(tx, key, handoff))
}

#[cfg(test)]
mod tests;
