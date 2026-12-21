//! Ring membership: the rings of the members pallet, and ring-VRF proofs that
//! a key belongs to one.
//!
//! [`MembersStorage`] reads a collection's rings at one block, and a
//! [`RingSnapshot`] holds one ring as its root commits to it.

mod members_entries;
mod members_storage;
mod ring_snapshot;
mod ring_vrf_signer;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod testing;

pub use members_storage::{MembersReadError, MembersStorage};
pub use ring_snapshot::{RingCollectionId, RingExponent, RingSnapshot};
pub use ring_vrf_signer::RingVrfPublicKey;
