use futures::executor::block_on;

use super::*;
use crate::{stack::fixtures, store::open_memory_core_db};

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

/// A chain restarted from genesis may answer differently, so what was read
/// before is not taken for it. A new stack generation over the same chain
/// keeps the value, so the config does not fall back to the app's own until
/// the next read. Storing answers whether the host's chain config changes,
/// since taking it again costs the host a chain sync.
#[test]
fn a_value_is_kept_for_the_chain_it_was_read_from() {
	let db = open_memory_core_db();
	let first = fixtures::chain("AssetHub", "release-ah", [0x68; 32], "first");
	let next_generation = fixtures::chain("AssetHub", "release-ah", [0x68; 32], "second");
	let restarted = fixtures::chain("AssetHub", "release-ah", [0x69; 32], "third");
	let stored = |chain: &HostChain| {
		block_on(Height::stored(&db, std::slice::from_ref(chain))).expect("the values read")
	};
	let store = |chain: &HostChain, height: Option<Height>| {
		block_on(Height::store(&db, chain, height)).expect("the value is kept")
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
	let relay = fixtures::chain("Relay", "release-relay", [0x91; 32], "first");
	let bulletin = fixtures::chain("Bulletin", "release-bulletin", [0x27; 32], "first");
	let chains = [relay.clone(), bulletin.clone()];

	let changes = [
		block_on(Height::store(&db, &relay, Some(Height(1)))),
		block_on(Label::store(&db, &relay, Some(Label("relay".to_owned())))),
		block_on(Height::store(&db, &bulletin, Some(Height(2)))),
		block_on(Height::store(&db, &relay, None)),
	]
	.map(|changed| changed.expect("the value is kept"));
	let heights = block_on(Height::stored(&db, &chains)).expect("the heights read");
	let labels = block_on(Label::stored(&db, &chains)).expect("the labels read");

	assert_eq!(
		(changes, heights, labels),
		(
			[true; 4],
			BTreeMap::from([("release-bulletin".to_owned(), Height(2))]),
			BTreeMap::from([("release-relay".to_owned(), Label("relay".to_owned()))]),
		)
	);
}
