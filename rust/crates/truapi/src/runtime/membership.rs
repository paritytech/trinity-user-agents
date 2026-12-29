//! Ring membership: the rings of the members pallet, and ring-VRF proofs that
//! a key belongs to one.
//!
//! [`MembershipProver`] is the entry point. It finds the ring whose root
//! commits to a [`RingVrfSigner`]'s key, through [`MembersStorage`], and the
//! signer proves in the resulting [`RingSnapshot`].

#[cfg(not(target_arch = "wasm32"))]
mod member_inclusion;
mod members_entries;
#[cfg(not(target_arch = "wasm32"))]
mod members_reader;
mod members_storage;
mod membership_prover;
mod ring_snapshot;
mod ring_vrf_signer;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod testing;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub use testing::{
	BEST_BLOCK, COLLECTION, GENESIS, MembersChain, RING_REVISION, RawEntry, entropy_signer,
	included_member, included_member_in_collection, ring, ring_in_collection, signer_with_entropy,
	verified_alias,
};

pub use crate::runtime::vrf::RingVrfPublicKey;
#[cfg(not(target_arch = "wasm32"))]
pub use member_inclusion::{CollectionMember, MemberInclusion, PositionInRing, RingState};
#[cfg(not(target_arch = "wasm32"))]
pub use members_reader::MembersReader;
pub use members_storage::{MembersReadError, MembersStorage};
pub use membership_prover::{
	MembershipProofError, MembershipProver, RingSelector, RingVrfMembershipProof,
};
pub use ring_snapshot::{RingCollectionId, RingExponent, RingSnapshot};
pub use ring_vrf_signer::{
	EntropyRingVrfSigner, RingVrfMultiContextProof, RingVrfProof, RingVrfSigner, RingVrfSignerError,
};
