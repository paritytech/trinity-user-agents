use std::sync::{Arc, Mutex};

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
	test_support::{AssetMetadata, asset_hub_fixture_metadata, asset_metadata_key},
	time::{RecordingTimer, Timer},
};

/// Metadata of Paseo Asset Hub Next at spec 3004000, whose `Assets` pallet
/// has index 50.
const ASSET_HUB_METADATA_BYTES: &[u8] =
	include_bytes!("../../../tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale");

const ASSET_HUB: [u8; 32] = [0xcc; 32];
const PEOPLE: [u8; 32] = [0xa1; 32];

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

/// The metadata Paseo Next's Asset Hub holds for pUSD.
fn pusd() -> Vec<u8> {
	pusd_with(b"pUSD", 6)
}

/// What [`pusd`] holds, with `symbol` and `decimals`.
fn pusd_with(symbol: &[u8], decimals: u8) -> Vec<u8> {
	AssetMetadata {
		deposit: 0,
		name: b"Digital Dollar".to_vec(),
		symbol: symbol.to_vec(),
		decimals,
		is_frozen: false,
	}
	.encode()
}

/// Asset Hub served by a scripted node running its fixture, with `metadata`
/// as what it holds for pUSD and nothing for any other key or chain. The first
/// `unanswered` reads of a finalized block fail, as they do while the chain is
/// unreachable, and the first `unreadable` reads of a key give a value that
/// does not decode.
struct AssetHub {
	chain: ChainRuntime,
	metadata: Option<Vec<u8>>,
	unanswered: Mutex<usize>,
	unreadable: Mutex<usize>,
	timer: RecordingTimer,
}

impl AssetHub {
	fn new(metadata: Option<Vec<u8>>, unanswered: usize) -> Self {
		let mut node = Node::new(3, 5);
		node.metadata = ASSET_HUB_METADATA_BYTES;
		let (_node, _provider, chain) = serve(node);
		Self {
			chain,
			metadata,
			unanswered: Mutex::new(unanswered),
			unreadable: Mutex::new(0),
			timer: RecordingTimer::default(),
		}
	}
}

/// Whether any of `remaining` was left, using one up.
fn use_up(remaining: &Mutex<usize>) -> bool {
	let mut remaining = remaining.lock().unwrap();
	let was_left = *remaining > 0;
	*remaining = remaining.saturating_sub(1);
	was_left
}

#[async_trait::async_trait]
impl ChainHeads for AssetHub {
	async fn heads(&self, genesis: H256) -> Result<Heads, RuntimeFailure> {
		self.chain.heads(genesis).await
	}

