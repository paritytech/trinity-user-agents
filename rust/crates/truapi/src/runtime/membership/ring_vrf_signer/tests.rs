use verifiable::{
	GenerateVerifiable,
	ring::{
		RingDomainSize, StaticChunk,
		ark_vrf::ring::SrsLookup,
		bandersnatch::{BandersnatchSha512Ell2, BandersnatchVrfVerifiable},
		ring_verifier_builder_params,
	},
};

use super::*;
use crate::runtime::membership::testing::{entropy_keys, entropy_signer};

const CONTEXT: [u8; 32] = [0x77; 32];
const SECOND_CONTEXT: [u8; 32] = [0x78; 32];

/// The members commitment a verifier builds from `ring`, in `domain`.
fn ring_members(
	domain: RingDomainSize,
	ring: &[RingVrfPublicKey],
) -> <BandersnatchVrfVerifiable as GenerateVerifiable>::Members {
	let builder = ring_verifier_builder_params::<BandersnatchSha512Ell2>(domain);
	let lookup = |range: core::ops::Range<usize>| {
		(&builder)
			.lookup(range)
			.map(|chunks| chunks.into_iter().map(StaticChunk).collect())
			.ok_or(())
	};
	let mut members = BandersnatchVrfVerifiable::start_members(domain);
	BandersnatchVrfVerifiable::push_members(&mut members, ring.iter().map(|key| key.0), lookup)
		.expect("the ring fits the domain");
	BandersnatchVrfVerifiable::finish_members(members)
}

/// Each ring size class with the domain the chain verifies its proofs in:
/// `2^(e + 2)`, as the pallet's `RingExponent` and `verifiable` pair them.
const DOMAIN_OF_EACH_SIZE: [(RingExponent, RingDomainSize); 3] = [
	(RingExponent::R2e9, RingDomainSize::Domain11),
	(RingExponent::R2e10, RingDomainSize::Domain12),
	(RingExponent::R2e14, RingDomainSize::Domain16),
];

/// The chain verifies a proof in the domain of the ring's size class, over
/// the ring's keys in order. A wrong domain or key order fails there, so the
/// proof must verify for every size class.
#[test]
fn a_proof_verifies_in_the_domain_of_each_ring_size() {
	let ring = entropy_keys(&[1, 2, 3]);
	let signer = entropy_signer(2);

	for (exponent, domain) in DOMAIN_OF_EACH_SIZE {
		let made = signer.create_proof(&ring, exponent, &CONTEXT, b"message").unwrap();
		let proof = made.proof.try_into().expect("the proof fits its bound");
		let members = ring_members(domain, &ring);

		let verified =
			BandersnatchVrfVerifiable::validate(domain, &proof, &members, &CONTEXT, b"message");

		assert_eq!(verified, Ok(made.alias), "{exponent:?}");
	}
}

/// Honour proves one vote over its subject and point contexts. The proof must
/// verify over both, revealing the key's alias in each.
#[test]
fn a_multi_context_proof_verifies_over_every_context() {
	let ring = entropy_keys(&[1, 2, 3]);
	let signer = entropy_signer(2);
	let contexts = [CONTEXT, SECOND_CONTEXT];
	let (exponent, domain) = DOMAIN_OF_EACH_SIZE[1];

	let made = signer.create_multi_context_proof(&ring, exponent, &contexts, b"vote").unwrap();
	let proof = made.proof.try_into().expect("the proof fits its bound");
	let context_refs: Vec<&[u8]> = contexts.iter().map(|context| context.as_slice()).collect();
	let members = ring_members(domain, &ring);
	let verified = BandersnatchVrfVerifiable::validate_multi_context(
		domain,
		&proof,
		&members,
		&context_refs,
		b"vote",
	);

	assert_eq!(verified.map(|aliases| aliases.to_vec()), Ok(made.aliases));
}

/// A ring-VRF module that does not match the runtime can return a proof of
/// another length. The chain would reject it, so the signer refuses it first
/// and names both lengths.
#[test]
fn a_proof_of_the_wrong_length_is_refused() {
	let short_proof = vec![0u8; 784];

	let error = require_proof_length(&short_proof, 1).unwrap_err();

	let RingVrfSignerError::Vrf(RingVrfError::Unknown { reason }) = error else {
		panic!("expected an unknown ring-VRF failure, got {error}");
	};
	assert_eq!(reason, "ring-VRF proof is 784 bytes, expected 785");
}

/// Each context after the first adds its 32-byte output to the proof.
#[test]
fn a_proof_over_three_contexts_is_longer_by_two_outputs() {
	assert_eq!(expected_proof_length(3), 849);
}
