use core::pin::pin;
use std::{
	collections::{BTreeMap, HashMap, VecDeque},
	sync::{Arc, Mutex},
};

use futures::{
	StreamExt,
	channel::mpsc,
	executor,
	future::{Either, select},
};
use serde_json::{Value, json};

use super::*;
use crate::{
	Spawner,
	stack::{chain_property::ChainProperty, fixtures},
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

fn kept(chain_ids: &[&str]) -> BTreeMap<String, NativeToken> {
	let token = || {
		let properties = dot().expect("the properties of a chain that answers");
		NativeToken::from_properties(&properties).expect("a token")
	};
	chain_ids.iter().map(|chain_id| ((*chain_id).to_owned(), token())).collect()
}

/// The stack's chains, whose nodes answer `chainSpec_v1_properties` with
/// each chain's answers in order: the spec's properties, or an error. A
/// chain repeats its last answer once it has given the others.
fn nodes(
	relay: Vec<Result<Value, &'static str>>,
	bulletin: Vec<Result<Value, &'static str>>,
) -> ChainRuntime {
	let answers = Mutex::new(HashMap::from([
		(RELAY.to_vec(), VecDeque::from(relay)),
		(BULLETIN.to_vec(), VecDeque::from(bulletin)),
	]));
	let provider = ScriptedProvider::per_chain(move |genesis_hash, request| {
		let request: Value = serde_json::from_str(request).expect("a JSON-RPC request");
		if request["method"] != "chainSpec_v1_properties" {
			return vec![
				json!({ "jsonrpc": "2.0", "id": request["id"], "result": null }).to_string(),
			];
		}
		let mut answers = answers.lock().unwrap();
		let answers = answers.get_mut(genesis_hash).expect("a stack chain");
		let answer = match answers.len() {
			1 => answers[0].clone(),
			_ => answers.pop_front().expect("every chain has an answer"),
		};
		let reply = match answer {
			Ok(properties) => {
				json!({ "jsonrpc": "2.0", "id": request["id"], "result": properties })
			},
			Err(message) => json!({
				"jsonrpc": "2.0",
				"id": request["id"],
				"error": { "code": -32000, "message": message },
			}),
		};
		vec![reply.to_string()]
	});
	ChainRuntime::new(Arc::new(provider), Spawner::for_test())
}

/// What a read did: how long it waited, what it kept, and how often it told
/// the host.
#[derive(Debug, PartialEq)]
struct Run {
	waits: Vec<Duration>,
	tokens: BTreeMap<String, NativeToken>,
	host_told: usize,
}

fn run(chain: ChainRuntime, db: &Db) -> Run {
	let timer = RecordingTimer::default();
	let reads = ChainPropertyReads { chain, timer: timer.clone(), db: db.clone() };
	let host_told = Mutex::new(0);
	executor::block_on(reads.run(chains(), || *host_told.lock().unwrap() += 1));
	let tokens = executor::block_on(NativeToken::stored(db, &chains())).unwrap();
	Run { waits: timer.waits(), tokens, host_told: host_told.into_inner().unwrap() }
}

/// Chains connect after the core starts, and a native host refuses a chain
/// until its own chain list has it, so a chain that cannot be read is asked
/// again, less often each time. The host is told once per token kept, since
/// the chain facts it takes change with each.
#[test]
fn a_chain_is_asked_again_until_it_answers_and_the_host_is_told_of_each_token() {
	let db = open_memory_core_db();
	let chain = nodes(vec![failed(), failed(), dot()], vec![dot()]);

	assert_eq!(
		run(chain, &db),
		Run {
			waits: vec![FIRST_RETRY, FIRST_RETRY * 2],
			tokens: kept(&["release-bulletin", "release-relay"]),
			host_told: 2,
		}
	);
}

/// Every launch reads the tokens again, and the host is told only of the
/// ones that changed, since taking the chain facts again costs a chain
/// sync. A spec that no longer names a token drops the one kept for its
/// chain, so the host's own config applies again.
#[test]
fn the_host_is_told_only_of_tokens_that_changed() {
	let db = open_memory_core_db();
	run(nodes(vec![dot()], vec![dot()]), &db);

	assert_eq!(
		run(nodes(vec![dot()], vec![Ok(json!({}))]), &db),
		Run { waits: Vec::new(), tokens: kept(&["release-relay"]), host_told: 1 }
	);
}

/// A chain the host refuses, such as one it keeps no entry for, must not
/// keep the host from learning the tokens of the chains that answer. While
/// it is asked again it keeps the token read at an earlier launch, since a
/// chain's spec does not change while its cache key stays the same.
#[test]
fn a_chain_that_cannot_be_read_keeps_its_token_and_holds_up_no_other() {
	let db = open_memory_core_db();
	run(nodes(vec![dot()], vec![Ok(json!({}))]), &db);
	let reads = ChainPropertyReads {
		chain: nodes(vec![failed()], vec![dot()]),
		timer: ManualTimer::default(),
		db: db.clone(),
	};
	let (tell, mut told) = mpsc::unbounded();
	let run = pin!(reads.run(chains(), move || tell.unbounded_send(()).unwrap()));

	let first_told = executor::block_on(within(Duration::from_secs(10), select(run, told.next())));

	assert!(
		matches!(first_told, Some(Either::Right((Some(()), _)))),
		"the relay's endless retry must not hold up the Bulletin's token"
	);
	assert_eq!(
		executor::block_on(NativeToken::stored(&db, &chains())).unwrap(),
		kept(&["release-bulletin", "release-relay"])
	);
}
