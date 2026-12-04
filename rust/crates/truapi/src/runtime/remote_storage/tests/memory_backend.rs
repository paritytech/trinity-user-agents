//! An in-memory [`BlobBackend`] that addresses blobs as Levity does, by the
//! blake2b-256 of their bytes, and keeps the root beside them as Levity's
//! record does.

use core::ops::Range;
use std::collections::HashMap;

use parking_lot::Mutex;
use subxt::utils::H256;

use super::super::backend::{BackendError, BlobBackend, Head};

#[derive(Default)]
struct State {
	blobs: HashMap<H256, Vec<u8>>,
	root: Option<H256>,
	corrupt_reads: bool,
	conflicts_left: usize,
}

/// The fake backend.
#[derive(Default)]
pub struct MemoryBackend {
	state: Mutex<State>,
}

impl MemoryBackend {
	/// Flip a bit in every blob a read serves.
	pub fn corrupt_reads(&self) {
		self.state.lock().corrupt_reads = true;
	}

	/// Refuse the next `commits` commits, as when another writer moved the
	/// root first.
	pub fn conflict_next(&self, commits: usize) {
		self.state.lock().conflicts_left = commits;
	}

	/// Every blob stored, as the backend holds it.
	pub fn stored(&self) -> Vec<Vec<u8>> {
		self.state.lock().blobs.values().cloned().collect()
	}

	fn put(&self, blob: &[u8]) -> H256 {
		let id = H256(sp_crypto_hashing::blake2_256(blob));
		self.state.lock().blobs.insert(id, blob.to_vec());
		id
	}

	fn get(&self, id: H256) -> Result<Vec<u8>, BackendError> {
		let state = self.state.lock();
		let mut blob = state.blobs.get(&id).cloned().ok_or(BackendError::Lost)?;
		if state.corrupt_reads {
			blob[0] ^= 1;
		}
		if sp_crypto_hashing::blake2_256(&blob) != id.0 {
			return Err(BackendError::VerificationFailed);
		}
		Ok(blob)
	}
}

#[async_trait::async_trait]
impl BlobBackend for MemoryBackend {
	type Marker = Option<H256>;

	fn bucket_id(&self) -> u64 {
		0
	}

	async fn put_chunk(&self, chunk: &[u8]) -> Result<H256, BackendError> {
		Ok(self.put(chunk))
	}

	async fn finish_content(&self, _chunk_ids: &[H256]) -> Result<Option<H256>, BackendError> {
		Ok(None)
	}

	async fn put_blob(&self, blob: &[u8]) -> Result<H256, BackendError> {
		Ok(self.put(blob))
	}

	async fn read_chunks(
		&self,
		chunk_ids: &[H256],
		chunks: Range<u64>,
	) -> Result<Vec<Vec<u8>>, BackendError> {
		chunks.map(|index| self.get(chunk_ids[index as usize])).collect()
	}

	async fn read_blob(&self, id: H256, max_len: u64) -> Result<Vec<u8>, BackendError> {
		let blob = self.get(id)?;
		if blob.len() as u64 > max_len {
			return Err(BackendError::VerificationFailed);
		}
		Ok(blob)
	}

	async fn head(&self) -> Result<Head<Self::Marker>, BackendError> {
		let state = self.state.lock();
		let used_bytes = state.blobs.values().map(|blob| blob.len() as u64).sum();
		Ok(Head { root: state.root, used_bytes, marker: state.root })
	}

	async fn commit(
		&self,
		expected: &Head<Self::Marker>,
		leaves: &[H256],
	) -> Result<(), BackendError> {
		let mut state = self.state.lock();
		if state.conflicts_left > 0 {
			state.conflicts_left -= 1;
			return Err(BackendError::Conflict);
		}
		if state.root != expected.marker {
			return Err(BackendError::Conflict);
		}
		state.root = leaves.last().copied();
		Ok(())
	}
}
