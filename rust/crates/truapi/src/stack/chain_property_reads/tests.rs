use core::pin::pin;
use std::{
	collections::{BTreeMap, HashMap, VecDeque},
	sync::{Arc, Mutex},
};

use frame_metadata::{RuntimeMetadata, RuntimeMetadataPrefixed};
use futures::{
	StreamExt,
	channel::mpsc,
	executor,
	future::{Either, select},
	stream::BoxStream,
};
use parity_scale_codec::{Decode, Encode};
use serde_json::{Value, json};
use subxt::{client::OnlineClientAtBlock, config::SubstrateConfig};

use super::*;
use crate::{
	chain::{HashAndNumber, Node, RawStorageChanges, StorageSnapshot, WatchedHead, serve},
	chain_runtime::ChainRuntime,
	stack::fixtures,
	store::open_memory_core_db,
	time::{PendingTimer, RealTimer, RecordingTimer, Timer, within},
};

const RELAY: [u8; 32] = [0x91; 32];
const BULLETIN: [u8; 32] = [0x27; 32];

fn chains() -> Vec<HostChain> {
	vec![
		fixtures::chain("Relay", "release-relay", RELAY, "first"),
		fixtures::chain("Bulletin", "release-bulletin", BULLETIN, "first"),
	]
}

fn dot() -> Value {
	json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 })
}

fn unreachable() -> Result<Value, RuntimeFailure> {
	Err(RuntimeFailure::unavailable_with_reason("test", "the chain cannot be reached"))
}

/// What the core gets when a native host does not connect it to a chain.
/// The core cannot tell it from a node that answers with an error.
fn refused() -> Result<Value, RuntimeFailure> {
	Err(RuntimeFailure::host_failure("test", "chain provider unavailable"))
}

/// The address prefix each chain's runtime declares.
const RELAY_PREFIX: u16 = 42;
const BULLETIN_PREFIX: u16 = 0;

fn kept(chain_ids: &[&str]) -> BTreeMap<String, NativeToken> {
	let dot = || NativeToken { symbol: "DOT".to_owned(), decimals: 10 };
	chain_ids.iter().map(|chain_id| ((*chain_id).to_owned(), dot())).collect()
}

fn prefixes(chain_ids: &[&str]) -> BTreeMap<String, AddressPrefix> {
	let prefix =
		|chain_id| if chain_id == "release-relay" { RELAY_PREFIX } else { BULLETIN_PREFIX };
	chain_ids
		.iter()
		.map(|chain_id| ((*chain_id).to_owned(), AddressPrefix(prefix(*chain_id))))
		.collect()
}

/// A scripted node running Paseo's Bulletin runtime, which declares
/// [`BULLETIN_PREFIX`], with `System::SS58Prefix` set to `prefix`, or taken
/// out when `prefix` is `None`.
fn node_declaring(prefix: Option<u16>) -> Node {
	let mut node = Node::new(3, 5);
	let mut prefixed =
		RuntimeMetadataPrefixed::decode(&mut &node.metadata[..]).expect("the fixture decodes");
	let RuntimeMetadata::V14(metadata) = &mut prefixed.1 else {
		panic!("the fixture is V14 metadata");
	};
	let system = metadata.pallets.iter_mut().find(|pallet| pallet.name == "System");
	let constants = &mut system.expect("the runtime has a System pallet").constants;
	let is_prefix = |name: &str| name == "SS58Prefix";
	match prefix {
		Some(prefix) => {
			let constant = constants.iter_mut().find(|constant| is_prefix(&constant.name));
			constant.expect("the runtime declares a prefix").value = prefix.encode();
		},
		None => constants.retain(|constant| !is_prefix(&constant.name)),
	}
	node.metadata = Box::leak(prefixed.encode().into_boxed_slice());
	node
}

/// What each chain's spec answers, by genesis hash, in order, and the
/// scripted node that serves each chain's runtime. A chain repeats its last
/// answer once it has given the others. A chain's runtime fails its first
/// reads, as many as `unreachable_runtimes` gives it. Reads wait on `timer`,
/// real time unless `waiting_on` gives another clock.
struct Specs {
	answers: Mutex<HashMap<H256, VecDeque<Result<Value, RuntimeFailure>>>>,
	runtimes: HashMap<H256, ChainRuntime>,
	unreachable_runtimes: Mutex<HashMap<H256, usize>>,
	runtime_reads: Arc<Mutex<usize>>,
	timer: Arc<dyn Timer>,
}

impl Specs {
	fn new(
		relay: Vec<Result<Value, RuntimeFailure>>,
		bulletin: Vec<Result<Value, RuntimeFailure>>,
	) -> Self {
		Self::serving([node_declaring(Some(RELAY_PREFIX)), Node::new(3, 5)], relay, bulletin)
	}

