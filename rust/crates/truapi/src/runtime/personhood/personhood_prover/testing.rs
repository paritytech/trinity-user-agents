//! Personhood keys and memberships for tests that never read a ring.

use futures::executor::block_on;
use subxt::utils::H256;

use super::{
	CollectionCandidate, FixedPersonhoodKeys, PersonhoodCollection, PersonhoodMembership,
	PersonhoodProver,
};
use crate::runtime::membership::{
	GENESIS, MembersChain, RingExponent, RingSnapshot, RingVrfSigner, signer_with_entropy,
};

/// A prover holding `candidates`, over a chain that stores no ring.
pub fn fixed_prover(candidates: &[CollectionCandidate]) -> PersonhoodProver<'static> {
	let keys = block_on(FixedPersonhoodKeys::load(candidates.to_vec())).expect("the keys load");
	PersonhoodProver::new(MembersChain::empty().prover(), GENESIS, Box::new(keys))
}

/// A membership in `collection` of the key derived from `entropy`, alone in
/// ring 0 at revision 0.
pub fn lone_membership(
	collection: PersonhoodCollection,
	entropy: [u8; 32],
) -> PersonhoodMembership<'static> {
	let signer = signer_with_entropy(entropy);
	let member = signer.member_key().expect("a member key");
	let ring = RingSnapshot {
		collection: collection.ring_collection(),
		ring_index: 0,
		revision: 0,
		exponent: RingExponent::R2e9,
		members: vec![member],
		at: H256::zero(),
	};
	membership_with_signer(collection, ring, Box::new(signer))
}

/// A membership in `collection` that proves with `signer` in `ring`, for a
/// test whose signer or ring no chain holds.
pub fn membership_with_signer<'a>(
	collection: PersonhoodCollection,
	ring: RingSnapshot,
	signer: Box<dyn RingVrfSigner + 'a>,
) -> PersonhoodMembership<'a> {
	PersonhoodMembership { collection, ring, signer }
}
