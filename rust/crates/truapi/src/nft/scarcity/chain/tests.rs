use std::{collections::HashMap, sync::Arc};

use futures::{executor::block_on, stream::BoxStream};
use parity_scale_codec::Encode;
use sp_crypto_hashing::{blake2_128, twox_64, twox_128};
use subxt::{client::OnlineClientAtBlock, config::SubstrateConfig, utils::H256};

use super::*;
use crate::{
	chain::{
		DecodableAtBlock, HashAndNumber, Node, RawStorageChanges, StorageSnapshot, WatchedHead,
		serve,
	},
	chain_runtime::{ChainRuntime, RuntimeFailure},
	test_support::{ASSET_HUB_METADATA_BYTES, asset_hub_metadata},
	time::{ManualTimer, Timer},
};

const GENESIS: H256 = H256([0xab; 32]);
const AT: H256 = H256([0x05; 32]);

/// What `HOLDER` holds on Paseo Asset Hub Next: instance 330 of item 13 in
/// collection 27.
const HOLDER_NFT: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-asset-hub-nfts-by-owner.scale");

/// Where Paseo Asset Hub Next stores instance 66853: a purse key, as the
/// pallet's `Location` encodes it.
const PURSE_INSTANCE_LOCATION: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-asset-hub-instances-66853.scale");

/// What the purse key in [`PURSE_INSTANCE_LOCATION`] holds: instance 66853 of
/// item 6 in collection 27.
const PURSE_INSTANCE_NFT: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-asset-hub-nfts-by-owner-66853.scale");

const HOLDER: ItemKey = ItemKey([0xfa; 32]);
const EMPTY: ItemKey = ItemKey([0x01; 32]);
const CONTRACT: [u8; 32] = [0xc0; 32];

fn map_key(entry: (&str, &str), hashed_key: Vec<u8>) -> Vec<u8> {
	let (pallet, name) = entry;
	[twox_128(pallet.as_bytes()).to_vec(), twox_128(name.as_bytes()).to_vec(), hashed_key].concat()
}

/// A key under `Blake2_128Concat`, as `NftsByOwner` and `Locked` hash theirs.
fn account_key(entry: (&str, &str), key: ItemKey) -> Vec<u8> {
	map_key(entry, [blake2_128(&key.0).to_vec(), key.0.to_vec()].concat())
}

/// Storage served at [`AT`] by raw key. Keys are encoded with the Asset Hub
/// runtime a scripted node serves, so a key encoded wrongly finds nothing.
struct StoredAtBlock {
	chain: ChainRuntime,
	values: HashMap<Vec<u8>, Vec<u8>>,
}

impl StoredAtBlock {
	fn new(values: Vec<(Vec<u8>, Vec<u8>)>) -> Arc<Self> {
		let mut node = Node::new(3, 5);
		node.metadata = ASSET_HUB_METADATA_BYTES;
		let (_node, _provider, chain) = serve(node);
		Arc::new(Self { chain, values: values.into_iter().collect() })
	}
}

#[async_trait::async_trait]
impl WatchedStorage for StoredAtBlock {
	async fn client_at_finalized_head(
		&self,
		genesis: H256,
	) -> Result<OnlineClientAtBlock<SubstrateConfig>, RuntimeFailure> {
		self.chain.client_at_finalized_head(genesis).await
	}

	async fn client_at(
		&self,
		genesis: H256,
		at: HashAndNumber,
	) -> Result<OnlineClientAtBlock<SubstrateConfig>, RuntimeFailure> {
		self.chain.client_at(genesis, at).await
	}

	async fn watch_raw_key_changes(
		&self,
		_genesis: H256,
		_head: WatchedHead,
		_keys: Vec<Vec<u8>>,
	) -> Result<BoxStream<'static, Result<RawStorageChanges, RuntimeFailure>>, RuntimeFailure> {
		Err(RuntimeFailure::host_failure("test", "this fake only reads at a block"))
	}

	async fn read_raw_keys_at(
		&self,
		_genesis: H256,
		at: H256,
		keys: Vec<Vec<u8>>,
	) -> Result<StorageSnapshot, RuntimeFailure> {
		assert_eq!(at, AT);
		let value = keys.iter().map(|key| self.values.get(key).cloned()).collect();
		let at = HashAndNumber { hash: at, number: 5 };
		Ok(DecodableAtBlock { at, metadata: asset_hub_metadata(), value })
	}

	fn timer(&self) -> Arc<dyn Timer> {
		Arc::new(ManualTimer::default())
	}
}

fn scarcity(values: Vec<(Vec<u8>, Vec<u8>)>) -> ScarcityStorage {
	let stored = StoredAtBlock::new(values);
	let heads = Arc::new(stored.chain.clone());
	ScarcityStorage::new(stored, heads, GENESIS)
}

#[test]
fn reads_what_each_key_holds() {
	let holding = (account_key(("Scarcity", "NftsByOwner"), HOLDER), HOLDER_NFT.to_vec());
	let reads = scarcity(vec![holding]);

	let nfts = block_on(reads.nfts_at(AT, &[HOLDER, EMPTY])).unwrap();

	let held = nfts[0].map(HeldItem::from);
	assert_eq!(held, Some(HeldItem { collection: 27, item: 13, instance: 330 }));
	assert_eq!(nfts[1], None);
}

/// A key under `Twox64Concat`, as `Instances` hashes its instance ids.
fn instance_key(instance: u64) -> Vec<u8> {
	let encoded = instance.encode();
	map_key(("Scarcity", "Instances"), [twox_64(&encoded).to_vec(), encoded].concat())
}

