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
};
use parity_scale_codec::{Decode, Encode};
use serde_json::{Value, json};

use super::*;
use crate::{
	Spawner,
	chain::Node,
	stack::fixtures,
	store::open_memory_core_db,
	test_support::ScriptedProvider,
	time::{ManualTimer, RecordingTimer, within},
};

const RELAY: [u8; 32] = [0x91; 32];
const BULLETIN: [u8; 32] = [0x27; 32];

fn chains() -> Vec<HostChain> {
	vec![
		fixtures::chain("Relay", "release-relay", RELAY, "first"),
		fixtures::chain("Bulletin", "release-bulletin", BULLETIN, "first"),
	]
}

fn dot() -> Result<Value, &'static str> {
	Ok(json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 }))
}

/// The error a node answers when it cannot serve the request, and that a
/// native host answers for a chain its chain list does not have yet. The
/// core cannot tell the two apart.
fn failed() -> Result<Value, &'static str> {
	Err("the chain cannot be read")
}

/// The address prefix each chain's runtime declares.
const RELAY_PREFIX: u16 = 42;
const BULLETIN_PREFIX: u16 = 0;

fn kept(chain_ids: &[&str]) -> BTreeMap<String, NativeToken> {
	let token = || {
		let properties = dot().expect("the properties of a chain that answers");
		NativeToken::from_properties(&properties).expect("a token")
	};
	chain_ids.iter().map(|chain_id| ((*chain_id).to_owned(), token())).collect()
}