	/// `nodes` serve the relay's runtime and the Bulletin's.
	fn serving(
		nodes: [Node; 2],
		relay: Vec<Result<Value, RuntimeFailure>>,
		bulletin: Vec<Result<Value, RuntimeFailure>>,
	) -> Self {
		let answers = [(H256(RELAY), relay.into()), (H256(BULLETIN), bulletin.into())];
		let [relay_runtime, bulletin_runtime] = nodes.map(|node| serve(node).2);
		Self {
			answers: Mutex::new(answers.into()),
			runtimes: [(H256(RELAY), relay_runtime), (H256(BULLETIN), bulletin_runtime)].into(),
			unreachable_runtimes: Mutex::default(),
			runtime_reads: Arc::default(),
			timer: Arc::new(RealTimer),
		}
	}

	fn waiting_on(self, timer: impl Timer + 'static) -> Self {
		Self { timer: Arc::new(timer), ..self }
	}

	fn runtime_unreachable(self, genesis: [u8; 32], reads: usize) -> Self {
		self.unreachable_runtimes.lock().unwrap().insert(H256(genesis), reads);
		self
	}
}

#[async_trait::async_trait]
impl ChainSpec for Specs {
	async fn properties(&self, genesis: H256) -> Result<Value, RuntimeFailure> {
		let mut answers = self.answers.lock().unwrap();
		let answers = answers.get_mut(&genesis).expect("a stack chain");
		match answers.len() {
			1 => answers[0].clone(),
			_ => answers.pop_front().expect("every chain has an answer"),
		}
	}
}

#[async_trait::async_trait]
impl WatchedStorage for Specs {
	async fn client_at_finalized_head(
		&self,
		genesis: H256,
	) -> Result<OnlineClientAtBlock<SubstrateConfig>, RuntimeFailure> {
		*self.runtime_reads.lock().unwrap() += 1;
		if let Some(unreachable) = self.unreachable_runtimes.lock().unwrap().get_mut(&genesis) &&
			*unreachable > 0
		{
			*unreachable -= 1;
			return Err(RuntimeFailure::unavailable("test"));
		}
		self.runtimes[&genesis].client_at_finalized_head(genesis).await
	}

	async fn client_at(
		&self,
		genesis: H256,
		at: HashAndNumber,
	) -> Result<OnlineClientAtBlock<SubstrateConfig>, RuntimeFailure> {
		self.runtimes[&genesis].client_at(genesis, at).await
	}

	async fn watch_raw_key_changes(
		&self,
		_genesis: H256,
		_head: WatchedHead,
		_keys: Vec<Vec<u8>>,
	) -> Result<BoxStream<'static, Result<RawStorageChanges, RuntimeFailure>>, RuntimeFailure> {
		Err(RuntimeFailure::host_failure("test", "this fake reads no storage"))
	}

	async fn read_raw_keys_at(
		&self,
		_genesis: H256,
		_at: H256,
		_keys: Vec<Vec<u8>>,
	) -> Result<StorageSnapshot, RuntimeFailure> {
		Err(RuntimeFailure::host_failure("test", "this fake reads no storage"))
	}

	fn timer(&self) -> Arc<dyn Timer> {
		self.timer.clone()
	}
}

/// What a read did: how long it waited, how often it read a runtime, what
/// it kept, and how often it told the host.
#[derive(Debug, PartialEq)]
struct Run {
	waits: Vec<Duration>,
	runtime_reads: usize,
	tokens: BTreeMap<String, NativeToken>,
	prefixes: BTreeMap<String, AddressPrefix>,
	host_told: usize,
}

fn run(specs: Specs, db: &Db) -> Run {
	let timer = RecordingTimer::default();
	let specs = specs.waiting_on(timer.clone());
	let runtime_reads = specs.runtime_reads.clone();
	let reads = ChainPropertyReads { chain: specs, db: db.clone() };
	let host_told = Mutex::new(0);
	executor::block_on(reads.run(chains(), || *host_told.lock().unwrap() += 1));
	let tokens = executor::block_on(NativeToken::stored(db, &chains())).unwrap();
	let prefixes = executor::block_on(AddressPrefix::stored(db, &chains())).unwrap();
	let runtime_reads = *runtime_reads.lock().unwrap();
	let host_told = host_told.into_inner().unwrap();
	Run { waits: timer.waits(), runtime_reads, tokens, prefixes, host_told }
}

/// Chains connect after the core starts, and a native host refuses a chain
/// until its own chain list has it, so a chain that cannot be reached or is
/// refused is asked again, less often each time. The host is told once per
/// token and prefix kept, since its chain config changes with each.
#[test]
fn a_chain_is_asked_again_until_it_answers_and_the_host_is_told_of_each_value() {
	let db = open_memory_core_db();
	let specs = Specs::new(vec![unreachable(), refused(), Ok(dot())], vec![Ok(dot())]);

	assert_eq!(
		run(specs, &db),
		Run {
			waits: vec![FIRST_RETRY, FIRST_RETRY * 2],
			runtime_reads: 2,
			tokens: kept(&["release-bulletin", "release-relay"]),
			prefixes: prefixes(&["release-bulletin", "release-relay"]),
			host_told: 4,
		}
	);
}

