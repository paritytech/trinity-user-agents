//! [`MembersReader`]: the members pallet as the owner of ring keys reads it.

use subxt::utils::H256;

use super::{
	MemberInclusion, MembersReadError, MembersStorage, RingCollectionId, RingSnapshot,
	RingVrfPublicKey,
};
use crate::chain::StorageWatchError;

/// Reads where keys are in the rings of a collection, and whole rings to prove in.
///
/// [`MembersStorage`] reads them from a chain. A test can answer from rings that
/// exist only in the test.
#[async_trait::async_trait]
pub trait MembersReader: Send + Sync {
	/// See [`MembersStorage::member_inclusions`].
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
