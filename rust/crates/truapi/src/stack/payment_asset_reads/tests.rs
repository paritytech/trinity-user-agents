use std::{collections::HashMap, sync::Mutex};

use futures::{executor, future::BoxFuture, stream::BoxStream};
use parity_scale_codec::{Decode, Encode};
use sp_crypto_hashing::{blake2_128, twox_128};
use subxt::{ArcMetadata, client::OnlineClientAtBlock, config::SubstrateConfig};

use super::*;
use crate::{
	chain::{
		DecodableAtBlock, HashAndNumber, HeadEvent, Heads, Node, RawStorageChanges,
		StorageSnapshot, WatchedHead, serve,
	},
	chain_runtime::{ChainRuntime, RuntimeFailure},
	stack::KeptAsset,
	store::open_memory_core_db,
};

/// Metadata of Paseo Asset Hub Next at spec 3004000, whose `Assets` pallet
/// has index 50. People runs the same pallet, keyed by location instead of
/// id, so these tests read both chains under it.
const ASSET_HUB_METADATA_BYTES: &[u8] =
	include_bytes!("../../../tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale");

const ASSET_HUB: [u8; 32] = [0xcc; 32];
const PEOPLE: [u8; 32] = [0xa1; 32];

/// Where Paseo Next's People keeps its copy of pUSD, Asset Hub 1500's asset
/// 50000413 in pallet 50.
const PUSD_LOCATION: &str = "010300711704320576c8eb0b";

fn asset_hub_metadata() -> ArcMetadata {
	let prefixed =
		frame_metadata::RuntimeMetadataPrefixed::decode(&mut &ASSET_HUB_METADATA_BYTES[..])
			.expect("the Asset Hub fixture decodes");
	ArcMetadata::from(subxt::Metadata::try_from(prefixed).expect("the fixture is subxt metadata"))
}

fn chain(role: &str, chain_id: &str, genesis: [u8; 32], cache_key: &str) -> HostChain {
	HostChain {
		role: role.to_owned(),
		chain_id: chain_id.to_owned(),
		genesis_hash: genesis,
		rpc: Vec::new(),
		cache_key: cache_key.to_owned(),
	}
}

/// Paseo Next's services, paying in pUSD, with chains under `cache_key`.
fn services(cache_key: &str) -> StackServices {
	StackServices {
		chains: vec![
			chain("AssetHub", "nightly-ah", ASSET_HUB, cache_key),
			chain("People", "nightly-people", PEOPLE, cache_key),
		],
		hop_nodes: Vec::new(),
		dub: "https://dub.test.invalid/".to_owned(),
		turn: "https://turn.test.invalid/".to_owned(),
		ipfs_gateway: "https://ipfs.test.invalid/ipfs/".to_owned(),
		dotns_content_resolver: [0xd2; 20],
		dotns_registry: None,
		account_data_store: None,
		coinage_instance: 0,
		payment_asset: Some(PaymentAsset {
			paid: KeptAsset { chain_id: "nightly-people".to_owned(), asset_id: 1 },
			issued: KeptAsset { chain_id: "nightly-ah".to_owned(), asset_id: 3 },
			pallet: "Assets".to_owned(),
			id: 50_000_413,
			issuer_para_id: 1500,
		}),
	}
}

/// A key of `Assets.{entry}` under `Blake2_128Concat`, as the pallet hashes
/// its keys.
fn assets_key(entry: &str, key: &[u8]) -> Vec<u8> {
	[twox_128(b"Assets").as_slice(), &twox_128(entry.as_bytes()), &blake2_128(key), key].concat()
}

/// `AssetMetadata` as the pallet encodes it.
#[derive(Encode)]
struct MetadataFixture {
	deposit: u128,
	name: Vec<u8>,
	symbol: Vec<u8>,
	decimals: u8,
	is_frozen: bool,
}

/// `AssetDetails` as the pallet encodes it, with a live status.
fn details(is_sufficient: bool) -> Vec<u8> {
	let account = [0x11_u8; 32];
	(account, account, account, account, 1_000_000_u128, 0_u128, 1_u128)
		.encode()
		.into_iter()
		.chain((is_sufficient, 3_u32, 2_u32, 0_u32, 0_u8).encode())
		.collect()
}

/// What Paseo Next's chains hold of pUSD: its metadata and details on Asset
/// Hub, and People's copy, which People does not count as sufficient.
fn pusd() -> Vec<([u8; 32], Vec<u8>, Vec<u8>)> {
	let id = 50_000_413_u32.encode();
	let metadata = MetadataFixture {
		deposit: 0,
		name: b"Digital Dollar".to_vec(),
		symbol: b"pUSD".to_vec(),
		decimals: 6,
		is_frozen: false,
	};
	let location = hex::decode(PUSD_LOCATION).expect("hex");
	vec![
		(ASSET_HUB, assets_key("Metadata", &id), metadata.encode()),
		(ASSET_HUB, assets_key("Asset", &id), details(true)),
		(PEOPLE, assets_key("Asset", &location), details(false)),
	]
}

