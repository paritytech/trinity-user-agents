use std::sync::Arc;

use subxt::utils::H256;

use super::*;
use crate::{
	chain::{bundled_paseo_next_v2, live_chains},
	chain_runtime::ChainRuntime,
	runtime::membership::RingState,
};

/// The coinage pallet of the live Paseo Next People chain.
fn live_coinage(chain: ChainRuntime, genesis: H256) -> CoinageStorage {
	let chain = Arc::new(chain);
	CoinageStorage::new(chain.clone(), chain.clone(), chain, genesis, 0)
}

/// The first recycler ring at `at` whose root commits to a key, with the
/// exponent of its collection.
async fn first_ring_with_members(coinage: &CoinageStorage, at: H256) -> (i8, RingSnapshot) {
	for exponent in 0..=14 {
		match coinage.ring_at(at, exponent, 0).await {
			Ok(ring) if !ring.members.is_empty() => return (exponent, ring),
			Ok(_) | Err(MembersReadError::RingNotFound { .. }) => {},
			Err(error) => panic!("recycler ring 0 of exponent {exponent}: {error}"),
		}
	}
	panic!("no recycler ring of the live chain has a member")
}

/// An entry is spendable only when the place read for its key is its place in
/// the ring a proof is built over. The two reads must agree on a real ring.
#[tokio::test]
#[ignore = "needs network access to the live People chain"]
async fn a_live_recycler_ring_lists_each_member_at_the_place_read_for_it() {
	let stack = bundled_paseo_next_v2();
	let people = stack.chain("People").expect("the stack has a People chain");
	let coinage = live_coinage(live_chains([people]), H256(people.genesis()));
	let at = coinage.heads().await.expect("the People heads").best.hash;
	let (exponent, ring) = first_ring_with_members(&coinage, at).await;
	let last_place = ring.members.len() - 1;
	let keys = [ring.members[0].0, ring.members[last_place].0];

	let places = coinage.places_at(at, exponent, &keys).await.expect("the members' places");

	let [Some(first), Some(last)] = places[..] else { panic!("both keys are members: {places:?}") };
	let (first_ring, first_place) = included_place(first);
	let (last_ring, place_of_last) = included_place(last);
	assert_eq!(first_ring.ring_index, 0);
	assert_eq!(first_ring.revision, ring.revision);
	assert_eq!(last_ring, first_ring);
	assert_eq!(first_place, 0);
	assert_eq!(place_of_last, last_place);
}

/// The ring of an included key, and the key's place counted from the start of
/// that ring, which lists 255 keys on each page.
fn included_place(inclusion: MemberInclusion) -> (RingState, usize) {
	let MemberInclusion::Included { page, position, ring } = inclusion else {
		panic!("the key is in a ring: {inclusion:?}")
	};
	let place = usize::try_from(page * 255 + position).expect("a place fits in usize");
	(ring, place)
}
