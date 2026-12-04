//! [`RemoteStorageService`]: remote storage state shared by every product
//! runtime of a host.

use std::{
	collections::{HashMap, hash_map::Entry},
	sync::{
		Arc, OnceLock,
		atomic::{AtomicU64, Ordering},
	},
};

use futures::channel::oneshot;
use parking_lot::Mutex;

use truapi::latest::RemoteStorageStoreChunkError;

use super::{plan::PlanTarget, provider::SignedTerms};
use crate::platform::{ProductId, RemoteStorageHost};

/// Quotes kept per bucket owner. A product compares a few targets, and each
/// new quote beyond this drops the oldest.
const QUOTES_KEPT_PER_OWNER: usize = 8;

/// Writes to one bucket after which the host checkpoints it.
const CHECKPOINT_EVERY_WRITES: u32 = 8;

/// Time after a bucket's last checkpoint at which its next write checkpoints
/// it, in milliseconds.
const CHECKPOINT_EVERY_MILLIS: u64 = 10 * 60 * 1000;

/// Remote storage state shared by every product runtime of a host.
#[derive(Default)]
pub struct RemoteStorageService {
	host: OnceLock<Arc<dyn RemoteStorageHost>>,
	next_upload_id: AtomicU64,
	waiting_chunks: Mutex<HashMap<u64, WaitingChunk>>,
	checkpoints: Mutex<HashMap<u64, CheckpointProgress>>,
	quoted_terms: Mutex<HashMap<[u8; 32], Vec<QuotedTerms>>>,
}

/// Terms a provider signed for a bucket owner's quoted target.
struct QuotedTerms {
	target: PlanTarget,
	terms: SignedTerms,
}

/// An upload's request for a chunk, waiting for the product to answer it.
struct WaitingChunk {
	product_id: ProductId,
	offset: u64,
	length: u64,
	answer: oneshot::Sender<Vec<u8>>,
}

/// Writes to a bucket since its last checkpoint.
struct CheckpointProgress {
	writes: u32,
	since: u64,
}

impl RemoteStorageService {
	/// Install the host's remote storage side. Set-once; returns whether this
	/// call installed it.
	pub fn install_host(&self, host: Arc<dyn RemoteStorageHost>) -> bool {
		self.host.set(host).is_ok()
	}

	/// The host's remote storage side, when one is installed.
	pub fn host(&self) -> Option<Arc<dyn RemoteStorageHost>> {
		self.host.get().cloned()
	}

	/// A new upload's id, unique for the life of the host.
	pub fn new_upload_id(&self) -> u64 {
		self.next_upload_id.fetch_add(1, Ordering::Relaxed)
	}

	/// Ask `product_id` for the bytes `offset..offset + length` of upload
	/// `upload_id`. The returned [`ChunkRequest`] resolves once the product
	/// answers through [`Self::deliver_chunk`], and withdraws the request when
	/// dropped.
	pub fn request_chunk(
		self: &Arc<Self>,
		product_id: &ProductId,
		upload_id: u64,
		offset: u64,
		length: u64,
	) -> ChunkRequest {
		let (answer, chunk) = oneshot::channel();
		let waiting = WaitingChunk { product_id: product_id.clone(), offset, length, answer };
		self.waiting_chunks.lock().insert(upload_id, waiting);
		ChunkRequest { service: self.clone(), upload_id, chunk }
	}

	/// Hand `bytes` from `product_id` to the upload `upload_id` waits on.
	pub fn deliver_chunk(
		&self,
		product_id: &ProductId,
		upload_id: u64,
		offset: u64,
		bytes: Vec<u8>,
	) -> Result<(), RemoteStorageStoreChunkError> {
		let mut waiting_chunks = self.waiting_chunks.lock();
		let Entry::Occupied(entry) = waiting_chunks.entry(upload_id) else {
			return Err(RemoteStorageStoreChunkError::UnknownUpload);
		};
		let waiting = entry.get();
		if &waiting.product_id != product_id {
			return Err(RemoteStorageStoreChunkError::UnknownUpload);
		}
		if waiting.offset != offset || waiting.length != bytes.len() as u64 {
			return Err(RemoteStorageStoreChunkError::UnexpectedChunk);
		}
		entry
			.remove()
			.answer
			.send(bytes)
			.map_err(|_| RemoteStorageStoreChunkError::UnknownUpload)
	}

	/// Keep the terms `owner` was quoted for `target`, replacing any earlier
	/// ones, so that a plan for the same target reuses them.
	pub fn keep_terms(&self, owner: [u8; 32], target: PlanTarget, terms: SignedTerms) {
		let mut quoted_terms = self.quoted_terms.lock();
		let quotes = quoted_terms.entry(owner).or_default();
		quotes.retain(|quoted| quoted.target != target);
		if quotes.len() >= QUOTES_KEPT_PER_OWNER {
			quotes.remove(0);
		}
		quotes.push(QuotedTerms { target, terms });
	}

	/// The terms `owner` was quoted for `target`. The caller checks they are
	/// still valid.
	pub fn quoted_terms(&self, owner: [u8; 32], target: &PlanTarget) -> Option<SignedTerms> {
		let quoted_terms = self.quoted_terms.lock();
		let quotes = quoted_terms.get(&owner)?;
		let quoted = quotes.iter().find(|quoted| &quoted.target == target)?;
		Some(quoted.terms.clone())
	}

	/// Drop every quote of `owner`, once one is redeemed: the others were
	/// signed for the same agreement nonce, which the redeemed one used.
	pub fn forget_terms(&self, owner: [u8; 32]) {
		self.quoted_terms.lock().remove(&owner);
	}

	/// Count a write to `bucket_id` at `now` (milliseconds since the Unix
	/// epoch), and return whether the bucket is due a checkpoint. A due
	/// bucket starts counting again.
	pub fn record_write(&self, bucket_id: u64, now: u64) -> bool {
		let mut checkpoints = self.checkpoints.lock();
		let progress = checkpoints
			.entry(bucket_id)
			.or_insert(CheckpointProgress { writes: 0, since: now });
		progress.writes += 1;
		let due = progress.writes >= CHECKPOINT_EVERY_WRITES ||
			now.saturating_sub(progress.since) >= CHECKPOINT_EVERY_MILLIS;
		if due {
			*progress = CheckpointProgress { writes: 0, since: now };
		}
		due
	}
}

/// An upload's request for a chunk. Await [`Self::chunk`] for the product's
/// answer. Dropping the request withdraws it.
pub struct ChunkRequest {
	service: Arc<RemoteStorageService>,
	upload_id: u64,
	chunk: oneshot::Receiver<Vec<u8>>,
}

impl ChunkRequest {
	/// The bytes the product handed over.
	pub async fn chunk(&mut self) -> Option<Vec<u8>> {
		(&mut self.chunk).await.ok()
	}
}

impl Drop for ChunkRequest {
	fn drop(&mut self) {
		self.service.waiting_chunks.lock().remove(&self.upload_id);
	}
}

#[cfg(test)]
mod tests;
