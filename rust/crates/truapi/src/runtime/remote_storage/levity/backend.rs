//! [`LevityBackend`]: a product's tree in Bulletin transactions.
//!
//! Every blob is one `TransactionStorage.store`, signed by the product's
//! Bulletin allowance account, and its id is its Bulletin content hash, the
//! blake2b-256 of its bytes. Reads fetch blobs by that hash and check them
//! against it. The root lives in the product's [`LevityRecord`] on this device.

use core::ops::Range;
use std::sync::Arc;

use parity_scale_codec::{Decode, Encode};
use parking_lot::Mutex;
use subxt::utils::H256;

use super::{
	bulletin::Bulletin,
	record::{KeptBlob, LevityRecord},
};
use crate::{
	host_internal::bulletin::{BulletinCall, preimage_key},
	platform::{CoreStorageKey, ProductId},
	runtime::{
		BulletinAllowanceKey,
		remote_storage::backend::{BackendError, BlobBackend, Head},
		services::RuntimeServices,
	},
};

/// The bucket id Levity trees record: Levity has no buckets.
const NO_BUCKET: u64 = 0;

/// One product's storage on Levity.
pub struct LevityBackend {
	services: Arc<RuntimeServices>,
	product_id: ProductId,
	bulletin: Bulletin,
	allowance: Option<BulletinAllowanceKey>,
	now_block: u32,
	retention: u32,
	stored: Mutex<Vec<KeptBlob>>,
}

impl LevityBackend {
	/// The storage of `product_id`, reached through `bulletin`. It only reads
	/// until [`Self::set_allowance`] gives it a key to write with.
	pub async fn open(
		services: Arc<RuntimeServices>,
		product_id: ProductId,
		bulletin: Bulletin,
	) -> Result<Self, BackendError> {
		let now_block = bulletin.head().await?;
		let retention = bulletin.retention_period().await?;
		Ok(Self {
			services,
			product_id,
			bulletin,
			allowance: None,
			now_block,
			retention,
			stored: Mutex::new(Vec::new()),
		})
	}

	/// Sign writes with `allowance`, the product's Bulletin allowance key.
	pub fn set_allowance(&mut self, allowance: BulletinAllowanceKey) {
		self.allowance = Some(allowance);
	}

	/// The Bulletin head when the backend was opened.
	pub fn now_block(&self) -> u32 {
		self.now_block
	}

	/// How many blocks Bulletin keeps data for.
	pub fn retention(&self) -> u32 {
		self.retention
	}

	/// The product's record on this device, or an empty one.
	pub async fn record(&self) -> Result<LevityRecord, BackendError> {
		let stored = self
			.services
			.platform
			.read_core_storage(self.record_key())
			.await
			.map_err(|error| BackendError::Failed { reason: error.reason })?;
		match stored {
			None => Ok(LevityRecord::new_empty()),
			Some(bytes) => LevityRecord::decode(&mut &bytes[..])
				.map_err(|error| BackendError::Failed { reason: error.to_string() }),
		}
	}

	/// Replace the product's record on this device.
	pub async fn save_record(&self, record: &LevityRecord) -> Result<(), BackendError> {
		self.services
			.platform
			.write_core_storage(self.record_key(), record.encode())
			.await
			.map_err(|error| BackendError::Failed { reason: error.reason })
	}

	/// Renew `id` for one more retention period, prepaid from the product's
	/// allowance.
	pub async fn renew(&self, id: H256) -> Result<(), BackendError> {
		let allowance = self.allowance()?;
		self.bulletin.submit(allowance, BulletinCall::Renew { content_hash: id.0 }).await?;
		Ok(())
	}

	async fn store(&self, data: &[u8]) -> Result<H256, BackendError> {
		let allowance = self.allowance()?;
		let built_on = self.bulletin.submit(allowance, BulletinCall::Store { data }).await?;
		let id = H256(preimage_key(data));
		let expires_at = built_on.saturating_add(self.retention);
		self.stored.lock().push(KeptBlob { id, size: data.len() as u64, expires_at });
		Ok(id)
	}

	fn allowance(&self) -> Result<&BulletinAllowanceKey, BackendError> {
		self.allowance.as_ref().ok_or(BackendError::NoWriteKey)
	}

	fn record_key(&self) -> CoreStorageKey {
		CoreStorageKey::RemoteStorageLevity { product_id: self.product_id.clone() }
	}
}

#[async_trait::async_trait]
impl BlobBackend for LevityBackend {
	type Marker = Option<H256>;

	fn bucket_id(&self) -> u64 {
		NO_BUCKET
	}

	async fn put_chunk(&self, chunk: &[u8]) -> Result<H256, BackendError> {
		self.store(chunk).await
	}

	async fn finish_content(&self, _chunk_ids: &[H256]) -> Result<Option<H256>, BackendError> {
		Ok(None)
	}

	async fn put_blob(&self, blob: &[u8]) -> Result<H256, BackendError> {
		self.store(blob).await
	}

	async fn read_chunks(
		&self,
		chunk_ids: &[H256],
		chunks: Range<u64>,
	) -> Result<Vec<Vec<u8>>, BackendError> {
		let mut read = Vec::new();
		for index in chunks {
			let id = usize::try_from(index)
				.ok()
				.and_then(|index| chunk_ids.get(index))
				.ok_or(BackendError::VerificationFailed)?;
			read.push(self.bulletin.get(*id).await?);
		}
		Ok(read)
	}

	async fn read_blob(&self, id: H256, max_len: u64) -> Result<Vec<u8>, BackendError> {
		let blob = self.bulletin.get(id).await?;
		if blob.len() as u64 > max_len {
			return Err(BackendError::VerificationFailed);
		}
		Ok(blob)
	}

	async fn head(&self) -> Result<Head<Self::Marker>, BackendError> {
		let record = self.record().await?;
		Ok(Head {
			root: record.root,
			used_bytes: record.used_bytes(self.now_block),
			marker: record.root,
		})
	}

	async fn commit(
		&self,
		expected: &Head<Self::Marker>,
		leaves: &[H256],
	) -> Result<(), BackendError> {
		let mut record = self.record().await?;
		if record.root != expected.marker {
			return Err(BackendError::Conflict);
		}
		record.root = leaves.last().copied();
		let stored = core::mem::take(&mut *self.stored.lock());
		record.keep(stored, self.now_block);
		self.save_record(&record).await
	}
}
