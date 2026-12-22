//! What a device transfer carries of NFT purses: the ledger's state and the
//! cheques products created.

use parity_scale_codec::DecodeAll;
use truapi::latest::{NftPurseChequeRecord, NftPurseId};

use super::{NftPurses, dao};
use crate::{
	nft::{ApplyTransferError, PurseId, ReadTransferError, TransferredLedger},
	platform::ProductId,
	store::DbError,
};

/// The NFT purses of one phone, or a part of them, on their way to another.
///
/// A host may split it over several batches. A purse has to arrive before, or
/// in the same batch as, what names it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NftTransferBatch {
	/// Purses, how far their keys go, and what was handed off.
	pub ledger: TransferredLedger,
	/// The cheques products created, oldest first.
	pub cheques: Vec<TransferredCheque>,
}

/// One cheque a product created. Hosts only pass its last two fields on, so
/// they stay in the encoding the database holds.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TransferredCheque {
	/// The product that created it.
	pub creator: ProductId,
	/// The purse its items left.
	pub from: PurseId,
	/// When it was created, in Unix milliseconds.
	pub created_at: u64,
	/// SCALE of the `NftPurseChequeDestination` it was created for.
	pub destination: Vec<u8>,
	/// SCALE of the `NftPurseCheque`.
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
	/// Every NFT purse of this phone, for the one that replaces it. Refused
	/// unless this installation is handing over.
	pub async fn transfer_batch(&self) -> Result<NftTransferBatch, ReadTransferError> {
		let ledger = self.ledger.transferred_state().await?;
		// No cheque can commit after the ledger was read, because a handover
		// refuses every handoff.
		let cheques = self.db.read(dao::transferred_cheques).await?;
		Ok(NftTransferBatch { ledger, cheques })
	}

	/// Stores `batch`, received from the phone this one replaces. Storing the
	/// same batch again changes nothing. A cheque that does not decode is
	/// logged and skipped.
	///
	/// The cheques follow in a write of their own, so a cheque that cannot be
	/// stored never costs the handoffs that keep its items from being spent.
	pub async fn apply_transfer_batch(
		&self,
		batch: NftTransferBatch,
	) -> Result<(), ApplyTransferError> {
		self.ledger.apply_transferred_state(batch.ledger).await?;
		let cheques = decode_cheques(batch.cheques);
		Ok(self.insert_missing_cheques(cheques).await?)
	}

	/// Records each of `cheques` its creator has no cheque with the same id of.
	async fn insert_missing_cheques(
		&self,
		cheques: Vec<(ProductId, NftPurseChequeRecord)>,
	) -> Result<(), DbError> {
		self.db
			.write(move |tx| {
				cheques
					.iter()
					.try_for_each(|(creator, record)| dao::insert_missing_cheque(tx, creator, record))
			})
			.await
	}

	/// How many moves of NFTs are waiting to be sent or not final yet.
	pub async fn count_moves_in_flight(&self) -> Result<u32, DbError> {
		self.ledger.count_moves_in_flight().await
	}
}

/// Each of `cheques` that decodes, with its creator. Logs the others.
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
