use futures::executor::block_on;
use parity_scale_codec::Encode;
use sp_crypto_hashing::twox_128;

use super::*;
use crate::{
	chain::{Node, serve},
	chain_runtime::ChainRuntime,
	runtime::membership::{BEST_BLOCK, GENESIS, MembersChain},
};

/// How many aliases `chain` counts as unloaded in ring 3 of exponent 2, at the
/// block `at`.
fn count_unloaded(chain: ChainRuntime, at: H256) -> Result<Option<u32>, StorageWatchError> {
	let chain = Arc::new(chain);
	let coinage = CoinageStorage::new(chain.clone(), chain, GENESIS, 0);
	block_on(coinage.unloaded_at(at, 2, 3))
}

/// The chain counts milliseconds, and the deadlines of the layer are in seconds. Read
/// as seconds, every block would be from after each deadline.
#[test]
fn the_time_of_a_block_is_read_in_seconds() {
	let people = MembersChain::empty();
	let key = [twox_128(b"Timestamp"), twox_128(b"Now")].concat();
	people.store(BEST_BLOCK, vec![(key, 1_700_000_000_999_u64.encode())]);
	let (chain, at) = (Arc::new(people.runtime()), people.block_hash(BEST_BLOCK));
	let coinage = CoinageStorage::new(chain.clone(), chain, GENESIS, 0);

	let time = block_on(coinage.time_at(at));

	assert_eq!(time.expect("the block has a time"), 1_700_000_000);
}

/// The pallet writes the count with the first unload from a ring. Until then
/// every member still hides the others, so the count is zero and not unknown.
#[test]
fn a_ring_that_nothing_was_unloaded_from_counts_zero() {
	let people = MembersChain::empty();

	let unloaded = count_unloaded(people.runtime(), people.block_hash(BEST_BLOCK));

	assert_eq!(unloaded.expect("the runtime keeps the count"), Some(0));
}

/// Without the count nobody knows how many members can still hide an entry, so it
/// must not read as zero unloaded ones.
#[test]
fn a_runtime_without_the_unloaded_count_gives_none() {
	let node = Node::new(3, BEST_BLOCK);
	let at = node.block_hash(BEST_BLOCK);
	let (_node, _provider, chain) = serve(node);

	let unloaded = count_unloaded(chain, at);

	assert_eq!(unloaded.expect("a missing count is no failed read"), None);
}