	async fn finalized_block(&self, genesis: H256) -> Result<HashAndNumber, RuntimeFailure> {
		if use_up(&self.unanswered) {
			return Err(RuntimeFailure::host_failure("test", "the chain is unreachable"));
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
impl WatchedStorage for AssetHub {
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
		let pusd = asset_metadata_key(50_000_413);
		let value = keys
			.into_iter()
			.map(|key| self.metadata.clone().filter(|_| genesis.0 == ASSET_HUB && key == pusd))
			.collect();
		let value = if use_up(&self.unreadable) { vec![Some(vec![0x01])] } else { value };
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
	PaymentAssetFacts { pallet_index: 50, token: token("pUSD", 6) }
}

fn issued(services: &StackServices) -> IssuedPaymentAsset {
	IssuedPaymentAsset::of(services).expect("the services name a payment asset")
}

fn read(asset_hub: &AssetHub) -> Result<PaymentAssetFacts, PaymentAssetReadError> {
	executor::block_on(issued(&services("first")).read(asset_hub))
}

/// The pallet's index comes from Asset Hub's runtime, and the symbol and
/// decimals from the metadata it holds for the asset. The fake answers only
/// for that chain and that entry, so a read of another finds nothing.
#[test]
fn the_facts_come_from_the_chain_that_issues_the_asset() {
	assert_eq!(read(&AssetHub::new(Some(pusd()), 0)).expect("Asset Hub holds pUSD"), pusd_facts());
}

/// The app shows the symbol and reads amounts with the decimals, and an
/// amount with more than 38 decimals does not fit a `u128`. Metadata past
/// those limits stays until the asset's owner changes it, so the read gives
/// up at once. It does so too when the chain holds no metadata for the asset,
/// or metadata without a symbol: the chain answers the same until the operator
/// changes something.
#[test]
fn metadata_that_gives_no_token_is_refused_and_not_retried() {
	let read = |metadata: Option<Vec<u8>>| {
		read(&AssetHub::new(metadata, 0)).map_err(|error| (error.to_string(), error.is_permanent()))
	};
	let read_with = |symbol: &[u8], decimals: u8| read(Some(pusd_with(symbol, decimals)));
	let outside = || {
		Err((
			"the payment asset's symbol or decimals are outside a token's limits".to_owned(),
			true,
		))
	};
	let not_issued = || Err(("Assets holds no asset 50000413 with a symbol".to_owned(), true));

	assert_eq!(
		[
			read_with(&[b'P'; 50], 38),
			read_with(&[b'P'; 51], 6),
			read_with(b"pUSD", 39),
			read_with(b"", 6),
			read(None),
		],
		[
			Ok(PaymentAssetFacts { token: token(&"P".repeat(50), 38), ..pusd_facts() }),
			outside(),
			outside(),
			not_issued(),
			not_issued(),
		]
	);
}

/// Facts outside a token's limits would give the app a symbol it cannot show,
/// or amounts it cannot hold. The core database outlives a build, so a row a
/// build with other limits wrote, or one changed on disk, counts as none, and
/// the app keeps what its own config says of the asset until a read stores
/// facts within them.
#[test]
fn stored_facts_outside_a_tokens_limits_count_as_none() {
	let db = open_memory_core_db();
	let asset = issued(&services("first"));
	let stored = |symbol: String, decimals: u8| {
		let read_for = asset.read_for();
		executor::block_on(db.write(move |tx| {
			tx.execute(DELETE_FACTS, [])?;
			tx.execute(STORE_FACTS, rusqlite::params![read_for, 50, symbol, decimals])?;
			Ok(())
		}))
		.unwrap();
		executor::block_on(asset.stored_facts(&db)).unwrap()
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

/// The host takes the facts kept for the chain it runs now. Facts kept for a
/// chain that restarted describe a chain that is gone, and storing these
/// replaces them.
#[test]
fn facts_are_kept_for_the_chain_they_were_read_from() {
	let db = open_memory_core_db();
	let first = issued(&services("first"));
	let restarted = issued(&services("restarted"));

	let first_store = executor::block_on(first.store_facts(&db, Some(pusd_facts()))).unwrap();
	let stored_for_restarted = executor::block_on(restarted.stored_facts(&db)).unwrap();
	let restarted_store =
		executor::block_on(restarted.store_facts(&db, Some(pusd_facts()))).unwrap();
	let stored_for_first = executor::block_on(first.stored_facts(&db)).unwrap();

	assert_eq!(
		(first_store, stored_for_restarted, restarted_store, stored_for_first),
		(true, None, true, None)
	);
}

/// The host takes the facts again only when they changed, so the same facts
/// read again change nothing, and different ones do.
#[test]
fn storing_facts_answers_whether_they_changed() {
	let db = open_memory_core_db();
	let asset = issued(&services("first"));
	let renamed = PaymentAssetFacts { token: token("dotUSD", 6), ..pusd_facts() };

	let stores = [pusd_facts(), pusd_facts(), renamed.clone()]
		.map(|facts| executor::block_on(asset.store_facts(&db, Some(facts))).unwrap());

	assert_eq!(
		(stores, executor::block_on(asset.stored_facts(&db)).unwrap()),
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

/// Runs a read of `asset_hub` into `db`.
fn run(asset_hub: AssetHub, db: &Db) -> Run {
	let timer = asset_hub.timer.clone();
	let reads = PaymentAssetReads { chain: asset_hub, db: db.clone() };
	let services = services("first");
	let host_told = Mutex::new(false);
	executor::block_on(reads.run(issued(&services), || *host_told.lock().unwrap() = true));
	let stored = executor::block_on(issued(&services).stored_facts(db));
	let waits = timer.waits();
	Run { waits, stored: stored.unwrap(), host_told: host_told.into_inner().unwrap() }
}

/// Chains connect after the core starts, so a read waits and tries again
/// until its chain answers, then keeps the facts and tells the host, which
/// takes them from there.
#[test]
fn a_read_tries_again_until_the_chain_answers_and_tells_the_host() {
	let db = open_memory_core_db();

	assert_eq!(
		run(AssetHub::new(Some(pusd()), 2), &db),
		Run { waits: vec![RETRY_DELAY, RETRY_DELAY], stored: Some(pusd_facts()), host_told: true }
	);
}

/// One node's unreadable answer says nothing of the asset, so the read tries
/// again and the facts from an earlier launch stay. Dropping them would send
/// the app back to what its own config says of the asset until the next launch.
#[test]
fn an_unreadable_answer_is_read_again_and_drops_nothing() {
	let db = open_memory_core_db();
	run(AssetHub::new(Some(pusd()), 0), &db);
	let asset_hub = AssetHub { unreadable: Mutex::new(1), ..AssetHub::new(Some(pusd()), 0) };

	assert_eq!(
		run(asset_hub, &db),
		Run { waits: vec![RETRY_DELAY], stored: Some(pusd_facts()), host_told: false }
	);
}

/// Every launch reads the facts again, and the host is told only when they
/// changed, since taking them again costs a chain sync.
#[test]
fn a_read_of_unchanged_facts_does_not_tell_the_host() {
	let db = open_memory_core_db();
	run(AssetHub::new(Some(pusd()), 0), &db);

	assert_eq!(
		run(AssetHub::new(Some(pusd()), 0), &db),
		Run { waits: Vec::new(), stored: Some(pusd_facts()), host_told: false }
	);
}

/// A chain that does not hold the asset will not hold it on the next try
/// either, so the read gives up for this launch, and the host keeps the
/// config as it lists the asset.
#[test]
fn a_read_gives_up_when_the_chain_does_not_hold_the_asset() {
	let db = open_memory_core_db();

	assert_eq!(
		run(AssetHub::new(None, 0), &db),
		Run { waits: Vec::new(), stored: None, host_told: false }
	);
}

/// Facts kept from an earlier launch would go on describing an asset the
/// chain no longer holds, over any fix to the host's own config, so
/// a read that finds the asset gone drops them and tells the host.
#[test]
fn facts_the_chain_no_longer_confirms_are_dropped() {
	let db = open_memory_core_db();
	run(AssetHub::new(Some(pusd()), 0), &db);

	assert_eq!(
		run(AssetHub::new(None, 0), &db),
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
