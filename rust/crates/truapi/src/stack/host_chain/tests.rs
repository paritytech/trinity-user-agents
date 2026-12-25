use super::*;
use crate::{
	stack::fixtures,
	test_support::{TEST_STACK_PEOPLE, published_test_descriptor},
};

/// The test stack's descriptor in `generation`, with People on `people`.
fn descriptor(generation: &str, people: [u8; 32]) -> Descriptor {
	serde_json::from_value(published_test_descriptor(1, generation, people))
		.expect("a test descriptor parses")
}

/// A wipe keeps a chain's role but restarts the chain, so what a host cached
/// from it before is for a chain that is gone. The cache key moves when the
/// chain's genesis hash or the stack's generation does, for that chain alone
/// when only its hash moved, and stays when only an endpoint moved. A fork
/// runs its source's genesis hashes, and may share its generation, yet its
/// chains hold other state, so its cache keys differ too.
#[test]
fn the_cache_key_moves_with_the_chain_and_the_stack_not_with_its_endpoints() {
	let cache_keys = |stack_id: &str, descriptor: &Descriptor| -> Vec<String> {
		let chains = HostChain::of_stack(stack_id, descriptor);
		chains.into_iter().map(|chain| chain.cache_key).collect()
	};
	let stack_id = "0xabcd";
	let first = descriptor("first", TEST_STACK_PEOPLE);
	let mut moved_endpoint = first.clone();
	moved_endpoint.chains[2].rpc = vec!["wss://moved.test.invalid".to_owned()];
	let people_wiped = descriptor("first", [0xa9; 32]);
	let next_generation = descriptor("second", TEST_STACK_PEOPLE);

	let before = cache_keys(stack_id, &first);
	let changed = |after: Vec<String>| -> Vec<bool> {
		before.iter().zip(&after).map(|(before, after)| before != after).collect()
	};
	assert_eq!(
		[
			changed(cache_keys(stack_id, &moved_endpoint)),
			changed(cache_keys(stack_id, &people_wiped)),
			changed(cache_keys(stack_id, &next_generation)),
			changed(cache_keys("0xf04c", &first)),
		],
		[
			vec![false, false, false, false],
			vec![false, false, true, false],
			vec![true, true, true, true],
			vec![true, true, true, true],
		]
	);
}

/// A host drops what it cached from a chain whose cache key moved, and from a
/// chain it has no key for, since the role may have named another chain before.
/// A record it cannot read and a sync without chains leave it no keys, so
/// every chain after counts as moved. It stores a new record only when the
/// keys changed, so a sync that moves nothing writes nothing.
#[test]
fn a_host_drops_the_caches_of_chains_whose_key_moved_or_is_unknown() {
	let chain = |role, cache_key| fixtures::chain(role, TEST_STACK_PEOPLE, cache_key);
	let first = stale_chain_caches(vec![chain("People", "a"), chain("AssetHub", "b")], None);
	let unchanged = stale_chain_caches(
		vec![chain("People", "a"), chain("AssetHub", "b")],
		first.record.clone(),
	);
	let moved = stale_chain_caches(
		vec![chain("People", "a2"), chain("AssetHub", "b"), chain("Bulletin", "c")],
		first.record.clone(),
	);
	let unreadable = stale_chain_caches(vec![chain("People", "a")], Some("[]".to_owned()));
	let forgotten = stale_chain_caches(Vec::new(), first.record.clone());
	let after_forgetting = stale_chain_caches(vec![chain("People", "a")], forgotten.record.clone());
	let outcome = |stale: StaleChainCaches| (stale.roles, stale.record.is_some());
	let roles =
		|roles: &[&str]| -> Vec<String> { roles.iter().map(|role| (*role).to_owned()).collect() };

	assert_eq!(
		[first, unchanged, moved, unreadable, forgotten, after_forgetting].map(outcome),
		[
			(roles(&["AssetHub", "People"]), true),
			(roles(&[]), false),
			(roles(&["Bulletin", "People"]), true),
			(roles(&["People"]), true),
			(roles(&[]), true),
			(roles(&["People"]), true),
		]
	);
}
