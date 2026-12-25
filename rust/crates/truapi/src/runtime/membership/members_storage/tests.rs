use futures::executor::block_on;

use super::*;
use crate::{
	chain::{Node, serve},
	runtime::membership::{
		CollectionMember, MemberInclusion, RingExponent, RingState,
		testing::{
			BEST_BLOCK, COLLECTION, GENESIS, MembersChain, PAGE_SIZE, RING_REVISION, RingPosition,
			distinct_keys, full_ring_without_root, included_member, member_at_position,
			onboarding_member, ring, ring_header, ring_in_collection, ring_page, suspended_member,
		},
	},
};

const RING_INDEX: u32 = 3;

fn ring_at_best(chain: &MembersChain) -> Result<RingSnapshot, MembersReadError> {
	let at = chain.block_hash(BEST_BLOCK);
	block_on(chain.storage().read_ring_snapshot(GENESIS, at, COLLECTION, RING_INDEX))
}

/// A proof must commit to exactly the keys the root holds, in ring order. A
/// ring larger than one page spreads them over several pages, and keys past
/// `included` are not in the root yet.
#[test]
fn reads_every_page_in_order_and_cuts_the_ring_to_its_included_keys() {
	let chain = MembersChain::empty();
	let keys = distinct_keys(PAGE_SIZE + 45);
	let included = u32::try_from(PAGE_SIZE + 35).unwrap();
	chain.store(BEST_BLOCK, ring(RING_INDEX, &keys, included));

	let snapshot = ring_at_best(&chain).unwrap();

	let expected = RingSnapshot {
		collection: COLLECTION,
		ring_index: RING_INDEX,
		revision: RING_REVISION,
		exponent: RingExponent::R2e9,
		members: keys[..PAGE_SIZE + 35].to_vec(),
		at: chain.block_hash(BEST_BLOCK),
	};
	assert_eq!(snapshot, expected);
}

/// A page the node does not hold must fail the read rather than shrink the
/// ring, or a member on that page would read as no member at all.
#[test]
fn a_missing_page_is_an_incomplete_ring() {
	let chain = MembersChain::empty();
	let keys = distinct_keys(PAGE_SIZE + 10);
	let included = u32::try_from(keys.len()).unwrap();
	let mut entries = ring_header(RING_INDEX, keys.len(), included);
	entries.push(ring_page(RING_INDEX, 1, &keys[PAGE_SIZE..]));
	chain.store(BEST_BLOCK, entries);

	let error = ring_at_best(&chain).unwrap_err();

	assert!(
		matches!(error, MembersReadError::IncompleteRing { included: 265, found: 10, .. }),
		"{error}"
	);
}

/// Without a root there is nothing to prove against.
#[test]
fn a_ring_without_a_root_is_not_found() {
	let chain = MembersChain::empty();

	let error = ring_at_best(&chain).unwrap_err();

	assert!(
		matches!(error, MembersReadError::RingNotFound { collection: COLLECTION, ring_index: 3 }),
		"{error}"
	);
}

/// Only a key placed in a ring has a ring to prove in. A suspended key keeps
/// its place in the root until the pallet's cleanup, but no longer proves
/// membership.
#[test]
fn only_an_included_key_has_a_ring_index() {
	let chain = MembersChain::empty();
	let [included, onboarding, suspended, absent] = distinct_keys(4).try_into().unwrap();
	chain.store(
		BEST_BLOCK,
		vec![
			included_member(included, RING_INDEX),
			onboarding_member(onboarding),
			suspended_member(suspended),
		],
	);
	let storage = chain.storage();
	let at = chain.block_hash(BEST_BLOCK);
	let member_ring_index =
		|member| block_on(storage.member_ring_index(GENESIS, at, COLLECTION, member));

	let indices: Vec<Option<u32>> = [included, onboarding, suspended, absent]
		.map(|member| member_ring_index(member).unwrap())
		.into();

	assert_eq!(indices, vec![Some(RING_INDEX), None, None, None]);
}

const FULL_RING_INDEX: u32 = 4;
const FULL_RING_SINCE: u64 = 1_800_000_000;

/// A ring that still takes members, of which the root includes 290.
const OPEN_RING: RingState = RingState {
	ring_index: RING_INDEX,
	revision: RING_REVISION,
	members: 300,
	included: 290,
	immutable_since: None,
};

/// A full ring whose root is not built yet, so nothing can be proved in it.
const FULL_RING: RingState = RingState {
	ring_index: FULL_RING_INDEX,
	revision: 0,
	members: 767,
	included: 0,
	immutable_since: Some(FULL_RING_SINCE),
};

/// [`OPEN_RING`] and [`FULL_RING`], with `open` on the second page of the first
/// and `full` on the first page of the second.
fn store_one_member_in_each_ring(
	chain: &MembersChain,
	open: RingVrfPublicKey,
	full: RingVrfPublicKey,
) {
	let open_position = RingPosition { ring_index: RING_INDEX, page: 1, position: 2 };
	let full_position = RingPosition { ring_index: FULL_RING_INDEX, page: 0, position: 9 };
	let mut entries = ring_header(RING_INDEX, 300, 290);
	entries.extend([
		full_ring_without_root(FULL_RING_INDEX, 767, FULL_RING_SINCE),
		member_at_position(COLLECTION, open, open_position),
		member_at_position(COLLECTION, full, full_position),
	]);
	chain.store(BEST_BLOCK, entries);
}