/// Two chains served by one scripted node running the Asset Hub fixture,
/// with storage by genesis hash and raw key. The first `unanswered` reads of
/// a finalized block fail, as they do while a chain is unreachable.
struct AssetChains {
	chain: ChainRuntime,
	values: HashMap<(H256, Vec<u8>), Vec<u8>>,
	unanswered: Mutex<usize>,
}

impl AssetChains {
	fn new(values: Vec<([u8; 32], Vec<u8>, Vec<u8>)>, unanswered: usize) -> Self {
		let mut node = Node::new(3, 5);
		node.metadata = ASSET_HUB_METADATA_BYTES;
		let (_node, _provider, chain) = serve(node);
		let values = values.into_iter().map(|(genesis, key, value)| ((H256(genesis), key), value));
		Self { chain, values: values.collect(), unanswered: Mutex::new(unanswered) }
	}
}

#[async_trait::async_trait]
impl ChainHeads for AssetChains {
	async fn heads(&self, genesis: H256) -> Result<Heads, RuntimeFailure> {
		self.chain.heads(genesis).await
	}

	async fn finalized_block(&self, genesis: H256) -> Result<HashAndNumber, RuntimeFailure> {
		{
			let mut unanswered = self.unanswered.lock().unwrap();
			if *unanswered > 0 {
				*unanswered -= 1;
				return Err(RuntimeFailure::host_failure("test", "the chain is unreachable"));
			}
		}
		self.chain.finalized_block(genesis).await
	}

	async fn head_events(
		&self,
		genesis: H256,
	) -> Result<BoxStream<'static, Result<HeadEvent, RuntimeFailure>>, RuntimeFailure> {
		self.chain.head_events(genesis).await
	}
}

#[async_trait::async_trait]
impl WatchedStorage for AssetChains {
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
		genesis: H256,
		at: H256,
		keys: Vec<Vec<u8>>,
	) -> Result<StorageSnapshot, RuntimeFailure> {
		let value: Vec<Option<Vec<u8>>> =
			keys.into_iter().map(|key| self.values.get(&(genesis, key)).cloned()).collect();
		let at = HashAndNumber { hash: at, number: 3 };
		Ok(DecodableAtBlock { at, metadata: asset_hub_metadata(), value })
	}

	fn timer(&self) -> Arc<dyn Timer> {
		Arc::new(ImmediateTimer::default())
	}
}

/// A clock whose waits end at once, recording how long each was.
#[derive(Default)]
struct ImmediateTimer {
	waits: Mutex<Vec<Duration>>,
}

impl Timer for ImmediateTimer {
	fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()> {
		self.waits.lock().unwrap().push(duration);
		Box::pin(async {})
	}

	fn now(&self) -> Duration {
		Duration::ZERO
	}
}

fn pusd_facts() -> PaymentAssetFacts {
	PaymentAssetFacts {
		pallet_index: 50,
		symbol: "pUSD".to_owned(),
		decimals: 6,
		sufficient_where_issued: true,
		sufficient_where_paid: false,
	}
}

fn chains_of(services: &StackServices) -> PaymentAssetChains {
	PaymentAssetChains::of(services).expect("the services name a payment asset")
}

fn read(chains: &AssetChains) -> Result<PaymentAssetFacts, PaymentAssetReadError> {
	let asset = chains_of(&services("first"));
	executor::block_on(asset.read(chains))
}

/// Each fact comes from the entry that holds it on the chain that holds it:
/// the pallet's index from Asset Hub's runtime, the symbol and decimals from
/// the asset's metadata there, and whether each chain counts the asset as
/// sufficient from its own details. People's copy is found only under the
/// location built from that index, so a wrong index or key finds nothing.
#[test]
fn the_facts_come_from_the_entries_that_hold_them() {
	assert_eq!(read(&AssetChains::new(pusd(), 0)).expect("the chains hold pUSD"), pusd_facts());
}

/// A chain that answers that it does not hold the asset as the descriptor
/// names it will answer the same until the operator changes something, so
/// the read names the missing part and does not try again.
#[test]
fn a_missing_part_of_the_asset_is_named_and_not_retried() {
	let without = |dropped: usize| {
		let mut values = pusd();
		values.remove(dropped);
		read(&AssetChains::new(values, 0))
			.map_err(|error| (error.to_string(), error.is_permanent()))
	};

	assert_eq!(
		[without(0), without(1), without(2)],
		[
			Err(("Assets holds no asset 50000413 with a symbol".to_owned(), true)),
			Err(("Assets holds no asset 50000413 with a symbol".to_owned(), true)),
			Err((
				format!(
					"the chain that runs Coinage holds no copy of the payment asset at 0x{PUSD_LOCATION}"
				),
				true,
			)),
		]
	);
}

