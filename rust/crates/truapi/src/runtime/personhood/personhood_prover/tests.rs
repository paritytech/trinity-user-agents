use futures::executor::block_on;

use super::*;
use crate::runtime::{
	membership::{
		BEST_BLOCK, GENESIS, MembersChain, RawEntry, RingExponent, RingVrfMultiContextProof,
		RingVrfProof, RingVrfPublicKey, included_member_in_collection, ring_in_collection,
		signer_with_entropy,
	},
	personhood::fixed_prover,
};

const PEOPLE_ENTROPY: [u8; 32] = [0x31; 32];
const LITE_ENTROPY: [u8; 32] = [0x11; 32];

fn candidate(collection: PersonhoodCollection, entropy: [u8; 32]) -> CollectionCandidate {
	CollectionCandidate { collection, entropy }
}

fn both_candidates() -> Vec<CollectionCandidate> {
	vec![
		candidate(PersonhoodCollection::People, PEOPLE_ENTROPY),
		candidate(PersonhoodCollection::LitePeople, LITE_ENTROPY),
	]
}

fn member_key(entropy: [u8; 32]) -> RingVrfPublicKey {
	signer_with_entropy(entropy).member_key().expect("a member key")
}

/// The entries placing the key of `entropy` alone in ring 0 of `collection`,
/// whose root commits to `included` keys.
fn ring_holding(
	collection: PersonhoodCollection,
	entropy: [u8; 32],
	included: u32,
) -> Vec<RawEntry> {
	let (id, key) = (collection.ring_collection(), member_key(entropy));
	let mut entries = ring_in_collection(id, 0, &[key], included);
	entries.push(included_member_in_collection(id, key, 0));
	entries
}

fn fixed_prover_on_chain(
	chain: &MembersChain,
	candidates: Vec<CollectionCandidate>,
) -> PersonhoodProver<'static> {
	let keys = block_on(FixedPersonhoodKeys::load(candidates)).expect("the keys load");
	PersonhoodProver::new(chain.prover(), GENESIS, Box::new(keys))
}

