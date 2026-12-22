use futures::executor::block_on;

use super::*;
use crate::runtime::membership::{
	RingExponent, RingVrfMultiContextProof,
	testing::{
		BEST_BLOCK, COLLECTION, GENESIS, MembersChain, RING_REVISION, distinct_keys, entropy_keys,
		entropy_signer, included_member, ring,
	},
};

const RING_INDEX: u32 = 3;
const CONTEXT: [u8; 32] = [0x77; 32];

fn selector_for_block(at: Option<H256>) -> RingSelector {
	RingSelector { chain: GENESIS, collection: COLLECTION, at }
}

/// A chain holding, at `block`, ring `ring_index` of the keys of seeds 1 to
/// 3, with seed 2's key placed in it.
fn store_ring_with_seed_two(chain: &MembersChain, block: u64, ring_index: u32) {
	let keys = entropy_keys(&[1, 2, 3]);
	let mut entries = ring(ring_index, &keys, 3);
	entries.push(included_member(keys[1], ring_index));
	chain.store(block, entries);
}

/// Callers that pass no block read the best head, where a new member
/// appears first, and a caller that pins a block, as coinage does, reads
/// exactly that block.
#[test]
fn reads_the_ring_at_the_best_head_or_at_the_pinned_block() {
	let chain = MembersChain::empty();
	store_ring_with_seed_two(&chain, BEST_BLOCK, RING_INDEX);
	store_ring_with_seed_two(&chain, 4, RING_INDEX + 1);
	let (prover, signer) = (chain.prover(), entropy_signer(2));
	let pinned = Some(chain.block_hash(4));

	let at_best = block_on(prover.member_ring(&signer, selector_for_block(None))).unwrap();
	let at_pinned = block_on(prover.member_ring(&signer, selector_for_block(pinned))).unwrap();

	assert_eq!(at_best.ring_index, RING_INDEX);
	assert_eq!(at_pinned.ring_index, RING_INDEX + 1);
}

/// A key the pallet places in no ring has nothing to prove in.
#[test]
fn a_key_in_no_ring_is_not_a_member() {
	let chain = MembersChain::empty();
	store_ring_with_seed_two(&chain, BEST_BLOCK, RING_INDEX);

	let error = block_on(chain.prover().member_ring(&entropy_signer(1), selector_for_block(None)));

	assert!(matches!(error, Err(MembershipProofError::NotMember { .. })), "{error:?}");
}

/// A key placed in a ring but past the keys its root commits to cannot be
/// proved yet, since the chain verifies against the root. It will be once
/// the root is rebuilt, so callers can retry rather than give up.
#[test]
fn a_key_past_the_included_keys_waits_for_the_root() {
	let chain = MembersChain::empty();
	let keys = entropy_keys(&[1, 2, 3]);
	let mut entries = ring(RING_INDEX, &keys, 2);
	entries.push(included_member(keys[2], RING_INDEX));
	chain.store(BEST_BLOCK, entries);

	let error = block_on(chain.prover().member_ring(&entropy_signer(3), selector_for_block(None)));

	let pending =
		matches!(error, Err(MembershipProofError::RootPending { ring_index: RING_INDEX, .. }));
	assert!(pending, "{error:?}");
}

/// A key placed in a ring that has no root yet also waits for the root,
/// rather than reading as a key in no ring.
#[test]
fn a_key_in_a_ring_without_a_root_waits_for_the_root() {
	let chain = MembersChain::empty();
	let keys = entropy_keys(&[1]);
	chain.store(BEST_BLOCK, vec![included_member(keys[0], RING_INDEX)]);

	let error = block_on(chain.prover().member_ring(&entropy_signer(1), selector_for_block(None)));

	let pending =
		matches!(error, Err(MembershipProofError::RootPending { ring_index: RING_INDEX, .. }));
	assert!(pending, "{error:?}");
}

/// The verifier needs the ring index and revision the proof was made in.
#[test]
fn a_proof_names_the_ring_and_revision_it_was_made_in() {
	let chain = MembersChain::empty();
	store_ring_with_seed_two(&chain, BEST_BLOCK, RING_INDEX);
	let signer = entropy_signer(2);

	let made = block_on(chain.prover().create_ring_vrf_proof(
		&signer,
		selector_for_block(None),
		&CONTEXT,
		b"message",
	))
	.unwrap();

	assert_eq!(made.ring_index, RING_INDEX);
	assert_eq!(made.ring_revision, RING_REVISION);
	assert_eq!(made.proof.alias, signer.alias(&CONTEXT).unwrap());
}

/// Coinage proves many vouchers against one snapshot. A voucher the ring
/// does not hold must fail before its signer spends time on a proof.
#[test]
fn a_snapshot_refuses_a_signer_it_does_not_hold_without_proving() {
	let chain = MembersChain::empty();
	store_ring_with_seed_two(&chain, BEST_BLOCK, RING_INDEX);
	let snapshot =
		block_on(chain.prover().member_ring(&entropy_signer(2), selector_for_block(None))).unwrap();
	let outsider = UnprovingSigner(distinct_keys(1)[0]);

	let error = snapshot.create_proof(&outsider, &CONTEXT, b"message");

	assert!(matches!(error, Err(MembershipProofError::NotMember { .. })), "{error:?}");
}

