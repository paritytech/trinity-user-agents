//! Personhood keys and memberships for tests that never read a ring.

use futures::executor::block_on;
use subxt::utils::H256;
use zeroize::Zeroizing;

use super::{FixedPersonhoodKeys, PersonhoodMembership, PersonhoodProver};
use crate::runtime::{
	membership::{EntropyRingVrfSigner, GENESIS, MembersChain, RingExponent, RingSnapshot, RingVrfSigner},
	statement_allowance::{CollectionCandidate, collection::PersonhoodCollection},
	vrf,
};

/// A signer for the key derived from `entropy`.
pub fn signer_with_entropy(entropy: [u8; 32]) -> EntropyRingVrfSigner {
	let vrf = block_on(vrf::load()).expect("native builds link the ring-VRF operations");
	EntropyRingVrfSigner::new(Zeroizing::new(entropy), vrf)
}

/// A prover holding `candidates`, over a chain that stores no ring.
pub fn fixed_prover(candidates: &[CollectionCandidate]) -> PersonhoodProver<'static> {
	let keys = block_on(FixedPersonhoodKeys::load(candidates.to_vec())).expect("the keys load");
	PersonhoodProver::new(MembersChain::empty().prover(), GENESIS, Box::new(keys))
}

/// A membership in `collection` of the key derived from `entropy`, alone in
/// ring 0 at revision 0.
pub fn membership_of(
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
	PersonhoodMembership { collection, ring, signer: Box::new(signer) }
}
