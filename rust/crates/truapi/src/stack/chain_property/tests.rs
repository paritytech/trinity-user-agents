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

/// `Height` in another shape, kept under the same name.
#[derive(Encode, Decode, PartialEq)]
struct WideHeight(u64);

impl ChainProperty for WideHeight {
	const NAME: &'static str = "height";
}

/// A property's type can change shape between builds, and the bytes kept for
/// it then no longer decode. The core can ask the chain again, so such a
/// value counts as none: reading leaves out only that chain, and the next
/// store replaces the value. An error would leave everything the core read
/// from the chains out of the chain config, and the bad value would never be
/// replaced.
#[test]
fn a_value_that_no_longer_decodes_counts_as_none() {
	let db = open_memory_core_db();
	let asset_hub = fixtures::chain("AssetHub", "release-ah", [0x68; 32], "first");
	let relay = fixtures::chain("Relay", "release-relay", [0x91; 32], "first");
	let chains = [asset_hub.clone(), relay.clone()];
	let store = |chain: &HostChain, height: Option<Height>| {
		block_on(Height::store(&db, chain, height)).expect("the value is kept")
	};
	let stored = || block_on(Height::stored(&db, &chains)).expect("the heights read");
	block_on(WideHeight::store(&db, &asset_hub, Some(WideHeight(7)))).expect("the value is kept");
	store(&relay, Some(Height(1)));

	let unreadable = stored();
	let changed = store(&asset_hub, Some(Height(7)));

	assert_eq!(
		(unreadable, changed, stored()),
		(
			BTreeMap::from([("release-relay".to_owned(), Height(1))]),
			true,
			BTreeMap::from([
				("release-ah".to_owned(), Height(7)),
				("release-relay".to_owned(), Height(1)),
			]),
		)
	);
}

/// A chain restarted from genesis, a new generation of its stack, or a fork
/// that shares its genesis hash may answer differently, and the stack RFC
/// has a host start its chain caches fresh for each, so what was read before
/// is not taken for them. Storing answers whether the host's chain config
/// changes, since taking it again costs the host a chain sync. The same
/// value stored under a new cache key is a change, because until then the
/// config held no value read from the chain.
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
		store(&next_generation, Some(Height(8))),
	];
	let read = [stored(&first), stored(&next_generation), stored(&restarted)];
	let dropped = store(&next_generation, None);
	let kept = || BTreeMap::from([("release-ah".to_owned(), Height(8))]);

	assert_eq!(
		(changes, read, dropped, stored(&next_generation)),
		(
			[true, false, true, true],
			[BTreeMap::new(), kept(), BTreeMap::new()],
			true,
			BTreeMap::new()
		)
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