/// The host writes the facts kept for the chains it runs now. Facts kept for
/// chains that restarted describe chains that are gone, so they are not
/// these chains' facts, and storing these replaces them.
#[test]
fn facts_are_kept_for_the_chains_they_were_read_from() {
	let db = open_memory_core_db();
	let first_chains = chains_of(&services("first"));
	let restarted_chains = chains_of(&services("restarted"));

	let first_store =
		executor::block_on(first_chains.store_facts(&db, Some(pusd_facts()))).unwrap();
	let stored_for_restarted = executor::block_on(restarted_chains.stored_facts(&db)).unwrap();
	let restarted_store =
		executor::block_on(restarted_chains.store_facts(&db, Some(pusd_facts()))).unwrap();
	let stored_for_first = executor::block_on(first_chains.stored_facts(&db)).unwrap();

	assert_eq!(
		(first_store, stored_for_restarted, restarted_store, stored_for_first),
		(true, None, true, None)
	);
}

/// The host takes the chain config again only when it would change, so the
/// same facts read again change nothing, and different ones do.
#[test]
fn storing_facts_answers_whether_they_changed() {
	let db = open_memory_core_db();
	let chains = chains_of(&services("first"));
	let renamed = PaymentAssetFacts { symbol: "dotUSD".to_owned(), ..pusd_facts() };

	let stores = [pusd_facts(), pusd_facts(), renamed.clone()]
		.map(|facts| executor::block_on(chains.store_facts(&db, Some(facts))).unwrap());

	assert_eq!(
		(stores, executor::block_on(chains.stored_facts(&db)).unwrap()),
		([true, false, true], Some(renamed))
	);
}

/// What a run of [`PaymentAssetReads::run`] left behind.
#[derive(Debug, PartialEq)]
struct Run {
	waits: Vec<Duration>,
	stored: Option<PaymentAssetFacts>,
	host_told: bool,
}

/// Runs a read over `chains` into `db`.
fn run(chains: AssetChains, db: &Db) -> Run {
	let timer = Arc::new(ImmediateTimer::default());
	let reads = PaymentAssetReads { chain: chains, db: db.clone(), timer: timer.clone() };
	let services = services("first");
	let host_told = Mutex::new(false);
	executor::block_on(reads.run(chains_of(&services), || *host_told.lock().unwrap() = true));
	let stored = executor::block_on(chains_of(&services).stored_facts(db));
	let waits = timer.waits.lock().unwrap().clone();
	Run { waits, stored: stored.unwrap(), host_told: host_told.into_inner().unwrap() }
}

/// Chains connect after the core starts, so a read waits and tries again
/// until they answer, then keeps the facts and tells the host, whose chain
/// config changes with them.
#[test]
fn a_read_tries_again_until_the_chains_answer_and_tells_the_host() {
	let db = open_memory_core_db();

	assert_eq!(
		run(AssetChains::new(pusd(), 2), &db),
		Run { waits: vec![RETRY_DELAY, RETRY_DELAY], stored: Some(pusd_facts()), host_told: true }
	);
}

/// Every launch reads the facts again, and the host is told only when they
/// changed, since taking the chain config again costs a chain sync.
#[test]
fn a_read_of_unchanged_facts_does_not_tell_the_host() {
	let db = open_memory_core_db();
	run(AssetChains::new(pusd(), 0), &db);

	assert_eq!(
		run(AssetChains::new(pusd(), 0), &db),
		Run { waits: Vec::new(), stored: Some(pusd_facts()), host_told: false }
	);
}

/// A chain that does not hold the asset will not hold it on the next try
/// either, so the read gives up for this launch, and the host keeps the
/// config as it lists the asset.
#[test]
fn a_read_gives_up_when_a_chain_does_not_hold_the_asset() {
	let db = open_memory_core_db();

	assert_eq!(
		run(AssetChains::new(pusd_without_the_copy(), 0), &db),
		Run { waits: Vec::new(), stored: None, host_told: false }
	);
}

/// Facts kept from an earlier launch would go on writing an asset the chains
/// no longer hold into the config, over any fix to the host's own config, so
/// a read that finds the asset gone drops them and tells the host.
#[test]
fn facts_the_chains_no_longer_confirm_are_dropped() {
	let db = open_memory_core_db();
	run(AssetChains::new(pusd(), 0), &db);

	assert_eq!(
		run(AssetChains::new(pusd_without_the_copy(), 0), &db),
		Run { waits: Vec::new(), stored: None, host_told: true }
	);
}

/// What [`pusd`] holds without People's copy of the asset.
fn pusd_without_the_copy() -> Vec<([u8; 32], Vec<u8>, Vec<u8>)> {
	let mut values = pusd();
	values.pop();
	values
}