/// Every launch reads the tokens again, and the host is told only of the
/// ones that changed, since taking the chain config again costs a chain
/// sync. A spec that no longer names a token drops the one kept for its
/// chain, so the host's own config applies again. A prefix kept for the
/// chain's genesis hash is not read again, because reading it downloads the
/// whole runtime metadata.
#[test]
fn the_host_is_told_only_of_tokens_that_changed_and_prefixes_are_read_once() {
	let db = open_memory_core_db();
	run(Specs::new(vec![Ok(dot())], vec![Ok(dot())]), &db);

	assert_eq!(
		run(Specs::new(vec![Ok(dot())], vec![Ok(json!({}))]), &db),
		Run {
			waits: Vec::new(),
			runtime_reads: 0,
			tokens: kept(&["release-relay"]),
			prefixes: prefixes(&["release-bulletin", "release-relay"]),
			host_told: 1,
		}
	);
}

/// A runtime that cannot be reached is asked again on the same schedule as
/// a spec, and its prefix is kept once it answers.
#[test]
fn a_runtime_is_asked_again_until_it_answers() {
	let db = open_memory_core_db();
	let specs = Specs::new(vec![Ok(dot())], vec![Ok(dot())]).runtime_unreachable(BULLETIN, 2);

	assert_eq!(
		run(specs, &db),
		Run {
			waits: vec![FIRST_RETRY, FIRST_RETRY * 2],
			runtime_reads: 4,
			tokens: kept(&["release-bulletin", "release-relay"]),
			prefixes: prefixes(&["release-bulletin", "release-relay"]),
			host_told: 4,
		}
	);
}

/// A runtime that declares no prefix, or one beyond the 14 bits SS58 holds,
/// keeps none for its chain, so the host's own config applies. Nothing kept
/// says it declared none, so the next launch downloads its metadata again.
#[test]
fn a_runtime_without_a_usable_prefix_keeps_none_and_is_read_again() {
	let db = open_memory_core_db();
	let specs = || {
		let nodes = [node_declaring(None), node_declaring(Some(1 << 14))];
		Specs::serving(nodes, vec![Ok(dot())], vec![Ok(dot())])
	};
	run(specs(), &db);

	assert_eq!(
		run(specs(), &db),
		Run {
			waits: Vec::new(),
			runtime_reads: 2,
			tokens: kept(&["release-bulletin", "release-relay"]),
			prefixes: BTreeMap::new(),
			host_told: 0,
		}
	);
}

/// A launch that cannot look up which prefixes are kept reads every chain's
/// runtime, since it cannot tell which chains still need one.
#[test]
fn every_runtime_is_read_when_the_kept_prefixes_cannot_be_looked_up() {
	let db = open_memory_core_db();
	run(Specs::new(vec![Ok(dot())], vec![Ok(dot())]), &db);
	executor::block_on(
		db.write(|tx| Ok(tx.execute("ALTER TABLE chain_properties RENAME TO gone", [])?)),
	)
	.expect("the table is renamed");
	let specs = Specs::new(vec![Ok(dot())], vec![Ok(dot())]).waiting_on(RecordingTimer::default());
	let runtime_reads = specs.runtime_reads.clone();

	executor::block_on(ChainPropertyReads { chain: specs, db }.run(chains(), || {}));

	assert_eq!(*runtime_reads.lock().unwrap(), 2);
}

/// A chain the host refuses, or whose runtime cannot be reached, must not
/// keep the host from learning the tokens and prefixes of the chains that
/// answer. While it is asked again it keeps the token read at an earlier
/// launch, since a chain's spec does not change while its genesis hash stays
/// the same.
#[test]
fn a_chain_that_cannot_be_read_keeps_its_token_and_holds_up_no_other() {
	let db = open_memory_core_db();
	let earlier = NativeToken { symbol: "DOT".to_owned(), decimals: 10 };
	executor::block_on(NativeToken::store(&db, &chains()[0], Some(earlier))).unwrap();
	let specs = Specs::new(vec![refused()], vec![Ok(dot())]).runtime_unreachable(RELAY, usize::MAX);
	let reads = ChainPropertyReads { chain: specs.waiting_on(PendingTimer), db: db.clone() };
	let (tell, told) = mpsc::unbounded();
	let run = pin!(reads.run(chains(), move || tell.unbounded_send(()).unwrap()));

	let told_twice = told.take(2).collect::<Vec<()>>();
	let first_two = executor::block_on(within(Duration::from_secs(10), select(run, told_twice)));

	assert!(
		matches!(first_two, Some(Either::Right((ref told, _))) if told.len() == 2),
		"the relay's endless retries must not hold up the Bulletin's token and prefix"
	);
	assert_eq!(
		executor::block_on(async {
			let tokens = NativeToken::stored(&db, &chains()).await?;
			Ok::<_, DbError>((tokens, AddressPrefix::stored(&db, &chains()).await?))
		})
		.unwrap(),
		(kept(&["release-bulletin", "release-relay"]), prefixes(&["release-bulletin"]))
	);
}
