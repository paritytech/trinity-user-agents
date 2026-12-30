//! [`MembersReader`]: the reads of the members pallet that a proof of membership needs.

use subxt::utils::H256;

#[cfg(not(target_arch = "wasm32"))]
use super::MemberInclusion;
use super::{MembersReadError, MembersStorage, RingCollectionId, RingSnapshot, RingVrfPublicKey};
#[cfg(not(target_arch = "wasm32"))]
use crate::chain::StorageWatchError;

/// Reads where keys are in the rings of a collection, and whole rings to prove in.
///
/// [`MembersStorage`] reads them from a chain. A test can answer from rings that
/// exist only in the test.
#[async_trait::async_trait]
pub trait MembersReader: Send + Sync {
	/// See [`MembersStorage::members_pallet_index`].
	async fn members_pallet_index(&self, chain: H256) -> Result<u8, MembersReadError>;

	/// See [`MembersStorage::page_size`].
	async fn page_size(&self, chain: H256) -> Result<u32, MembersReadError>;

	/// See [`MembersStorage::member_ring_index`].
	async fn member_ring_index(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		member: RingVrfPublicKey,
	) -> Result<Option<u32>, MembersReadError>;

	/// See [`MembersStorage::member_inclusions`].
	#[cfg(not(target_arch = "wasm32"))]
	async fn member_inclusions(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		members: &[RingVrfPublicKey],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError>;

	/// See [`MembersStorage::read_ring_snapshot`].
	async fn read_ring_snapshot(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		ring_index: u32,
	) -> Result<RingSnapshot, MembersReadError>;
}

#[async_trait::async_trait]
impl MembersReader for MembersStorage {
	async fn members_pallet_index(&self, chain: H256) -> Result<u8, MembersReadError> {
		MembersStorage::members_pallet_index(self, chain).await
	}

	async fn page_size(&self, chain: H256) -> Result<u32, MembersReadError> {
		MembersStorage::page_size(self, chain).await
	}

	async fn member_ring_index(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		member: RingVrfPublicKey,
	) -> Result<Option<u32>, MembersReadError> {
		MembersStorage::member_ring_index(self, chain, at, collection, member).await
	}

	#[cfg(not(target_arch = "wasm32"))]
	async fn member_inclusions(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		members: &[RingVrfPublicKey],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		MembersStorage::member_inclusions(self, chain, at, collection, members).await
	}

	async fn read_ring_snapshot(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		ring_index: u32,
	) -> Result<RingSnapshot, MembersReadError> {
		MembersStorage::read_ring_snapshot(self, chain, at, collection, ring_index).await
	}
}
