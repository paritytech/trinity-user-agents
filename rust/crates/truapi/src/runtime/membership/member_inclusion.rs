//! Where a key stands in a collection of the members pallet.

use super::{RingCollectionId, RingVrfPublicKey};

/// A key, and the collection that it is looked up in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionMember {
	/// The collection.
	pub collection: RingCollectionId,
	/// The key.
	pub key: RingVrfPublicKey,
}

/// Whether and where a key is in a ring of its collection, read at one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberInclusion {
	/// Queued to join a ring. The key was never in one.
	Onboarding,
	/// Suspended. The key no longer proves membership, and the pallet keeps no
	/// ring index for it.
	Suspended,
	/// Listed in a ring. The ring's root commits to the key only once
	/// [`RingState::included`] counts it.
	Included {
		/// The page of the ring that lists the key.
		page: u32,
		/// The key's position within that page.
		position: u32,
		/// The ring.
		ring: RingState,
	},
}

impl MemberInclusion {
	/// Whether the root of the key's ring commits to the key, so that the key can prove its
	/// membership. A page of a ring lists `page_size` keys.
	pub fn is_in_root(&self, page_size: u32) -> bool {
		match self {
			Self::Included { page, position, ring } => {
				PositionInRing { page: *page, position: *position }
					.is_in_root(ring.included, page_size)
			},
			Self::Onboarding | Self::Suspended => false,
		}
	}
}

/// Where a ring lists a key.
pub struct PositionInRing {
	/// The page of the ring.
	pub page: u32,
	/// The key's position within that page.
	pub position: u32,
}

impl PositionInRing {
	/// Whether the root of the ring commits to the key. A root commits to the first
	/// `included` keys of the whole ring, whose pages list `page_size` keys each.
	pub fn is_in_root(&self, included: u32, page_size: u32) -> bool {
		let index_in_ring = u64::from(self.page) * u64::from(page_size) + u64::from(self.position);
		u64::from(included) > index_in_ring
	}
}

/// One ring without its keys, read at one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingState {
	/// The ring's index within its collection.
	pub ring_index: u32,
	/// The revision of the ring's root, and 0 before the ring has a root.
	pub revision: u32,
	/// How many keys the ring lists.
	pub members: u32,
	/// How many of them, from the start of the ring, its root commits to.
	pub included: u32,
	/// When the ring stopped accepting keys, in Unix seconds. `None` while it
	/// still accepts them.
	pub immutable_since: Option<u64>,
}
