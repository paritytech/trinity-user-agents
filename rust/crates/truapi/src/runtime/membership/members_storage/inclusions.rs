//! Where many keys of one collection stand, read at one block.

use std::collections::HashMap;

use futures::future::try_join;
use itertools::Itertools;
use subxt::utils::H256;

use super::{
	super::{
		MemberInclusion, RingCollectionId, RingState, RingVrfPublicKey,
		members_entries::{
			MEMBERS_PALLET, MemberPosition, RING_STATUS_ENTRY, RingRootRecord, RingStatusRecord,
			member_position_entry, ring_root_entry, ring_status_entry,
		},
	},
	MembersStorage,
};
use crate::chain::{StorageEntryName, StorageWatchError};

/// One collection of one chain, read at one block.
#[derive(Clone, Copy)]
struct CollectionAtBlock {
	chain: H256,
	at: H256,
	collection: RingCollectionId,
}

impl MembersStorage {
	/// Whether and where each of `members` is in a ring of `collection`, in the
	/// order given, read at `at`.
	///
	/// `None` for a key the collection does not hold. Each ring is read once,
	/// however many of the keys it holds.
	pub async fn member_inclusions(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		members: &[RingVrfPublicKey],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		let source = CollectionAtBlock { chain, at, collection };
		let positions = self.read_positions(source, members).await?;
		let rings = self.read_ring_states(source, &included_ring_indices(&positions)).await?;
		let inclusions = positions
			.into_iter()
			.map(|position| Some(member_inclusion_from_position(position?, &rings)));
		Ok(inclusions.collect())
	}

	async fn read_positions(
		&self,
		source: CollectionAtBlock,
		members: &[RingVrfPublicKey],
	) -> Result<Vec<Option<MemberPosition>>, StorageWatchError> {
		let CollectionAtBlock { chain, at, collection } = source;
		let keys: Vec<([u8; 32], [u8; 32])> =
			members.iter().map(|member| (collection.0, member.0)).collect();
		self.storage.read_entries_at(chain, at, &member_position_entry(), &keys).await
	}

	/// The rings `ring_indices` names, by index.
	async fn read_ring_states(
		&self,
		source: CollectionAtBlock,
		ring_indices: &[u32],
	) -> Result<HashMap<u32, RingState>, StorageWatchError> {
		if ring_indices.is_empty() {
			return Ok(HashMap::new());
		}
		let CollectionAtBlock { chain, at, collection } = source;
		let keys: Vec<([u8; 32], u32)> =
			ring_indices.iter().map(|ring_index| (collection.0, *ring_index)).collect();
		let (status_entry, root_entry) = (ring_status_entry(), ring_root_entry());
		let read_statuses = self.storage.read_entries_at(chain, at, &status_entry, &keys);
		let read_roots = self.storage.read_entries_at(chain, at, &root_entry, &keys);
		let (statuses, roots) = try_join(read_statuses, read_roots).await?;
		let rings = ring_indices.iter().zip(statuses).zip(roots);
		rings
			.map(|((ring_index, status), root)| {
				let status = status.ok_or_else(missing_ring_status_error)?;
				Ok((*ring_index, ring_state(*ring_index, status, root)))
			})
			.collect()
	}
}

/// The ring of every included key in `positions`, each ring once.
fn included_ring_indices(positions: &[Option<MemberPosition>]) -> Vec<u32> {
	let members = positions.iter().flatten();
	members.filter_map(MemberPosition::included_ring_index).unique().collect()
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

/// `position` with the state of its ring, which `rings` holds.
fn member_inclusion_from_position(
	position: MemberPosition,
	rings: &HashMap<u32, RingState>,
) -> MemberInclusion {
	match position {
		MemberPosition::Onboarding {} => MemberInclusion::Onboarding,
		MemberPosition::Suspended => MemberInclusion::Suspended,
		MemberPosition::Included { ring_index, ring_page, ring_position } => {
			let ring = *rings.get(&ring_index).expect("the ring of every position was read");
			MemberInclusion::Included { page: ring_page, position: ring_position, ring }
		},
	}
}
