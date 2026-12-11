use subxt_rpcs::RpcClient as HostRpcClient;

use super::*;
use crate::runtime::statement_allowance::rpc::testing::ScriptedRpc;

const HEAD: &str = r#""0xbe57""#;
const ABSENT: &str = "null";

fn storage(value: impl Encode) -> String {
	format!(r#""0x{}""#, hex::encode(value.encode()))
}

fn transaction(size: u32) -> TransactionInfo {
	TransactionInfo {
		_chunk_root: [1; 32],
		_content_hash: [2; 32],
		_hashing: 0,
		_cid_codec: 0x55,
		size,
		_extrinsic_index: 3,
		_block_chunks: 1,
		_meta: 0,
	}
}

fn renewal(paid: bool) -> String {
	storage(Renewal { _account: [7; 32], _recurring: false, paid })
}

/// What `fetch` reads from a chain that answers with `responses`, in order,
/// and how many requests it made.
fn fetch(responses: &[&str]) -> (Result<Option<StoredData>, StatementAllowanceError>, usize) {
	let scripted = ScriptedRpc::new(responses.iter().copied());
	let rpc = RpcClient::new(HostRpcClient::new(scripted.clone()));
	let found = futures::executor::block_on(StoredData::fetch(&rpc, &[0x22; 32]));
	(found, scripted.calls().len())
}

#[test]
fn stored_data_expires_one_retention_period_after_the_block_that_stores_it() {
	// The location names the second transaction of block 1000, so the size
	// has to come from that entry and not from the first one.
	let location = storage((1_000u32, 1u32));
	let transactions = storage(vec![transaction(7), transaction(4096)]);
	let retention = storage(201_600u32);

	let (found, _) = fetch(&[HEAD, &location, &transactions, &retention, ABSENT]);

	assert_eq!(
		found.expect("the chain answered every read"),
		Some(StoredData { size: 4096, stored_until: 202_600, prepaid_renewal: false })
	);
}

#[test]
fn only_a_paid_renewal_extends_the_data() {
	let location = storage((1_000u32, 0u32));
	let transactions = storage(vec![transaction(64)]);
	let retention = storage(100u32);

	let prepaid = [true, false].map(|paid| {
		let (found, _) = fetch(&[HEAD, &location, &transactions, &retention, &renewal(paid)]);
		found
			.expect("the chain answered every read")
			.expect("the data is stored")
			.prepaid_renewal
	});

	assert_eq!(prepaid, [true, false]);
}

#[test]
fn data_bulletin_does_not_store_is_reported_after_one_storage_read() {
	// Without a location there is nothing else to read: the block list, the
	// retention period and the renewal are not requested.
	let (found, requests) = fetch(&[HEAD, ABSENT]);

	assert_eq!((found.expect("the chain answered"), requests), (None, 2));
}

#[test]
fn a_location_its_block_does_not_list_is_an_error() {
	// Reporting such data as absent would let a caller store it again while
	// Bulletin still has it.
	let location = storage((1_000u32, 2u32));
	let transactions = storage(vec![transaction(7), transaction(4096)]);

	let (found, _) = fetch(&[HEAD, &location, &transactions]);

	assert!(
		matches!(
			found,
			Err(StatementAllowanceError::ChainState(ChainStateError::StoredTransactionMissing {
				block: 1_000,
				index: 2,
			}))
		),
		"a location outside the block's list must not read as stored or as absent"
	);
}

/// What `fetch_sizes` reads for `count` content hashes from a chain that
/// answers with `responses`, in order, and how many requests it made.
fn fetch_sizes(
	count: u8,
	responses: &[&str],
) -> (Result<Vec<Option<u64>>, StatementAllowanceError>, usize) {
	let scripted = ScriptedRpc::new(responses.iter().copied());
	let rpc = RpcClient::new(HostRpcClient::new(scripted.clone()));
	let hashes: Vec<[u8; 32]> = (0..count).map(|index| [index; 32]).collect();
	let found = futures::executor::block_on(StoredData::fetch_sizes(&rpc, &hashes));
	(found, scripted.calls().len())
}

#[test]
fn the_sizes_of_many_items_take_two_storage_reads() {
	// One request can name 256 items, and a round trip per item would take
	// longer than the call may. The first and third item are in block 1000,
	// the second is not stored, and the fourth is in block 900. The blocks
	// are read in ascending order.
	let in_block_1000 = [storage((1_000u32, 1u32)), storage((1_000u32, 0u32))];
	let in_block_900 = storage((900u32, 0u32));
	let block_900 = storage(vec![transaction(5)]);
	let block_1000 = storage(vec![transaction(7), transaction(4096)]);

	let (found, requests) = fetch_sizes(
		4,
		&[
			HEAD,
			&in_block_1000[0],
			ABSENT,
			&in_block_1000[1],
			&in_block_900,
			&block_900,
			&block_1000,
		],
	);

	assert_eq!(
		(found.expect("the chain answered every read"), requests),
		(vec![Some(4096), None, Some(7), Some(5)], 3)
	);
}

#[test]
fn one_location_its_block_does_not_list_fails_the_read_of_all_sizes() {
	// As for one item, such data must not read as absent: the caller would
	// report stored data as not found.
	let location = storage((1_000u32, 2u32));
	let block = storage(vec![transaction(7)]);

	let (found, _) = fetch_sizes(1, &[HEAD, &location, &block]);

	assert!(
		matches!(
			found,
			Err(StatementAllowanceError::ChainState(ChainStateError::StoredTransactionMissing {
				block: 1_000,
				index: 2,
			}))
		),
		"a location outside the block's list must not read as stored or as absent"
	);
}
