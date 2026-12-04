//! [`BlobBackend`]: what a product's file tree needs from the storage that
//! keeps it.
//!
//! [`super::tree::Tree`] reads and writes through this trait, so the tree
//! works the same over every backend. Each backend has its own blob ids and
//! its own way to verify them, its own place for the root, and its own commit.
//! Blobs reach a backend already encrypted.

use core::ops::Range;

use subxt::utils::H256;

/// Why a backend request failed.
#[derive(Debug, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum BackendError {
	/// The backend served data that does not match its id or proof.
	#[display("the backend served data that does not verify")]
	VerificationFailed,
	/// The backend no longer has a blob.
	#[display("the backend no longer has the data")]
	Lost,
	/// Another writer moved the root since it was read.
	#[display("another writer committed first")]
	Conflict,
	/// The product's plan has no room for the write.
	#[display("the plan has no room for the write")]
	QuotaExhausted,
	/// The backend has no room for anyone.
	#[display("the backend is full")]
	StorageFull,
	/// A write was attempted without the key that signs it.
	#[display("writing needs the product's storage key")]
	NoWriteKey,
	/// The request failed for another reason.
	#[display("{reason}")]
	Failed {
		/// Why.
		reason: String,
	},
}

/// What the root of a product's tree is, as a backend last saw it.
pub struct Head<Marker> {
	/// The root directory's id, or `None` while the product has stored
	/// nothing.
	pub root: Option<H256>,
	/// Bytes the backend keeps for the product, including blobs no file
	/// refers to any more.
	pub used_bytes: u64,
	/// What the backend checks at commit time to tell whether the root moved.
	pub marker: Marker,
}

/// The storage a product's file tree lives in.
#[async_trait::async_trait]
pub trait BlobBackend: Send + Sync {
	/// What [`Head::marker`] holds.
	type Marker: Send + Sync;

	/// The id directories and manifests of this tree record as their owner.
	fn bucket_id(&self) -> u64;

	/// Store one chunk of a file's content, at most `CHUNK_SIZE` bytes, and
	/// return its id.
	async fn put_chunk(&self, chunk: &[u8]) -> Result<H256, BackendError>;

	/// Finish a file's content once every chunk is stored. Returns the leaf the
	/// commit must cover for the content, if the backend needs one.
	async fn finish_content(&self, chunk_ids: &[H256]) -> Result<Option<H256>, BackendError>;

	/// Store a directory or manifest blob and return its id.
	async fn put_blob(&self, blob: &[u8]) -> Result<H256, BackendError>;

	/// The chunks `chunks` of the content whose chunk ids, in order, are
	/// `chunk_ids`, each verified against its id.
	async fn read_chunks(
		&self,
		chunk_ids: &[H256],
		chunks: Range<u64>,
	) -> Result<Vec<Vec<u8>>, BackendError>;

	/// The blob `id`, of at most `max_len` bytes, verified against `id`.
	async fn read_blob(&self, id: H256, max_len: u64) -> Result<Vec<u8>, BackendError>;

	/// The current root.
	async fn head(&self) -> Result<Head<Self::Marker>, BackendError>;

	/// Make the last of `leaves` the root, keeping the others, unless the
	/// root moved since `expected` was read, which fails with
	/// [`BackendError::Conflict`].
	async fn commit(
		&self,
		expected: &Head<Self::Marker>,
		leaves: &[H256],
	) -> Result<(), BackendError>;
}
