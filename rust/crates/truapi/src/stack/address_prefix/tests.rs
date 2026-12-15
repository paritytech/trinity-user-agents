use super::*;
use crate::store::open_memory_core_db;

fn chain(genesis: u8, cache_key: &str) -> HostChain {
	HostChain {
		role: "Bulletin".to_owned(),
		chain_id: "release-bulletin".to_owned(),
		genesis_hash: [genesis; 32],
		rpc: Vec::new(),
		cache_key: cache_key.to_owned(),
	}
}

/// A chain restarted from genesis may declare another prefix, so a prefix
/// read before the restart is not used for it. A new stack generation over
/// the same chain keeps the prefix, since the core does not read it again for
/// the same genesis hash. Storing answers whether the host's chain config changes,
/// because taking it again costs the host a chain sync.
#[test]
fn a_prefix_is_kept_for_the_chain_it_was_read_from() {
	let db = open_memory_core_db();
	let first = chain(0x8c, "first");
	let next_generation = chain(0x8c, "second");
	let restarted = chain(0x8d, "third");
	let stored = |chain: &HostChain| {
		futures::executor::block_on(stored(&db, std::slice::from_ref(chain)))
			.expect("the prefixes read")
	};
	let store = |chain: &HostChain, prefix: Option<u16>| {
		futures::executor::block_on(store(&db, chain, prefix)).expect("the prefix is kept")
	};

	let changes = [store(&first, Some(42)), store(&first, Some(42)), store(&first, Some(0))];
	let read = [stored(&first), stored(&next_generation), stored(&restarted)];
	let dropped = store(&first, None);
	let kept = || BTreeMap::from([("release-bulletin".to_owned(), 0)]);

	assert_eq!(
		(changes, read, dropped, stored(&first)),
		([true, false, true], [kept(), kept(), BTreeMap::new()], true, BTreeMap::new())
	);
}
