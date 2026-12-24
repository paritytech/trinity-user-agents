//! The members pallet's storage entries and the parts of their values the
//! reader needs, decoded by field name.

use subxt::{
	constants,
	ext::scale_decode::DecodeAsType,
	storage::{DynamicAddress, dynamic},
};

use super::RingExponent;

/// The pallet every entry below belongs to.
pub const MEMBERS_PALLET: &str = "Members";

/// `Members.Members[(collection, key)]`: where a key stands in its collection.
pub fn member_position_entry() -> DynamicAddress<([u8; 32], [u8; 32]), MemberPosition> {
	dynamic(MEMBERS_PALLET, "Members")
}

/// `Members.Collections[collection]`: the collection's settings.
pub fn collection_entry() -> DynamicAddress<([u8; 32],), CollectionRecord> {
	dynamic(MEMBERS_PALLET, "Collections")
}

/// The name of the entry that holds each ring's counts.
pub const RING_STATUS_ENTRY: &str = "RingKeysStatus";

/// `Members.RingKeysStatus[(collection, ring)]`: how many keys the ring has.
pub fn ring_status_entry() -> DynamicAddress<([u8; 32], u32), RingStatusRecord> {
	dynamic(MEMBERS_PALLET, RING_STATUS_ENTRY)
}

/// `Members.Root[(collection, ring)]`: the ring's current root.
pub fn ring_root_entry() -> DynamicAddress<([u8; 32], u32), RingRootRecord> {
	dynamic(MEMBERS_PALLET, "Root")
}

/// `Members.RingKeys[(collection, ring, page)]`: one page of the ring's keys.
pub fn ring_keys_page_entry() -> DynamicAddress<([u8; 32], u32, u32), RingKeysPage> {
	dynamic(MEMBERS_PALLET, "RingKeys")
}

/// The name of the constant whose ring capacity is the size of a `RingKeys`
/// page.
pub const PAGE_EXPONENT_CONSTANT: &str = "MaxFlexibleRingExponent";

/// The constant whose ring capacity is the size of a `RingKeys` page.
pub fn page_exponent_constant() -> constants::DynamicAddress<RingExponent> {
	constants::dynamic(MEMBERS_PALLET, PAGE_EXPONENT_CONSTANT)
}

/// Where a key stands in its collection, decoded from `Members.Members`.
#[derive(Debug, DecodeAsType)]
pub enum MemberPosition {
	/// Queued to join a ring.
	Onboarding {},
	/// Placed in the ring `ring_index`.
	Included {
		/// The ring that holds the key.
		ring_index: u32,
		/// The page of the ring that lists the key.
		#[cfg(not(target_arch = "wasm32"))]
		ring_page: u32,
		/// The key's position within that page.
		#[cfg(not(target_arch = "wasm32"))]
		ring_position: u32,
	},
	/// Suspended; the key no longer proves membership.
	Suspended,
}

impl MemberPosition {
	/// The ring that holds the key, when the key is placed in one.
	pub fn included_ring_index(&self) -> Option<u32> {
		match self {
			Self::Included { ring_index, .. } => Some(*ring_index),
			Self::Onboarding {} | Self::Suspended => None,
		}
	}
}

/// The ring size of a collection, decoded from `Members.Collections`.
#[derive(Debug, DecodeAsType)]
pub struct CollectionRecord {
	/// The size class of the collection's rings.
	pub ring_size: RingExponent,
}

/// How many keys a ring has, and since when it is full, from
/// `Members.RingKeysStatus`.
#[derive(Debug, DecodeAsType)]
pub struct RingStatusRecord {
	/// The number of keys the ring lists.
	#[cfg(not(target_arch = "wasm32"))]
	pub total: u32,
	/// The number of keys, from the start of the ring, the root commits to.
	pub included: u32,
	/// When the ring stopped accepting keys, in Unix seconds.
	#[cfg(not(target_arch = "wasm32"))]
	pub immutable_since: Option<u64>,
}

/// The revision of a ring's root, decoded from `Members.Root`.
#[derive(Debug, DecodeAsType)]
pub struct RingRootRecord {
	/// How many times the root was rebuilt.
	pub revision: u32,
}

/// One page of a ring's keys, decoded from `Members.RingKeys`.
#[derive(Debug, DecodeAsType)]
pub struct RingKeysPage(pub Vec<[u8; 32]>);
