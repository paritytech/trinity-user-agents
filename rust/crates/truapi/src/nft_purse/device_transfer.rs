//! The NFT purse data that a device transfer carries: the ledger and the cheques
//! products created.

use parity_scale_codec::DecodeAll;
use truapi::latest::{NftPurseChequeRecord, NftPurseId};

use super::{NftPurses, dao};
use crate::{
	nft::{ApplyDeviceTransferError, PurseId, ReadDeviceTransferError, TransferredLedger},
	platform::ProductId,
	store::DbError,
};

/// All or some of a phone's NFT purse data, for the user's next phone.
///
/// The host may split one batch into several. Each purse must arrive before or
/// together with its cheques.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeviceTransferNftBatch {
	/// The purses, their keys and the items handed off.
	pub ledger: TransferredLedger,
	/// The cheques products created, oldest first.
	pub cheques: Vec<TransferredCheque>,
}

/// One cheque that a product created. `destination` and `cheque` stay encoded as
/// in the database, because hosts only forward them.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredCheque {
	/// The product that created the cheque.
	pub creator: ProductId,
	/// The purse that the cheque's items came from.
	pub from: PurseId,
	/// When the cheque was created, in Unix milliseconds.
	pub created_at: u64,
	/// The SCALE-encoded `NftPurseChequeDestination`.
	pub destination: Vec<u8>,
	/// The SCALE-encoded `NftPurseCheque`.
	pub cheque: Vec<u8>,
}

impl TransferredCheque {
	/// The cheque as `list_cheques` returns it.
	fn decode_record(&self) -> Result<NftPurseChequeRecord, parity_scale_codec::Error> {
		Ok(NftPurseChequeRecord {
			from: NftPurseId(self.from.0),
			created_at: self.created_at,
			destination: DecodeAll::decode_all(&mut self.destination.as_slice())?,
			cheque: DecodeAll::decode_all(&mut self.cheque.as_slice())?,
		})
	}
}

impl NftPurses {
	/// Reads all NFT purse data for the phone that replaces this one. Fails
	/// unless this installation is handing over.
	pub async fn read_device_transfer_batch(
		&self,
	) -> Result<DeviceTransferNftBatch, ReadDeviceTransferError> {
		let ledger = self.ledger.transferred_state().await?;
		// No new cheque can be stored during the handover, so this read matches
		// the ledger. If the handover ends early, the phones drop the batch.
		let cheques = self.db.read(dao::transferred_cheques).await?;
		Ok(DeviceTransferNftBatch { ledger, cheques })
	}

	/// Stores `batch`, which the phone this one replaces sent. Storing the same
	/// batch again changes nothing. Logs and skips a cheque that cannot be
	/// decoded.
	///
	/// Cheques are stored in a second write. If that write fails, the handoffs
	/// are already stored, so their items cannot be spent.
	pub async fn apply_device_transfer_batch(
		&self,
		batch: DeviceTransferNftBatch,
	) -> Result<(), ApplyDeviceTransferError> {
		self.ledger.apply_transferred_state(batch.ledger).await?;
		let cheques = decode_cheques(batch.cheques);
		let stored = self.db.write(move |tx| dao::insert_missing_cheques(tx, &cheques));
		Ok(stored.await?)
	}

	/// How many NFT moves are not final yet, including those not sent yet.
	pub async fn count_moves_in_flight(&self) -> Result<u32, DbError> {
		self.ledger.count_moves_in_flight().await
	}
}

/// Decodes `cheques` and pairs each with its creator. Logs and skips a cheque
/// that cannot be decoded.
fn decode_cheques(cheques: Vec<TransferredCheque>) -> Vec<(ProductId, NftPurseChequeRecord)> {
	let decode = |cheque: TransferredCheque| {
		let record = cheque.decode_record().inspect_err(|error| {
			tracing::warn!(%error, purse = cheque.from.0, "skipped a received cheque that does not decode");
		});
		Some((cheque.creator, record.ok()?))
	};
	cheques.into_iter().filter_map(decode).collect()
}

#[cfg(test)]
mod tests;
