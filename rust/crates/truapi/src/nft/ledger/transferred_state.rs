//! The part of the ledger that a device transfer carries. The old phone reads
//! it, and the new phone stores it.

use itertools::Itertools;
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

/// Everything in the ledger that the user's next phone needs.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredLedger {
	/// Every purse with its items. The main purse is left out while it has no
	/// items, because every phone has one.
	pub purses: Vec<TransferredPurse>,
	/// Every item handed off in a cheque.
	pub handoffs: Vec<TransferredHandoff>,
}

/// One purse and how many keys it has.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredPurse {
	/// Its id, name and owner.
	pub record: PurseRecord,
	/// The highest item index under each installation that has items in the
	/// purse.
	pub highest_indices: Vec<HighestItemIndex>,
}

/// The highest item index of one purse under one installation.
///
/// The new phone derives and watches every key up to this index. A product may
/// have given out any of these keys, so an NFT can still arrive at each.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HighestItemIndex {
	/// The installation that created the items.
	pub installation: InstallationId,
	/// The index of its last item.
	pub index: ItemIndex,
}

/// One item that was handed off, so its purse must not spend it. The new phone
/// derives the item's key from the slot.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredHandoff {
	/// The purse, installation and index the item's key is derived from.
	pub slot: ItemSlot,
	/// The handoff the item belongs to.
	pub tag: HandoffTag,
	/// What the key held at the handoff, or `None` when that was not recorded.
	pub revision: Option<InstanceRevision>,
}

/// Why the old phone could not read its ledger for the transfer.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum ReadDeviceTransferError {
	/// This installation is not handing over, so purses can still change.
	#[error("this installation is {0:?}, expected HandingOver")]
	NotHandingOver(InstallationStatus),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// Why the new phone could not store the received data. None of it was stored.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum ApplyDeviceTransferError {
	/// The received keys could not be derived, for example because no user is
	/// signed in.
	#[error("deriving the received keys failed: {0}")]
	Derive(#[from] AuthorityError),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

impl NftLedger {
	/// Reads the ledger for the phone that replaces this one. Fails unless this
	/// installation is handing over.
	///
	/// The read runs on the database writer, after every write queued before
	/// it. Later writes fail, because this installation is no longer active.
	///
	/// Does not wait for the purses to be ready. They are never ready during a
	/// handover.
	pub async fn transferred_state(&self) -> Result<TransferredLedger, ReadDeviceTransferError> {
		let installation = self.installation.clone();
		self.db
			.write_interactive(move |tx| match installation.current_status() {
				InstallationStatus::HandingOver => Ok(read_transferred_ledger(tx)?),
				status => Err(ReadDeviceTransferError::NotHandingOver(status)),
			})
			.await
	}

	/// Stores `state`, which the phone this one replaces sent. Storing the same
	/// state again changes nothing.
	///
	/// If a purse with the same id exists, it gets the received name and owner.
	/// A received purse without an owner does not change it. Keys and handoffs
	/// that are already recorded stay as they are.
	///
	/// Does not wait for the purses to be ready. The state arrives before this
	/// installation becomes the active one.
	pub async fn apply_transferred_state(
		&self,
		state: TransferredLedger,
	) -> Result<(), ApplyDeviceTransferError> {
		let TransferredLedger { purses, handoffs } = state;
		let items = derive_purse_items(self.keys.as_ref(), &purses)?;
		let handoff_keys = derive_handoff_keys(self.keys.as_ref(), &handoffs)?;
		let stored = self.db.write(move |tx| {
			dao::upsert_received_purses(tx, &purses)?;
			dao::insert_missing_items(tx, &items)?;
			insert_missing_handoffs(tx, &handoff_keys, &handoffs)
		});
		Ok(stored.await?)
	}

	/// How many NFT moves are not final yet, including those not sent yet.
	///
	/// Does not wait for the purses to be ready, because the host warns the user
	/// before the handover.
	pub async fn count_moves_in_flight(&self) -> Result<u32, DbError> {
		self.db.read(|conn| dao::count_live_transactions(conn, &nft_domain())).await
	}
}

fn read_transferred_ledger(conn: &Connection) -> Result<TransferredLedger, DbError> {
	let purses: Vec<TransferredPurse> = dao::purses(conn)?
		.into_iter()
		.map(|record| {
			let highest_indices = dao::highest_item_indices(conn, record.id)?;
			Ok(TransferredPurse { record, highest_indices })
		})
		.filter_ok(|purse| !is_unused_main_purse(purse))
		.collect::<Result<_, DbError>>()?;
	Ok(TransferredLedger { purses, handoffs: dao::handoffs(conn)? })
}

fn is_unused_main_purse(purse: &TransferredPurse) -> bool {
	purse.record.id == PurseId::MAIN && purse.highest_indices.is_empty()
}

/// Every item of `purses` up to its highest indices, with its key.
fn derive_purse_items(
	keys: &dyn ItemKeyDeriver,
	purses: &[TransferredPurse],
) -> Result<Vec<(ItemSlot, ItemKey)>, AuthorityError> {
	let mut items = Vec::new();
	for TransferredPurse { record, highest_indices } in purses {
		for highest in highest_indices {
			items.extend(derive_items_up_to(keys, record.id, highest)?);
		}
	}
	Ok(items)
}

/// Every item of `purse` from index 0 to `highest`, with its key.
fn derive_items_up_to(
	keys: &dyn ItemKeyDeriver,
	purse: PurseId,
	highest: &HighestItemIndex,
) -> Result<Vec<(ItemSlot, ItemKey)>, AuthorityError> {
	let installation = highest.installation;
	let indices = 0..highest.index.0.saturating_add(1);
	let derived = keys.derive_item_key_range(purse, installation, indices.clone())?;
	let slot = |index| ItemSlot { purse, installation, index: ItemIndex(index) };
	let slots: Vec<ItemSlot> = indices.map(slot).collect();
	pair_slots_with_keys(slots, derived)
}

/// The key of each of `handoffs`, in the same order.
fn derive_handoff_keys(
	keys: &dyn ItemKeyDeriver,
	handoffs: &[TransferredHandoff],
) -> Result<Vec<ItemKey>, AuthorityError> {
	let slots = handoffs.iter().map(|handoff| handoff.slot).collect();
	let keyed_slots = derive_keyed_slots(keys, slots)?;
	Ok(keyed_slots.into_iter().map(|(_, key)| key).collect())
}

/// Records each of `handoffs` that is not recorded yet. `keys` has the key of
/// each handoff, in the same order.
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