fn prefixes(chain_ids: &[&str]) -> BTreeMap<String, AddressPrefix> {
	let prefix =
		|chain_id| if chain_id == "release-relay" { RELAY_PREFIX } else { BULLETIN_PREFIX };
	let kept = |chain_id| AddressPrefix::try_new(prefix(chain_id)).expect("a prefix SS58 holds");
	chain_ids
		.iter()
		.map(|chain_id| ((*chain_id).to_owned(), kept(*chain_id)))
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

/// The nodes of the stack's chains, by genesis hash. Each answers
/// `chainSpec_v1_properties` with its chain's answers in order, the spec's
/// properties or an error, repeating its last once it has given the others,
/// and serves its chain's runtime.
/// A chain's runtime fails its first reads, as many as
/// `unreachable_runtimes` gives it.
struct Nodes {
	answers: HashMap<Vec<u8>, VecDeque<Result<Value, &'static str>>>,
	runtimes: HashMap<Vec<u8>, Node>,
	unreachable_runtimes: HashMap<Vec<u8>, usize>,
	/// How often the core read a chain's runtime, counted by the finalized
	/// head it asks for first.
	runtime_reads: usize,
}

impl Nodes {
	fn new(
		relay: Vec<Result<Value, &'static str>>,
		bulletin: Vec<Result<Value, &'static str>>,
	) -> Self {
		Self::serving([node_declaring(Some(RELAY_PREFIX)), Node::new(3, 5)], relay, bulletin)
	}

	/// `runtimes` serve the relay's runtime and the Bulletin's.
	fn serving(
		runtimes: [Node; 2],
		relay: Vec<Result<Value, &'static str>>,
		bulletin: Vec<Result<Value, &'static str>>,
	) -> Self {
		let [relay_runtime, bulletin_runtime] = runtimes;
		Self {
			answers: HashMap::from([
				(RELAY.to_vec(), relay.into()),
				(BULLETIN.to_vec(), bulletin.into()),
			]),
			runtimes: HashMap::from([
				(RELAY.to_vec(), relay_runtime),
				(BULLETIN.to_vec(), bulletin_runtime),
			]),
			unreachable_runtimes: HashMap::new(),
			runtime_reads: 0,
		}
	}

	fn runtime_unreachable(mut self, genesis_hash: [u8; 32], reads: usize) -> Self {
		self.unreachable_runtimes.insert(genesis_hash.to_vec(), reads);
		self
	}

	/// The frames the node of the chain with `genesis_hash` answers `request`
	/// with.
	fn respond(&mut self, genesis_hash: &[u8], request: &str) -> Vec<String> {
		let parsed: Value = serde_json::from_str(request).expect("a JSON-RPC request");
		let error = |message: &str| {
			let error = json!({ "code": -32000, "message": message });
			vec![json!({ "jsonrpc": "2.0", "id": parsed["id"], "error": error }).to_string()]
		};
		match parsed["method"].as_str() {
			Some("chainSpec_v1_properties") => {
				let answers = self.answers.get_mut(genesis_hash).expect("a stack chain");
				let answer = match answers.len() {
					1 => answers[0].clone(),
					_ => answers.pop_front().expect("every chain has an answer"),
				};
				match answer {
					Ok(properties) => vec![
						json!({ "jsonrpc": "2.0", "id": parsed["id"], "result": properties })
							.to_string(),
					],
					Err(message) => error(message),
				}
			},
			Some("chain_getFinalizedHead") => {
				self.runtime_reads += 1;
				let unreachable =
					self.unreachable_runtimes.entry(genesis_hash.to_vec()).or_default();
				if *unreachable > 0 {
					*unreachable -= 1;
					return error("the runtime cannot be read");
				}
				self.runtime(genesis_hash).respond(request)
			},
			_ => self.runtime(genesis_hash).respond(request),
		}
	}

	fn runtime(&mut self, genesis_hash: &[u8]) -> &mut Node {
		self.runtimes.get_mut(genesis_hash).expect("a stack chain")
	}

	/// A runtime over these nodes, and the nodes, to see what they were asked.
	fn serve(self) -> (ChainRuntime, Arc<Mutex<Self>>) {
		let nodes = Arc::new(Mutex::new(self));
		let answering = nodes.clone();
		let provider = ScriptedProvider::per_chain(move |genesis_hash, request| {
			answering.lock().unwrap().respond(genesis_hash, request)
		});
		(ChainRuntime::new(Arc::new(provider), Spawner::for_test()), nodes)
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

fn run(nodes: Nodes, db: &Db) -> Run {
	let timer = RecordingTimer::default();
	let (chain, nodes) = nodes.serve();
	let reads = ChainPropertyReads { chain, timer: timer.clone(), db: db.clone() };
	let host_told = Mutex::new(0);
	executor::block_on(reads.run(chains(), || *host_told.lock().unwrap() += 1));
	let tokens = executor::block_on(NativeToken::stored(db, &chains())).unwrap();
	let prefixes = executor::block_on(AddressPrefix::stored(db, &chains())).unwrap();
	let runtime_reads = nodes.lock().unwrap().runtime_reads;
	let host_told = host_told.into_inner().unwrap();
	Run { waits: timer.waits(), runtime_reads, tokens, prefixes, host_told }
}

/// Chains connect after the core starts, and a native host refuses a chain
/// until its own chain list has it, so a chain that cannot be read is asked
/// again, less often each time. The host is told once per token and prefix
/// kept, since the chain facts it takes change with each.
#[test]
fn a_chain_is_asked_again_until_it_answers_and_the_host_is_told_of_each_value() {
	let db = open_memory_core_db();
	let nodes = Nodes::new(vec![failed(), failed(), dot()], vec![dot()]);

	assert_eq!(
		run(nodes, &db),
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
/// ones that changed, since taking the chain facts again costs a chain
/// sync. A spec that no longer names a token drops the one kept for its
/// chain, so the host's own config applies again. A prefix kept for the
/// chain's cache key is not read again, because reading it downloads the
/// whole runtime metadata.
#[test]
fn the_host_is_told_only_of_tokens_that_changed_and_prefixes_are_read_once() {
	let db = open_memory_core_db();
	run(Nodes::new(vec![dot()], vec![dot()]), &db);

	assert_eq!(
		run(Nodes::new(vec![dot()], vec![Ok(json!({}))]), &db),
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
	let nodes = Nodes::new(vec![dot()], vec![dot()]).runtime_unreachable(BULLETIN, 2);

	assert_eq!(
		run(nodes, &db),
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
	let nodes = || {
		let runtimes = [node_declaring(None), node_declaring(Some(1 << 14))];
		Nodes::serving(runtimes, vec![dot()], vec![dot()])
	};
	run(nodes(), &db);

	assert_eq!(
		run(nodes(), &db),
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
	run(Nodes::new(vec![dot()], vec![dot()]), &db);
	executor::block_on(
		db.write(|tx| Ok(tx.execute("ALTER TABLE chain_properties RENAME TO gone", [])?)),
	)
	.expect("the table is renamed");
	let (chain, nodes) = Nodes::new(vec![dot()], vec![dot()]).serve();
	let reads = ChainPropertyReads { chain, timer: RecordingTimer::default(), db };

	executor::block_on(reads.run(chains(), || {}));

	assert_eq!(nodes.lock().unwrap().runtime_reads, 2);
}

/// A chain the host refuses, or whose runtime cannot be reached, must not
/// keep the host from learning the tokens and prefixes of the chains that
/// answer. While it is asked again it keeps the token read at an earlier
/// launch, since a chain's spec does not change while its cache key stays
/// the same.
#[test]
fn a_chain_that_cannot_be_read_keeps_its_token_and_holds_up_no_other() {
	let db = open_memory_core_db();
	let earlier = NativeToken::from_properties(&dot().expect("the properties of a chain"));
	executor::block_on(NativeToken::store(&db, &chains()[0], earlier)).unwrap();
	let nodes = Nodes::new(vec![failed()], vec![dot()]).runtime_unreachable(RELAY, usize::MAX);
	let (chain, _nodes) = nodes.serve();
	let reads = ChainPropertyReads { chain, timer: ManualTimer::default(), db: db.clone() };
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