fn membership_collections(memberships: &[PersonhoodMembership<'_>]) -> Vec<PersonhoodCollection> {
	memberships.iter().map(|membership| membership.collection()).collect()
}

/// Callers choose a collection by order: Bulletin asks for LitePeople
/// first, PGAS for the strongest. The answer must keep the order asked.
#[test]
fn memberships_keep_the_order_the_caller_asks_in() {
	let chain = MembersChain::empty();
	let mut entries = ring_holding(PersonhoodCollection::People, PEOPLE_ENTROPY, 1);
	entries.extend(ring_holding(PersonhoodCollection::LitePeople, LITE_ENTROPY, 1));
	chain.store(BEST_BLOCK, entries);
	let prover = fixed_prover_on_chain(&chain, both_candidates());
	let lite_first = [PersonhoodCollection::LitePeople, PersonhoodCollection::People];

	let memberships = block_on(prover.memberships(&lite_first)).unwrap();

	assert_eq!(membership_collections(&memberships), lite_first.to_vec());
}

/// A person in one collection only is a member of that one: the other is
/// left out rather than failing the call.
#[test]
fn a_collection_the_person_is_not_in_is_left_out() {
	let chain = MembersChain::empty();
	chain.store(BEST_BLOCK, ring_holding(PersonhoodCollection::LitePeople, LITE_ENTROPY, 1));
	let prover = fixed_prover_on_chain(&chain, both_candidates());

	let memberships = block_on(prover.memberships(&PersonhoodCollection::ALL)).unwrap();

	assert_eq!(membership_collections(&memberships), vec![PersonhoodCollection::LitePeople]);
}

/// Keys that hold no secret for a collection, as fixed keys may, cannot be
/// a member of it.
#[test]
fn a_collection_without_a_key_is_left_out() {
	let chain = MembersChain::empty();
	let mut entries = ring_holding(PersonhoodCollection::People, PEOPLE_ENTROPY, 1);
	entries.extend(ring_holding(PersonhoodCollection::LitePeople, LITE_ENTROPY, 1));
	chain.store(BEST_BLOCK, entries);
	let lite_only = vec![candidate(PersonhoodCollection::LitePeople, LITE_ENTROPY)];
	let prover = fixed_prover_on_chain(&chain, lite_only);

	let memberships = block_on(prover.memberships(&PersonhoodCollection::ALL)).unwrap();

	assert_eq!(membership_collections(&memberships), vec![PersonhoodCollection::LitePeople]);
}

/// A device that can only prove light personhood must still get its
/// allowance when the full-personhood ring cannot be read.
#[test]
fn an_unreadable_collection_does_not_hide_a_readable_one() {
	let chain = MembersChain::empty();
	let mut entries = ring_holding(PersonhoodCollection::People, PEOPLE_ENTROPY, 2);
	entries.extend(ring_holding(PersonhoodCollection::LitePeople, LITE_ENTROPY, 1));
	chain.store(BEST_BLOCK, entries);
	let prover = fixed_prover_on_chain(&chain, both_candidates());

	let memberships = block_on(prover.memberships(&PersonhoodCollection::ALL)).unwrap();

	assert_eq!(membership_collections(&memberships), vec![PersonhoodCollection::LitePeople]);
}

/// Every collection failing is an outage, not an answer: reporting "no
/// membership" would let a caller conclude the person has no personhood.
#[test]
fn every_collection_failing_is_an_error() {
	let chain = MembersChain::empty();
	let mut entries = ring_holding(PersonhoodCollection::People, PEOPLE_ENTROPY, 2);
	entries.extend(ring_holding(PersonhoodCollection::LitePeople, LITE_ENTROPY, 2));
	chain.store(BEST_BLOCK, entries);
	let prover = fixed_prover_on_chain(&chain, both_candidates());

	let error = block_on(prover.memberships(&PersonhoodCollection::ALL)).map(|found| found.len());

	assert!(
		matches!(
			error,
			Err(PersonhoodProofError::Membership(MembershipProofError::Read(
				MembersReadError::IncompleteRing { .. }
			)))
		),
		"{error:?}"
	);
}

/// A key the pallet placed in a ring that has no root yet will be provable
/// once the root is built. Reporting "no membership" would make a PGAS
/// claim give up on the person instead of retrying.
#[test]
fn a_key_waiting_for_its_root_is_an_error_not_a_missing_membership() {
	let chain = MembersChain::empty();
	let id = PersonhoodCollection::People.ring_collection();
	let placed = included_member_in_collection(id, member_key(PEOPLE_ENTROPY), 0);
	chain.store(BEST_BLOCK, vec![placed]);
	let people_only = vec![candidate(PersonhoodCollection::People, PEOPLE_ENTROPY)];
	let prover = fixed_prover_on_chain(&chain, people_only);

	let error =
		block_on(prover.memberships(&[PersonhoodCollection::People])).map(|found| found.len());

	assert!(
		matches!(
			error,
			Err(PersonhoodProofError::Membership(MembershipProofError::RootPending { .. }))
		),
		"{error:?}"
	);
}

/// A person in no collection has no membership, which is an answer and not
/// an outage: callers report it as missing personhood.
#[test]
fn a_person_in_no_collection_has_no_memberships() {
	let chain = MembersChain::empty();
	let prover = fixed_prover_on_chain(&chain, both_candidates());

	let memberships = block_on(prover.memberships(&PersonhoodCollection::ALL)).unwrap();

	assert_eq!(membership_collections(&memberships), Vec::new());
}

/// A session that ends stops the search, even when a later collection would
/// answer: the claim policy waits for a session on this error.
#[test]
fn a_session_that_ends_stops_the_search() {
	let chain = MembersChain::empty();
	chain.store(BEST_BLOCK, ring_holding(PersonhoodCollection::LitePeople, LITE_ENTROPY, 1));
	let prover = PersonhoodProver::new(chain.prover(), GENESIS, Box::new(PeopleSessionEnded));

	let error = block_on(prover.memberships(&PersonhoodCollection::ALL)).map(|found| found.len());

	assert!(
		matches!(
			error,
			Err(PersonhoodProofError::Membership(MembershipProofError::Signer(
				RingVrfSignerError::SessionEnded
			)))
		),
		"{error:?}"
	);
}

/// A missing key must name itself: the durable PGAS policy reads it as "no
/// personhood" and stops retrying, where a read failure would be retried.
#[test]
fn a_signer_for_a_collection_without_a_key_is_refused() {
	let lite_only = [candidate(PersonhoodCollection::LitePeople, LITE_ENTROPY)];
	let prover = fixed_prover(&lite_only);

	let error = prover.signer(PersonhoodCollection::People).map(|_| ());

	assert!(
		matches!(
			error,
			Err(PersonhoodProofError::NoKey { collection: PersonhoodCollection::People })
		),
		"{error:?}"
	);
}

/// Keys whose People signer finds its session ended, and whose LitePeople
/// signer holds [`LITE_ENTROPY`].
struct PeopleSessionEnded;

impl PersonhoodKeys for PeopleSessionEnded {
	fn signer(&self, collection: PersonhoodCollection) -> Option<Box<dyn RingVrfSigner + '_>> {
		match collection {
			PersonhoodCollection::People => Some(Box::new(EndedSessionSigner)),
			PersonhoodCollection::LitePeople => Some(Box::new(signer_with_entropy(LITE_ENTROPY))),
		}
	}
}

/// A signer whose session ended before it was used.
struct EndedSessionSigner;

impl RingVrfSigner for EndedSessionSigner {
	fn member_key(&self) -> Result<RingVrfPublicKey, RingVrfSignerError> {
		Err(RingVrfSignerError::SessionEnded)
	}

	fn alias(&self, _context: &[u8; 32]) -> Result<[u8; 32], RingVrfSignerError> {
		Err(RingVrfSignerError::SessionEnded)
	}

	fn create_proof(
		&self,
		_ring: &[RingVrfPublicKey],
		_exponent: RingExponent,
		_context: &[u8; 32],
		_message: &[u8],
	) -> Result<RingVrfProof, RingVrfSignerError> {
		Err(RingVrfSignerError::SessionEnded)
	}

	fn create_multi_context_proof(
		&self,
		_ring: &[RingVrfPublicKey],
		_exponent: RingExponent,
		_contexts: &[[u8; 32]],
		_message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError> {
		Err(RingVrfSignerError::SessionEnded)
	}
}