/// A product names the members pallet's instance in its ring location; a
/// location naming another pallet is no ring of this chain.
#[test]
fn a_ring_location_must_name_the_members_pallet() {
	let chain = MembersChain::empty();
	let location = |instance: u8| RingLocation {
		chain_id: GENESIS.0,
		junctions: vec![
			RingLocationJunction::PalletInstance(instance),
			RingLocationJunction::CollectionId(COLLECTION.0.to_vec()),
		],
	};

	let members = block_on(chain.prover().ring_selector(&location(67))).unwrap();
	let other = block_on(chain.prover().ring_selector(&location(68)));

	assert_eq!(members, selector_for_block(None));
	assert!(matches!(other, Err(MembershipProofError::UnknownRingLocation)), "{other:?}");
}

/// A ring location must name the collection whose rings it means.
#[test]
fn a_ring_location_without_a_collection_is_unknown() {
	let chain = MembersChain::empty();
	let location = RingLocation {
		chain_id: GENESIS.0,
		junctions: vec![RingLocationJunction::PalletInstance(67)],
	};

	let selected = block_on(chain.prover().ring_selector(&location));

	assert!(matches!(selected, Err(MembershipProofError::UnknownRingLocation)), "{selected:?}");
}

/// A signer that holds `key` and fails the test if asked to prove.
struct UnprovingSigner(RingVrfPublicKey);

impl RingVrfSigner for UnprovingSigner {
	fn member_key(&self) -> Result<RingVrfPublicKey, RingVrfSignerError> {
		Ok(self.0)
	}

	fn alias(&self, _context: &[u8; 32]) -> Result<[u8; 32], RingVrfSignerError> {
		panic!("the snapshot must not ask for an alias")
	}

	fn create_proof(
		&self,
		_ring: &[RingVrfPublicKey],
		_exponent: RingExponent,
		_context: &[u8; 32],
		_message: &[u8],
	) -> Result<RingVrfProof, RingVrfSignerError> {
		panic!("the snapshot must not prove for a key it does not hold")
	}

	fn create_multi_context_proof(
		&self,
		_ring: &[RingVrfPublicKey],
		_exponent: RingExponent,
		_contexts: &[[u8; 32]],
		_message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError> {
		panic!("the snapshot must not prove for a key it does not hold")
	}
}

/// Products receive these errors in the RFC-0024 proof response, and react
/// to `NotMember` and `RingNotFound` differently from a passing failure.
#[test]
fn a_missing_member_or_ring_keeps_its_ring_vrf_variant() {
	let member = RingVrfPublicKey([1; 32]);
	let not_member = MembershipProofError::NotMember { member, collection: COLLECTION };
	let pallet_missing = MembersReadError::PalletMissing { chain: GENESIS };
	let ring_missing = MembersReadError::RingNotFound { collection: COLLECTION, ring_index: 3 };
	let session_ended = MembershipProofError::from(RingVrfSignerError::SessionEnded);

	assert_eq!(RingVrfError::from(not_member), RingVrfError::NotMember);
	let root_pending = MembershipProofError::RootPending { collection: COLLECTION, ring_index: 3 };
	assert_eq!(RingVrfError::from(root_pending), RingVrfError::NotMember);
	let unknown_location = MembershipProofError::UnknownRingLocation;
	assert_eq!(RingVrfError::from(unknown_location), RingVrfError::RingNotFound);
	let pallet_missing = MembershipProofError::from(pallet_missing);
	assert_eq!(RingVrfError::from(pallet_missing), RingVrfError::RingNotFound);
	let ring_missing = MembershipProofError::from(ring_missing);
	assert_eq!(RingVrfError::from(ring_missing), RingVrfError::RingNotFound);
	let disconnected = RingVrfError::from(AuthorityError::Disconnected);
	assert_eq!(RingVrfError::from(session_ended), disconnected);
}

/// A failed read is a passing failure for the product, which still needs to
/// know why.
#[test]
fn a_failed_read_reaches_the_product_as_unknown_with_its_reason() {
	let incomplete = || MembersReadError::IncompleteRing {
		collection: COLLECTION,
		ring_index: 3,
		included: 2,
		found: 1,
	};
	let unreachable = || StorageWatchError::from(RuntimeFailure::host_failure("test", "down"));

	let incomplete_reason = incomplete().to_string();
	let incomplete_error = MembershipProofError::from(incomplete());
	let expected = RingVrfError::Unknown { reason: incomplete_reason };
	assert_eq!(RingVrfError::from(incomplete_error), expected);
	let unreachable_reason = unreachable().to_string();
	let unreachable_error = MembershipProofError::from(MembersReadError::from(unreachable()));
	let expected = RingVrfError::Unknown { reason: unreachable_reason };
	assert_eq!(RingVrfError::from(unreachable_error), expected);
}
