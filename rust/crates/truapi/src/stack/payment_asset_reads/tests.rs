use std::{
	collections::HashMap,
	sync::{Arc, Mutex},
};

use futures::{executor, stream::BoxStream};
use parity_scale_codec::Encode;
use subxt::{client::OnlineClientAtBlock, config::SubstrateConfig};

use super::*;
use crate::{
	chain::{
		DecodableAtBlock, HashAndNumber, HeadEvent, Heads, Node, RawStorageChanges,
		StorageSnapshot, WatchedHead, serve,
	},
	chain_runtime::{ChainRuntime, RuntimeFailure},
	stack::fixtures,
	store::open_memory_core_db,
	test_support::{
		AssetMetadata, Sufficiency, asset_details, asset_hub_fixture_metadata, assets_key,
	},
	time::{RecordingTimer, Timer},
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

/// Paseo Next's services, paying in pUSD, with chains under `cache_key`.
fn services(cache_key: &str) -> StackServices {
	let chains = vec![
		fixtures::chain("AssetHub", "nightly-ah", ASSET_HUB, cache_key),
		fixtures::chain("People", "nightly-people", PEOPLE, cache_key),
	];
	StackServices {
		payment_asset: Some(fixtures::nightly_pusd()),
		..fixtures::services(chains, Vec::new())
	}
}

/// What Paseo Next's chains hold of pUSD: its metadata and details on Asset
/// Hub, and People's copy, which People does not count as sufficient.
fn pusd() -> Vec<([u8; 32], Vec<u8>, Vec<u8>)> {
	pusd_with_metadata(b"pUSD", 6)
}

/// What [`pusd`] holds, with `symbol` and `decimals` in the asset's metadata.
fn pusd_with_metadata(symbol: &[u8], decimals: u8) -> Vec<([u8; 32], Vec<u8>, Vec<u8>)> {
	let id = 50_000_413_u32.encode();
	let metadata = AssetMetadata {
		deposit: 0,
		name: b"Digital Dollar".to_vec(),
		symbol: symbol.to_vec(),
		decimals,
		is_frozen: false,
	};
	let location = hex::decode(PUSD_LOCATION).expect("hex");
	vec![
		(ASSET_HUB, assets_key("Metadata", &id), metadata.encode()),
		(ASSET_HUB, assets_key("Asset", &id), asset_details(Sufficiency::Sufficient)),
		(PEOPLE, assets_key("Asset", &location), asset_details(Sufficiency::Insufficient)),
	]
}

/// Two chains served by one scripted node running the Asset Hub fixture,
/// with storage by genesis hash and raw key. The first `unanswered` reads of
/// a finalized block fail, as they do while a chain is unreachable.
struct AssetChains {
	chain: ChainRuntime,
	values: HashMap<(H256, Vec<u8>), Vec<u8>>,
	unanswered: Mutex<usize>,
	timer: RecordingTimer,
}

impl AssetChains {
	fn new(values: Vec<([u8; 32], Vec<u8>, Vec<u8>)>, unanswered: usize) -> Self {
		let mut node = Node::new(3, 5);
		node.metadata = ASSET_HUB_METADATA_BYTES;
		let (_node, _provider, chain) = serve(node);
		let values = values.into_iter().map(|(genesis, key, value)| ((H256(genesis), key), value));
		Self {
			chain,
			values: values.collect(),
			unanswered: Mutex::new(unanswered),
			timer: RecordingTimer::default(),
		}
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
		Ok(DecodableAtBlock { at, metadata: asset_hub_fixture_metadata(), value })
	}

	fn timer(&self) -> Arc<dyn Timer> {
		Arc::new(self.timer.clone())
	}
}

fn token(symbol: &str, decimals: u8) -> Token {
	Token::try_new(symbol.to_owned(), decimals).expect("the test token is within a token's limits")
}

fn pusd_facts() -> PaymentAssetFacts {
	PaymentAssetFacts {
		pallet_index: 50,
		token: token("pUSD", 6),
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

/// A value that does not decode as the entry's type fails the same way on
/// the next try, since the chain still runs the same runtime. The read gives
/// up at once, so it does not try again every thirty seconds for the rest of
/// the session.
#[test]
fn a_value_that_does_not_decode_is_not_retried() {
	let mut values = pusd();
	values[1].2 = vec![0x01];

	let error = read(&AssetChains::new(values, 0)).expect_err("the details do not decode");

	assert_eq!(
		(
			matches!(error, PaymentAssetReadError::Chain(StorageWatchError::Decode { .. })),
			error.is_permanent()
		),
		(true, true)
	);
}

/// The app shows the symbol and reads amounts with the decimals, and an
/// amount with more than 38 decimals does not fit a `u128`. Metadata past
/// those limits stays until the asset's owner changes it, so the read gives
/// up at once. Metadata without a symbol is what the chain answers for an
/// asset it holds no metadata for.
#[test]
fn metadata_outside_a_tokens_limits_is_refused_and_not_retried() {
	let read_with = |symbol: &[u8], decimals: u8| {
		read(&AssetChains::new(pusd_with_metadata(symbol, decimals), 0))
			.map_err(|error| (error.to_string(), error.is_permanent()))
	};
	let outside = || {
		Err((
			"the payment asset's symbol or decimals are outside a token's limits".to_owned(),
			true,
		))
	};

	assert_eq!(
		[
			read_with(&[b'P'; 50], 38),
			read_with(&[b'P'; 51], 6),
			read_with(b"pUSD", 39),
			read_with(b"", 6),
		],
		[
			Ok(PaymentAssetFacts { token: token(&"P".repeat(50), 38), ..pusd_facts() }),
			outside(),
			outside(),
			Err(("Assets holds no asset 50000413 with a symbol".to_owned(), true)),
		]
	);
}

/// Facts outside a token's limits would write a symbol the app cannot show,
/// or amounts it cannot hold, into the chain config. The core database
/// outlives a build, so a row a build with other limits wrote, or one changed
/// on disk, counts as none, and the asset stays as the host's config lists it
/// until a read stores facts within them.
#[test]
fn stored_facts_outside_a_tokens_limits_count_as_none() {
	let db = open_memory_core_db();
	let chains = chains_of(&services("first"));
	let stored = |symbol: String, decimals: u8| {
		let read_for = chains.read_for();
		executor::block_on(db.write(move |tx| {
			tx.execute(DELETE_FACTS, [])?;
			tx.execute(
				STORE_FACTS,
				rusqlite::params![read_for, 50, symbol, decimals, true, false],
			)?;
			Ok(())
		}))
		.unwrap();
		executor::block_on(chains.stored_facts(&db)).unwrap()
	};

	assert_eq!(
		[
			stored("P".repeat(50), 38),
			stored(String::new(), 6),
			stored("P".repeat(51), 6),
			stored("pUSD".to_owned(), 39),
		],
		[
			Some(PaymentAssetFacts { token: token(&"P".repeat(50), 38), ..pusd_facts() }),
			None,
			None,
			None
		]
	);
}

/// The host writes the facts kept for the chains it runs now. Facts kept for
/// chains that restarted describe chains that are gone, and storing these
/// replaces them.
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
	let renamed = PaymentAssetFacts { token: token("dotUSD", 6), ..pusd_facts() };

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
	let timer = chains.timer.clone();
	let reads = PaymentAssetReads { chain: chains, db: db.clone() };
	let services = services("first");
	let host_told = Mutex::new(false);
	executor::block_on(reads.run(chains_of(&services), || *host_told.lock().unwrap() = true));
	let stored = executor::block_on(chains_of(&services).stored_facts(db));
	let waits = timer.waits();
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

/// People keys its copy of the asset by this location, so these bytes are
/// what the live chains hold the copy under: Paseo Next's pUSD from Asset Hub
/// 1500, and Polkadot's 7873 from Asset Hub 1000, both in pallet 50.
#[test]
fn the_location_is_the_key_the_chains_hold_the_copy_under() {
	let paseo_next = fixtures::nightly_pusd();
	let polkadot = PaymentAsset { id: 7873, issuer_para_id: 1000, ..fixtures::nightly_pusd() };

	assert_eq!(
		[
			AssetLocation::new(&paseo_next, 50).to_string(),
			AssetLocation::new(&polkadot, 50).to_string()
		],
		["0x010300711704320576c8eb0b", "0x010300a10f043205057b"]
	);
}

/// The chains decide what names the asset and how its amounts read: a config
/// that names another asset or the wrong decimals sends payments to the wrong
/// asset or shows amounts off by orders of magnitude. How the app shows the
/// asset, and every other asset and chain, stay as the config has them.
#[test]
fn the_asset_takes_what_the_chains_say_and_keeps_how_the_app_shows_it() {
	let mut config: Vec<Map<String, Value>> = serde_json::from_value(json!([
		{
			"chainId": "nightly-ah",
			"assets": [
				{ "assetId": 0, "symbol": "PAS", "precision": 12, "type": "native" },
				{
					"assetId": 3,
					"symbol": "pUSD",
					"precision": 18,
					"name": "Digital dollar",
					"type": "statemine",
					"typeExtras": { "assetId": "50000413", "isSufficient": true, "other": 1 },
				},
			],
		},
		{
			"chainId": "nightly-people",
			"assets": [{
				"assetId": 1,
				"symbol": "pUSD",
				"precision": 6,
				"icon": "https://icons.test.invalid/pusd.svg",
				"type": "statemine",
				"typeExtras": { "assetId": "0x0102", "palletName": "Assets", "isSufficient": true },
			}],
		},
		{ "chainId": "other", "assets": [{ "assetId": 3, "symbol": "OTH", "precision": 10 }] },
	]))
	.expect("a chain list");
	pusd_facts().write_into(&fixtures::nightly_pusd(), &mut config);

	let expected = json!([
		{
			"chainId": "nightly-ah",
			"assets": [
				{ "assetId": 0, "symbol": "PAS", "precision": 12, "type": "native" },
				{
					"assetId": 3,
					"symbol": "pUSD",
					"precision": 6,
					"name": "Digital dollar",
					"type": "statemine",
					"typeExtras": {
						"assetId": "50000413",
						"palletName": "Assets",
						"isSufficient": true,
						"other": 1,
					},
				},
			],
		},
		{
			"chainId": "nightly-people",
			"assets": [{
				"assetId": 1,
				"symbol": "pUSD",
				"precision": 6,
				"icon": "https://icons.test.invalid/pusd.svg",
				"type": "statemine",
				"typeExtras": {
					"assetId": format!("0x{PUSD_LOCATION}"),
					"palletName": "Assets",
					"isSufficient": false,
				},
			}],
		},
		{ "chainId": "other", "assets": [{ "assetId": 3, "symbol": "OTH", "precision": 10 }] },
	]);
	assert_eq!(Value::from(config), expected);
}

/// Without the asset under its kept id the app has nothing to pay in, so a
/// chain's entry that lacks it gets it. A chain the config has no entry for
/// gets none, since the app would not reach it.
#[test]
fn an_entry_without_the_asset_gets_it() {
	let mut config: Vec<Map<String, Value>> = serde_json::from_value(json!([
		{ "chainId": "nightly-people", "assets": [{ "assetId": 0, "symbol": "PAS", "precision": 10 }] },
	]))
	.expect("a chain list");
	pusd_facts().write_into(&fixtures::nightly_pusd(), &mut config);

	let expected = json!([{
		"chainId": "nightly-people",
		"assets": [
			{ "assetId": 0, "symbol": "PAS", "precision": 10 },
			{
				"assetId": 1,
				"symbol": "pUSD",
				"precision": 6,
				"type": "statemine",
				"typeExtras": {
					"assetId": format!("0x{PUSD_LOCATION}"),
					"palletName": "Assets",
					"isSufficient": false,
				},
			},
		],
	}]);
	assert_eq!(Value::from(config), expected);
}

/// What [`pusd`] holds without People's copy of the asset.
fn pusd_without_the_copy() -> Vec<([u8; 32], Vec<u8>, Vec<u8>)> {
	let mut values = pusd();
	values.pop();
	values
}