/// The `ContractNfts` key of `instance` of `collection` held by `contract`,
/// under the pallet's `Blake2_128Concat`, `Twox64Concat` and `Twox64Concat`.
fn contract_nft_key(contract: [u8; 32], collection: u32, instance: u64) -> Vec<u8> {
	let (collection, instance) = (collection.encode(), instance.encode());
	let hashed_key = [
		blake2_128(&contract).to_vec(),
		contract.to_vec(),
		twox_64(&collection).to_vec(),
		collection,
		twox_64(&instance).to_vec(),
		instance,
	]
	.concat();
	map_key(("Scarcity", "ContractNfts"), hashed_key)
}

/// The read finds an instance through the purse key that holds it, so the
/// caller does not need to know where the instance moved. The location is
/// the value the chain stores, so a change to its type fails this test.
#[test]
fn reads_each_instance_from_the_purse_key_that_holds_it() {
	let owner = ItemKey(PURSE_INSTANCE_LOCATION[1..].try_into().unwrap());
	let reads = scarcity(vec![
		(instance_key(66853), PURSE_INSTANCE_LOCATION.to_vec()),
		(account_key(("Scarcity", "NftsByOwner"), owner), PURSE_INSTANCE_NFT.to_vec()),
	]);

	let nfts = block_on(reads.instances_at(AT, &[331, 66853])).unwrap();

	let held: Vec<Option<HeldItem>> = nfts.into_iter().map(|nft| nft.map(HeldItem::from)).collect();
	assert_eq!(held, vec![None, Some(HeldItem { collection: 27, item: 6, instance: 66853 })]);
}

/// An instance a contract holds lives in `ContractNfts`, not in a purse, and
/// its revision there still tells a transfer that it moved on.
#[test]
fn reads_an_instance_a_contract_holds() {
	let location = LocationFixture::Contract { holder: CONTRACT, collection: 27 };
	let reads = scarcity(vec![
		(instance_key(330), location.encode()),
		(contract_nft_key(CONTRACT, 27, 330), HOLDER_NFT.to_vec()),
	]);

	let nfts = block_on(reads.instances_at(AT, &[330])).unwrap();

	let held: Vec<Option<HeldItem>> = nfts.into_iter().map(|nft| nft.map(HeldItem::from)).collect();
	assert_eq!(held, vec![Some(HeldItem { collection: 27, item: 13, instance: 330 })]);
}

/// The two maps must agree at one block. A key named for an instance it
/// does not hold is an inconsistent read, not an instance no key holds.
#[test]
fn an_owner_that_does_not_hold_its_instance_fails_the_read() {
	let reads = scarcity(vec![
		(instance_key(331), LocationFixture::Purse(HOLDER.0).encode()),
		(account_key(("Scarcity", "NftsByOwner"), HOLDER), HOLDER_NFT.to_vec()),
	]);

	let read = block_on(reads.instances_at(AT, &[331]));

	assert!(read.is_err(), "the owner holds instance 330, not 331");
}

#[test]
fn reads_each_lock_with_the_chain_time() {
	let lock = ScarcityLockFixture { retries: 2, until: 1_700_000_120 };
	let reads = scarcity(vec![
		(account_key(("Scarcity", "Locked"), HOLDER), lock.encode()),
		(map_key(("Timestamp", "Now"), Vec::new()), 1_700_000_000_000_u64.encode()),
	]);

	let locks = block_on(reads.locks_at(AT, &[HOLDER, EMPTY])).unwrap();

	let expected = KeyLocks { now: 1_700_000_000, until: vec![Some(1_700_000_120), None] };
	assert_eq!(locks, expected);
}

/// `LockInfo` as the pallet encodes it.
#[derive(Encode)]
struct ScarcityLockFixture {
	retries: u8,
	until: u64,
}

/// `Location` as the pallet encodes it.
#[derive(Encode)]
enum LocationFixture {
	Purse([u8; 32]),
	Contract { holder: [u8; 32], collection: u32 },
}

/// The `Scarcity::NextInstanceId` entry, the instance the next mint takes.
fn next_instance_id_entry() -> DynamicAddress<(), u64> {
	dynamic("Scarcity", "NextInstanceId")
}

/// How many of the newest instances the live read asks for.
const NEWEST_INSTANCES: u64 = 64;

/// The newest instances on the live chain read from wherever it holds them.
/// A change to the type the chain stores in `Instances` fails this read, as
/// it fails every deposit and revoke whose transfer reads its instance.
/// Run with `cargo test -p truapi --lib nft::scarcity::chain -- --ignored`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a live Asset Hub"]
async fn the_live_chain_reads_where_it_holds_its_newest_instances() {
	use crate::chain::{ChainHeads, live_asset_hub, live_asset_hub_genesis};

	let genesis = live_asset_hub_genesis();
	let chain = Arc::new(live_asset_hub(genesis));
	let storage: Arc<dyn WatchedStorage> = chain.clone();
	let at = chain.heads(genesis).await.expect("the node answers heads").finalized.hash;
	let next = storage.read_entries_at(genesis, at, &next_instance_id_entry(), &[()]).await;
	let next_instance = next.expect("NextInstanceId reads")[0].expect("NextInstanceId has a default");
	let newest: Vec<u64> = (next_instance.saturating_sub(NEWEST_INSTANCES)..next_instance).collect();
	let reads = ScarcityStorage::new(storage, chain, genesis);

	let nfts = reads.instances_at(at, &newest).await.expect("every instance decodes where it is held");

	assert!(nfts.iter().any(Option::is_some), "the newest instances are not all burned");
}
