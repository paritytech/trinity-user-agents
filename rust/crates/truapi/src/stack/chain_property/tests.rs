use futures::executor::block_on;

use super::*;
use crate::store::open_memory_core_db;

/// A property only these tests read.
#[derive(Encode, Decode, PartialEq, Debug)]
struct Height(u32);

impl ChainProperty for Height {
	const NAME: &'static str = "height";
}

/// A second property, which a chain keeps beside its `Height`.
#[derive(Encode, Decode, PartialEq, Debug)]
struct Label(String);

impl ChainProperty for Label {
	const NAME: &'static str = "label";
}

fn chain(chain_id: &str, genesis: u8, cache_key: &str) -> HostChain {
	HostChain {
		role: "AssetHub".to_owned(),
		chain_id: chain_id.to_owned(),
		genesis_hash: [genesis; 32],
		rpc: Vec::new(),
		cache_key: cache_key.to_owned(),
	}
}

/// A chain restarted from genesis may answer differently, so what was read
/// before is not taken for it. A new stack generation over the same chain
/// keeps the value, so the config does not fall back to the app's own until
/// the next read. Storing answers whether the host's chain config changes,
/// since taking it again costs the host a chain sync.
#[test]
fn a_value_is_kept_for_the_chain_it_was_read_from() {
	let db = open_memory_core_db();
	let first = chain("release-ah", 0x68, "first");
	let next_generation = chain("release-ah", 0x68, "second");
	let restarted = chain("release-ah", 0x69, "third");
	let stored = |chain: &HostChain| {
		block_on(stored::<Height>(&db, std::slice::from_ref(chain))).expect("the values read")
	};
	let store = |chain: &HostChain, height: Option<Height>| {
		block_on(store(&db, chain, height)).expect("the value is kept")
	};

	let changes = [
		store(&first, Some(Height(7))),
		store(&first, Some(Height(7))),
		store(&first, Some(Height(8))),
	];
	let read = [stored(&first), stored(&next_generation), stored(&restarted)];
	let dropped = store(&first, None);
	let kept = || BTreeMap::from([("release-ah".to_owned(), Height(8))]);

	assert_eq!(
		(changes, read, dropped, stored(&first)),
		([true, false, true], [kept(), kept(), BTreeMap::new()], true, BTreeMap::new())
	);
}

/// Each chain keeps each property apart, so keeping or dropping one leaves
/// the chain's other properties and other chains' values as they were.
#[test]
fn each_chain_keeps_its_properties_apart() {
	let db = open_memory_core_db();
	let relay = chain("release-relay", 0x91, "first");
	let bulletin = chain("release-bulletin", 0x27, "first");
	let chains = [relay.clone(), bulletin.clone()];

	let changes = [
		block_on(store(&db, &relay, Some(Height(1)))),
		block_on(store(&db, &relay, Some(Label("relay".to_owned())))),
		block_on(store(&db, &bulletin, Some(Height(2)))),
		block_on(store(&db, &relay, None::<Height>)),
	]
	.map(|changed| changed.expect("the value is kept"));
	let heights = block_on(stored::<Height>(&db, &chains)).expect("the heights read");
	let labels = block_on(stored::<Label>(&db, &chains)).expect("the labels read");

	assert_eq!(
		(changes, heights, labels),
		(
			[true; 4],
			BTreeMap::from([("release-bulletin".to_owned(), Height(2))]),
			BTreeMap::from([("release-relay".to_owned(), Label("relay".to_owned()))]),
		)
	);
}
