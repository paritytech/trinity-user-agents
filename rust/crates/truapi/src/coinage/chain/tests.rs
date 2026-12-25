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

/// An entry is spendable only when the position read for its key is its position in
/// the ring a proof is built over. The two reads must agree on a real ring.
#[tokio::test]
#[ignore = "needs network access to the live People chain"]
async fn a_live_recycler_ring_lists_each_member_at_the_position_read_for_it() {
	let stack = bundled_paseo_next_v2();
	let people = stack.chain("People").expect("the stack has a People chain");
	let coinage = live_coinage(live_chains([people]), H256(people.genesis()));
	let at = coinage.heads().await.expect("the People heads").best.hash;
	let (exponent, ring) = first_ring_with_members(&coinage, at).await;
	let last_index = ring.members.len() - 1;
	let keys = [ring.members[0].0, ring.members[last_index].0];

	let inclusions = coinage.member_inclusions_at(at, exponent, &keys).await;

	let inclusions = inclusions.expect("the members' positions");
	let [Some(first), Some(last)] = inclusions[..] else {
		panic!("both keys are members: {inclusions:?}")
	};
	let (first_ring, index_of_first) = ring_and_index(first);
	let (last_ring, index_of_last) = ring_and_index(last);
	assert_eq!(first_ring.ring_index, 0);
	assert_eq!(first_ring.revision, ring.revision);
	assert_eq!(last_ring, first_ring);
	assert_eq!(index_of_first, 0);
	assert_eq!(index_of_last, last_index);
}

/// The ring of an included key, and the key's index from the start of that ring,
/// which lists 255 keys on each page.
fn ring_and_index(inclusion: MemberInclusion) -> (RingState, usize) {
	let MemberInclusion::Included { page, position, ring } = inclusion else {
		panic!("the key is in a ring: {inclusion:?}")
	};
	let index = usize::try_from(page * 255 + position).expect("an index fits in usize");
	(ring, index)
}
