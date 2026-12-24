//! Where a key stands in a collection of the members pallet.

/// Whether and where a key is in a ring of its collection, read at one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberInclusion {
	/// Queued to join a ring. The key was never in one.
	Onboarding,
	/// Suspended. The key no longer proves membership, and the pallet keeps no
	/// ring index for it.
	Suspended,
	/// Placed in a ring. The ring's root commits to the key only once
	/// [`RingState::included`] reaches the key's place.
	Included {
		/// The page of the ring that lists the key.
		page: u32,
		/// The key's position within that page.
		position: u32,
		/// The ring.
		ring: RingState,
	},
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