/// An entry is judged by where its key stands, so each key must come back with
/// its own page and position and with the counts of its own ring.
#[test]
fn each_key_reads_as_its_own_position_in_the_order_asked() {
	let chain = MembersChain::empty();
	let [open, full, onboarding, suspended, absent] = distinct_keys(5).try_into().unwrap();
	store_one_member_in_each_ring(&chain, open, full);
	chain.store(BEST_BLOCK, vec![onboarding_member(onboarding), suspended_member(suspended)]);
	let keys = [full, absent, open, suspended, onboarding]
		.map(|key| CollectionMember { collection: COLLECTION, key });
	let at = chain.block_hash(BEST_BLOCK);

	let storage = chain.storage();
	let inclusions = block_on(storage.member_inclusions(GENESIS, at, &keys)).unwrap();

	let expected = vec![
		Some(MemberInclusion::Included { page: 0, position: 9, ring: FULL_RING }),
		None,
		Some(MemberInclusion::Included { page: 1, position: 2, ring: OPEN_RING }),
		Some(MemberInclusion::Suspended),
		Some(MemberInclusion::Onboarding),
	];
	assert_eq!(inclusions, expected);
}

/// Every collection counts its rings from zero. A reader that knows a ring only by its
/// index would give an entry the state of another denomination's ring.
#[test]
fn keys_of_two_collections_get_the_state_of_their_own_ring() {
	let chain = MembersChain::empty();
	let other_collection = RingCollectionId([0xc1; 32]);
	let key = distinct_keys(1)[0];
	let place = RingPosition { ring_index: RING_INDEX, page: 0, position: 0 };
	for (collection, included) in [(COLLECTION, 1), (other_collection, 0)] {
		chain.store(BEST_BLOCK, ring_in_collection(collection, RING_INDEX, &[key], included));
		chain.store(BEST_BLOCK, vec![member_at_position(collection, key, place)]);
	}
	let members =
		[COLLECTION, other_collection].map(|collection| CollectionMember { collection, key });
	let at = chain.block_hash(BEST_BLOCK);

	let inclusions = block_on(chain.storage().member_inclusions(GENESIS, at, &members)).unwrap();

	let ring = |included| RingState {
		ring_index: RING_INDEX,
		revision: RING_REVISION,
		members: 1,
		included,
		immutable_since: None,
	};
	let included_in = |ring| Some(MemberInclusion::Included { page: 0, position: 0, ring });
	assert_eq!(inclusions, vec![included_in(ring(1)), included_in(ring(0))]);
	assert_eq!(chain.request_count("state_queryStorageAt"), 3, "positions, counts and roots");
}

/// A wallet can hold more keys than one request may name. The answers have to come back
/// in the order of the keys, whatever request each was in.
#[test]
fn many_keys_are_read_in_several_requests_and_keep_their_order() {
	let chain = MembersChain::empty();
	let keys = distinct_keys(1_100);
	let position_of = |index: usize| u32::try_from(index).unwrap();
	let entries = keys.iter().enumerate().map(|(index, key)| {
		let position = position_of(index);
		member_at_position(COLLECTION, *key, RingPosition { ring_index: 0, page: 0, position })
	});
	chain.store(BEST_BLOCK, entries.collect());
	let members: Vec<CollectionMember> = keys
		.iter()
		.map(|key| CollectionMember { collection: COLLECTION, key: *key })
		.collect();
	let at = chain.block_hash(BEST_BLOCK);

	let inclusions = block_on(chain.storage().member_inclusions(GENESIS, at, &members)).unwrap();

	let positions: Vec<u32> = inclusions
		.into_iter()
		.map(|inclusion| match inclusion {
			Some(MemberInclusion::Included { position, .. }) => position,
			other => panic!("every key is in the ring: {other:?}"),
		})
		.collect();
	assert_eq!(positions, (0..1_100).collect::<Vec<u32>>());
	assert_eq!(chain.request_count("state_queryStorageAt"), 5, "three for the keys");
}

/// A product names the members pallet by its index, which comes from the
/// chain's runtime.
#[test]
fn reads_the_members_pallet_index_from_the_runtime() {
	let chain = MembersChain::empty();

	let index = block_on(chain.storage().members_pallet_index(GENESIS)).unwrap();

	assert_eq!(index, 67);
}

/// A chain that runs no members pallet has no rings to prove in.
#[test]
fn a_runtime_without_the_members_pallet_has_no_index() {
	let (_node, _provider, chain) = serve(Node::new(3, BEST_BLOCK));
	let storage = MembersStorage::new(std::sync::Arc::new(chain));

	let error = block_on(storage.members_pallet_index(GENESIS)).unwrap_err();

	let MembersReadError::PalletMissing { chain } = error else {
		panic!("expected a missing pallet, got {error}");
	};
	assert_eq!(chain, GENESIS);
}

/// The identifiers must address real collections on the live chain: a wrong
/// identifier or padding finds no ring, and every person would read as a
/// non-member.
#[tokio::test]
#[ignore = "needs network access to the live People chain"]
async fn both_personhood_collections_have_a_ring_on_the_live_chain() {
	use crate::{
		chain::{ChainHeads, bundled_paseo_next_v2, live_chains},
		runtime::personhood::PersonhoodCollection,
	};

	let stack = bundled_paseo_next_v2();
	let people = stack.chain("People").expect("the stack has a People chain");
	let chain = live_chains([people]);
	let genesis = H256(people.genesis());
	let at = chain.heads(genesis).await.expect("the People heads").best.hash;
	let storage = MembersStorage::new(Arc::new(chain));

	for collection in PersonhoodCollection::ALL {
		let ring = storage.read_ring_snapshot(genesis, at, collection.ring_collection(), 0).await;
		let ring = ring.unwrap_or_else(|error| panic!("{collection} has no ring 0: {error}"));
		println!("live {collection}: ring 0 {:?} with {} keys", ring.exponent, ring.members.len());
	}
}
