use super::*;
use crate::test_support::{TEST_STACK_PEOPLE, published_test_descriptor};

/// The id of the known stack `name`.
fn known_stack_id(name: &str) -> String {
	known_stack(name).expect("a known stack").stack_id()
}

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
/// config gives each chain, so a relay, Asset Hub, People or Bulletin chain of
/// a stack they ship with keeps that id. Any other role, such as previewnet's
/// Web3Storage, and every chain of another stack get an id of their own, so
/// two stacks never share one and a stack's data never shows up as another's.
#[test]
fn a_chain_keeps_the_id_the_apps_stored_it_under_and_any_other_gets_its_own() {
	let mut descriptor = descriptor("first", TEST_STACK_PEOPLE);
	let mut web3_storage = descriptor.chains[2].clone();
	web3_storage.role = "Web3Storage".to_owned();
	descriptor.chains.push(web3_storage);
	let ids_on = |stack_id: &str| ids(HostChain::of_stack(stack_id, &descriptor));
	let polkadot = known_stack_id("polkadot");
	let paseo_next = known_stack_id("paseo-next-v2");

	assert_eq!(
		[
			ids_on(&polkadot),
			ids_on(&paseo_next),
			ids_on(&known_stack_id("previewnet")),
			ids_on("0xabcd"),
		],
		[
			pairs([
				("Relay", "release-relay"),
				("AssetHub", "release-ah"),
				("People", "release-people"),
				("Bulletin", "release-bulletin"),
				("Web3Storage", &format!("{polkadot}/Web3Storage")),
			]),
			pairs([
				("Relay", "nightly-relay"),
				("AssetHub", "nightly-ah"),
				("People", "nightly-people"),
				("Bulletin", "nightly-bulletin"),
				("Web3Storage", &format!("{paseo_next}/Web3Storage")),
			]),
			pairs([
				("Relay", "preview-relay"),
				("AssetHub", "preview-ah"),
				("People", "preview-people"),
				("Bulletin", "preview-bulletin"),
				(
					"Web3Storage",
					"0x4d43362f03d5511632a210632d1fb7760b5a663580f12ffca34619f79357e239/Web3Storage",
				),
			]),
			pairs([
				("Relay", "0xabcd/Relay"),
				("AssetHub", "0xabcd/AssetHub"),
				("People", "0xabcd/People"),
				("Bulletin", "0xabcd/Bulletin"),
				("Web3Storage", "0xabcd/Web3Storage"),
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
		let chains = HostChain::of_stack(stack_id, descriptor);
		chains.into_iter().map(|chain| chain.cache_key).collect()
	};
	let stack_id = known_stack_id("paseo-next-v2");
	let first = descriptor("first", TEST_STACK_PEOPLE);
	let mut moved_endpoint = first.clone();
	moved_endpoint.chains[2].rpc = vec!["wss://moved.test.invalid".to_owned()];
	let people_wiped = descriptor("first", [0xa9; 32]);
	let next_generation = descriptor("second", TEST_STACK_PEOPLE);

	let before = cache_keys(&stack_id, &first);
	let changed = |after: Vec<String>| -> Vec<bool> {
		before.iter().zip(&after).map(|(before, after)| before != after).collect()
	};
	assert_eq!(
		[
			changed(cache_keys(&stack_id, &moved_endpoint)),
			changed(cache_keys(&stack_id, &people_wiped)),
			changed(cache_keys(&stack_id, &next_generation)),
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
