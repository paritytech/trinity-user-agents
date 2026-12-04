//! [`CapacityBackend`]: a product's tree in its Capacity bucket.
//!
//! A blob's id is its data root ([`compute_cid`]). The root directory is the
//! data root of the bucket's last MMR leaf, so any device that knows the bucket
//! finds the root. A commit appends the new leaves through the provider, which
//! signs a commitment over the result. Before committing, the backend checks
//! that the bucket's commitment is still the one the root was read under. The
//! check and the commit are separate requests, so a small window remains.

use core::ops::Range;

use parking_lot::Mutex;
use subxt::utils::H256;

use super::{
	backend::{BackendError, BlobBackend, Head},
	format::{CHUNK_SIZE, compute_cid},
	proofs::Commitment,
	provider::{ProviderClient, ProviderError, SignedCommitment},
};

/// One bucket, reached through its provider as the bucket's owner.
pub struct CapacityBackend<'client> {
	client: &'client ProviderClient,
	bucket_id: u64,
	last_commitment: Mutex<Option<SignedCommitment>>,
}

impl<'client> CapacityBackend<'client> {
	/// The bucket `bucket_id`, reached through `client`.
	pub fn new(client: &'client ProviderClient, bucket_id: u64) -> Self {
		Self { client, bucket_id, last_commitment: Mutex::new(None) }
	}

	/// The commitment the provider signed for the last commit, which binds it
	/// to the data until the next checkpoint.
	pub fn take_commitment(&self) -> Option<SignedCommitment> {
		self.last_commitment.lock().take()
	}
}

#[async_trait::async_trait]
impl BlobBackend for CapacityBackend<'_> {
	type Marker = Option<Commitment>;

	fn bucket_id(&self) -> u64 {
		self.bucket_id
	}

	async fn put_chunk(&self, chunk: &[u8]) -> Result<H256, BackendError> {
		Ok(self.client.put_chunk(self.bucket_id, chunk).await?)
	}

	async fn finish_content(&self, chunk_ids: &[H256]) -> Result<Option<H256>, BackendError> {
		if chunk_ids.is_empty() {
			return Ok(None);
		}
		Ok(Some(self.client.put_tree(self.bucket_id, chunk_ids).await?))
	}

	async fn put_blob(&self, blob: &[u8]) -> Result<H256, BackendError> {
		Ok(self.client.put_blob(self.bucket_id, blob).await?)
	}

	async fn read_chunks(
		&self,
		chunk_ids: &[H256],
		chunks: Range<u64>,
	) -> Result<Vec<Vec<u8>>, BackendError> {
		let data_root = super::proofs::merkle_root(chunk_ids);
		self.client
			.read_chunks(self.bucket_id, &data_root, chunk_ids.len() as u64, chunks)
			.await
			.map_err(lost_when_missing)
	}

	async fn read_blob(&self, id: H256, max_len: u64) -> Result<Vec<u8>, BackendError> {
		let chunks = max_len.div_ceil(CHUNK_SIZE as u64) + 1;
		let read = self
			.client
			.read_blob_prefix(self.bucket_id, &id, chunks)
			.await
			.map_err(lost_when_missing)?;
		if read.len() as u64 > max_len || compute_cid(&read) != id {
			return Err(BackendError::VerificationFailed);
		}
		Ok(read)
	}

	async fn head(&self) -> Result<Head<Self::Marker>, BackendError> {
		let empty = |marker| Head { root: None, used_bytes: 0, marker };
		let Some(commitment) = self.client.commitment(self.bucket_id).await? else {
			return Ok(empty(None));
		};
		let Some(leaf_index) = commitment.leaf_count.checked_sub(1) else {
			return Ok(empty(Some(commitment)));
		};
		let proof = self.client.mmr_proof(self.bucket_id, &commitment, leaf_index).await?;
		if !proof.verifies(leaf_index, &commitment) {
			return Err(BackendError::VerificationFailed);
		}
		Ok(Head {
			root: Some(proof.leaf.data_root),
			used_bytes: proof.leaf.total_size,
			marker: Some(commitment),
		})
	}

	async fn commit(
		&self,
		expected: &Head<Self::Marker>,
		leaves: &[H256],
	) -> Result<(), BackendError> {
		if self.client.commitment(self.bucket_id).await? != expected.marker {
			return Err(BackendError::Conflict);
		}
		let signed = self.client.commit(self.bucket_id, leaves).await?;
		*self.last_commitment.lock() = Some(signed);
		Ok(())
	}
}

impl From<ProviderError> for BackendError {
	fn from(error: ProviderError) -> Self {
		match error {
			ProviderError::VerificationFailed => Self::VerificationFailed,
			error => Self::Failed { reason: error.to_string() },
		}
	}
}

/// [`BackendError::Lost`] when the provider no longer has the data, which it
/// answers with 404.
fn lost_when_missing(error: ProviderError) -> BackendError {
	match error {
		ProviderError::Status { status: 404, .. } => BackendError::Lost,
		error => error.into(),
	}
}
