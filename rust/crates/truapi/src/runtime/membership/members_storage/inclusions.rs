//! Where many keys stand in their collections, read at one block.

use std::collections::HashMap;

use futures::future::try_join;
use itertools::Itertools;
use subxt::utils::H256;

use super::{
	super::{
		CollectionMember, MemberInclusion, RingCollectionId, RingState,
		members_entries::{
			MEMBERS_PALLET, MemberPosition, RING_STATUS_ENTRY, RingRootRecord, RingStatusRecord,
			member_position_entry, ring_root_entry, ring_status_entry,
		},
	},
	MembersStorage,
};
use crate::chain::{StorageEntryName, StorageWatchError};

/// One ring among those of every collection.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RingInCollection {
	collection: RingCollectionId,
	ring_index: u32,
}

impl MembersStorage {
	/// Whether and where each of `members` is in a ring of its collection, in the
	/// order given, read at `at`.
	///
	/// `None` for a key that its collection does not hold. The keys of all collections
	/// are read together, and each ring once, however many of the keys it holds.
	pub async fn member_inclusions(
		&self,
		chain: H256,
		at: H256,
		members: &[CollectionMember],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		let positions = self.read_positions(chain, at, members).await?;
		let member_rings: Vec<Option<RingInCollection>> = members
			.iter()
			.zip(&positions)
			.map(|(member, position)| find_ring(member.collection, position.as_ref()?))
			.collect();
		let rings: Vec<RingInCollection> =
			member_rings.iter().flatten().copied().unique().collect();
		let ring_states = self.read_ring_states(chain, at, &rings).await?;
		let inclusions = positions.into_iter().zip(member_rings).map(|(position, ring)| {
			let ring_state = ring.and_then(|ring| ring_states.get(&ring).copied());
			Some(member_inclusion_from_position(position?, ring_state))
		});
		Ok(inclusions.collect())
	}

	async fn read_positions(
		&self,
		chain: H256,
		at: H256,
		members: &[CollectionMember],
	) -> Result<Vec<Option<MemberPosition>>, StorageWatchError> {
		let keys: Vec<([u8; 32], [u8; 32])> =
			members.iter().map(|member| (member.collection.0, member.key.0)).collect();
		self.storage.read_entries_at(chain, at, &member_position_entry(), &keys).await
	}

	/// The state of each of `rings`.
	async fn read_ring_states(
		&self,
		chain: H256,
		at: H256,
		rings: &[RingInCollection],
	) -> Result<HashMap<RingInCollection, RingState>, StorageWatchError> {
		let keys: Vec<([u8; 32], u32)> =
			rings.iter().map(|ring| (ring.collection.0, ring.ring_index)).collect();
		let (status_entry, root_entry) = (ring_status_entry(), ring_root_entry());
		let read_statuses = self.storage.read_entries_at(chain, at, &status_entry, &keys);
		let read_roots = self.storage.read_entries_at(chain, at, &root_entry, &keys);
		let (statuses, roots) = try_join(read_statuses, read_roots).await?;
		let states = rings.iter().zip(statuses).zip(roots);
		states
			.map(|((ring, status), root)| {
				let status = status.ok_or_else(missing_ring_status_error)?;
				Ok((*ring, ring_state(ring.ring_index, status, root)))
			})
			.collect()
	}
}

/// The ring of `collection` that lists the key at `position`. None for a key in no ring.
fn find_ring(
	collection: RingCollectionId,
	position: &MemberPosition,
) -> Option<RingInCollection> {
	let ring_index = position.included_ring_index()?;
	Some(RingInCollection { collection, ring_index })
}

/// The error for a ring that reads as having no status. The pallet gives a ring
/// without a stored one the status of an empty ring, so the read always has a
/// value unless the runtime changed.
fn missing_ring_status_error() -> StorageWatchError {
	let entry =
		StorageEntryName { pallet: MEMBERS_PALLET.to_owned(), entry: RING_STATUS_ENTRY.to_owned() };
	let reason = "the entry has no default for a ring without a status".to_owned();
	StorageWatchError::Incompatible { entry, reason }
}

fn ring_state(
	ring_index: u32,
	status: RingStatusRecord,
	root: Option<RingRootRecord>,
) -> RingState {
	let RingStatusRecord { total, included, immutable_since } = status;
	let revision = root.map_or(0, |root| root.revision);
	RingState { ring_index, revision, members: total, included, immutable_since }
}

/// `position` with the state of its ring, which is given for every key in a ring.
fn member_inclusion_from_position(
	position: MemberPosition,
	ring: Option<RingState>,
) -> MemberInclusion {
	match position {
		MemberPosition::Onboarding {} => MemberInclusion::Onboarding,
		MemberPosition::Suspended => MemberInclusion::Suspended,
		MemberPosition::Included { ring_page, ring_position, .. } => {
			let ring = ring.expect("the ring of every position was read");
			MemberInclusion::Included { page: ring_page, position: ring_position, ring }
		},
	}
}
