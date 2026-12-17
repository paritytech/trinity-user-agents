use super::*;
use crate::test_support::{TEST_STACK_PEOPLE, published_test_descriptor};

/// The test stack's descriptor in `generation`, with People on `people`.
fn descriptor(generation: &str, people: [u8; 32]) -> Descriptor {
	serde_json::from_value(published_test_descriptor(1, generation, people))
		.expect("a test descriptor parses")
}

fn ids(chains: Vec<HostChain>) -> Vec<(String, String)> {
	chains.into_iter().map(|chain| (chain.role, chain.chain_id)).collect()
}

/// Each role with the id its chain keeps.
fn pairs(ids: [(&str, &str); 5]) -> Vec<(String, String)> {
	ids.into_iter().map(|(role, id)| (role.to_owned(), id.to_owned())).collect()
}

/// The apps keep payment records and other data under the ids their chain
/// config gives each chain, so a chain whose role the build config lists
/// keeps the id given there. Any other chain, such as Web3Storage here, gets
/// an id of its own with its stack's id in it, so two stacks never share one
/// and a stack's data never shows up as another's.
#[test]
fn a_chain_keeps_the_id_its_build_config_gives_and_any_other_gets_its_own() {
	let mut descriptor = descriptor("first", TEST_STACK_PEOPLE);
	let mut web3_storage = descriptor.chains[2].clone();
	web3_storage.role = "Web3Storage".to_owned();
	descriptor.chains.push(web3_storage);
	let release_ids = BTreeMap::from([
		("Relay".to_owned(), "release-relay".to_owned()),
		("People".to_owned(), "release-people".to_owned()),
	]);
	let ids_on = |stack_id: &str, chain_ids: &BTreeMap<String, String>| {
		ids(HostChain::of_stack(stack_id, &descriptor, chain_ids))
	};

	assert_eq!(
		[ids_on("0xabcd", &release_ids), ids_on("0xf04c", &BTreeMap::new())],
		[
			pairs([
				("Relay", "release-relay"),
				("AssetHub", "0xabcd/AssetHub"),
				("People", "release-people"),
				("Bulletin", "0xabcd/Bulletin"),
				("Web3Storage", "0xabcd/Web3Storage"),
			]),
			pairs([
				("Relay", "0xf04c/Relay"),
				("AssetHub", "0xf04c/AssetHub"),
				("People", "0xf04c/People"),
				("Bulletin", "0xf04c/Bulletin"),
				("Web3Storage", "0xf04c/Web3Storage"),
			]),
		]
	);
}

/// A wipe keeps a chain's id but restarts the chain, so what a host cached
/// from it before is for a chain that is gone. The cache key moves when the
/// chain's genesis hash or the stack's generation does, for that chain alone
/// when only its hash moved, and stays when only an endpoint moved. A fork
/// runs its source's genesis hashes, and may share its generation, yet its
/// chains hold other state, so its cache keys differ too.
#[test]
fn the_cache_key_moves_with_the_chain_and_the_stack_not_with_its_endpoints() {
	let cache_keys = |stack_id: &str, descriptor: &Descriptor| -> Vec<String> {
		let chains = HostChain::of_stack(stack_id, descriptor, &BTreeMap::new());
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

fn chain(chain_id: &str, cache_key: &str) -> HostChain {
	HostChain {
		role: "People".to_owned(),
		chain_id: chain_id.to_owned(),
		genesis_hash: TEST_STACK_PEOPLE,
		rpc: Vec::new(),
		cache_key: cache_key.to_owned(),
	}
}

/// A host drops what it cached from a chain whose cache key moved, and from a
/// chain it has no key for, since the id may have named another chain before.
/// A record it cannot read and a sync without chains leave it no keys, so
/// every chain after counts as moved. It stores a new record only when the
/// keys changed, so a sync that moves nothing writes nothing.
#[test]
fn a_host_drops_the_caches_of_chains_whose_key_moved_or_is_unknown() {
	let first = stale_chain_caches(vec![chain("people", "a"), chain("ah", "b")], None);
	let unchanged =
		stale_chain_caches(vec![chain("people", "a"), chain("ah", "b")], first.record.clone());
	let moved = stale_chain_caches(
		vec![chain("people", "a2"), chain("ah", "b"), chain("bulletin", "c")],
		first.record.clone(),
	);
	let unreadable = stale_chain_caches(vec![chain("people", "a")], Some("[]".to_owned()));
	let forgotten = stale_chain_caches(Vec::new(), first.record.clone());
	let after_forgetting = stale_chain_caches(vec![chain("people", "a")], forgotten.record.clone());
	let outcome = |stale: StaleChainCaches| (stale.chain_ids, stale.record.is_some());
	let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(|id| (*id).to_owned()).collect() };

	assert_eq!(
		[first, unchanged, moved, unreadable, forgotten, after_forgetting].map(outcome),
		[
			(ids(&["ah", "people"]), true),
			(ids(&[]), false),
			(ids(&["bulletin", "people"]), true),
			(ids(&["people"]), true),
			(ids(&[]), true),
			(ids(&["people"]), true),
		]
	);
}
