use core::pin::pin;
use std::{
	collections::{BTreeMap, HashMap, VecDeque},
	sync::Mutex,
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
	store::open_memory_core_db,
	time::{PendingTimer, RecordingTimer, within},
};

const RELAY: [u8; 32] = [0x91; 32];
const BULLETIN: [u8; 32] = [0x27; 32];

fn chain(role: &str, chain_id: &str, genesis: [u8; 32]) -> HostChain {
	HostChain {
		role: role.to_owned(),
		chain_id: chain_id.to_owned(),
		genesis_hash: genesis,
		rpc: Vec::new(),
		cache_key: "first".to_owned(),
	}
}

fn chains() -> Vec<HostChain> {
	vec![chain("Relay", "release-relay", RELAY), chain("Bulletin", "release-bulletin", BULLETIN)]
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

fn kept(chain_ids: &[&str]) -> BTreeMap<String, NativeToken> {
	let dot = || NativeToken { symbol: "DOT".to_owned(), decimals: 10 };
	chain_ids.iter().map(|chain_id| ((*chain_id).to_owned(), dot())).collect()
}

/// What each chain answers, by genesis hash, in order. A chain answers its
/// last answer again once it has given the others.
struct Specs {
	answers: Mutex<HashMap<H256, VecDeque<Result<Value, RuntimeFailure>>>>,
}

impl Specs {
	fn new(
		relay: Vec<Result<Value, RuntimeFailure>>,
		bulletin: Vec<Result<Value, RuntimeFailure>>,
	) -> Self {
		let answers = [(H256(RELAY), relay.into()), (H256(BULLETIN), bulletin.into())];
		Self { answers: Mutex::new(answers.into()) }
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

/// What a read did: how long it waited, what it kept, and how often it told
/// the host.
#[derive(Debug, PartialEq)]
struct Run {
	waits: Vec<Duration>,
	stored: BTreeMap<String, NativeToken>,
	host_told: usize,
}

fn run(specs: Specs, db: &Db) -> Run {
	let timer = RecordingTimer::default();
	let reads = NativeTokenReads { chain: specs, timer: timer.clone(), db: db.clone() };
	let host_told = Mutex::new(0);
	executor::block_on(reads.run(chains(), || *host_told.lock().unwrap() += 1));
	let stored = executor::block_on(chain_property::stored(db, &chains())).unwrap();
	Run { waits: timer.waits(), stored, host_told: host_told.into_inner().unwrap() }
}

/// Chains connect after the core starts, and a native host refuses a chain
/// until its own chain list has it, so a chain that cannot be reached or is
/// refused is asked again, less often each time. The host is told once per
/// token kept, since its chain config changes with each.
#[test]
fn a_chain_is_asked_again_until_it_answers_and_the_host_is_told_of_each_token() {
	let db = open_memory_core_db();
	let specs = Specs::new(vec![unreachable(), refused(), Ok(dot())], vec![Ok(dot())]);

	assert_eq!(
		run(specs, &db),
		Run {
			waits: vec![FIRST_RETRY, FIRST_RETRY * 2],
			stored: kept(&["release-bulletin", "release-relay"]),
			host_told: 2,
		}
	);
}

/// Every launch reads the tokens again, and the host is told only of the
/// ones that changed, since taking the chain config again costs a chain
/// sync. A spec that no longer names a token drops the one kept for its
/// chain, so the host's own config applies again.
#[test]
fn the_host_is_told_only_of_tokens_that_changed() {
	let db = open_memory_core_db();
	run(Specs::new(vec![Ok(dot())], vec![Ok(dot())]), &db);

	assert_eq!(
		run(Specs::new(vec![Ok(dot())], vec![Ok(json!({}))]), &db),
		Run { waits: Vec::new(), stored: kept(&["release-relay"]), host_told: 1 }
	);
}

/// A chain the host refuses, such as one it keeps no entry for, must not
/// keep the host from learning the tokens of the chains that answer. While
/// it is asked again it keeps the token read at an earlier launch, since a
/// chain's spec does not change while its genesis hash stays the same.
#[test]
fn a_chain_that_cannot_be_read_keeps_its_token_and_holds_up_no_other() {
	let db = open_memory_core_db();
	run(Specs::new(vec![Ok(dot())], vec![Ok(json!({}))]), &db);
	let specs = Specs::new(vec![refused()], vec![Ok(dot())]);
	let reads = NativeTokenReads { chain: specs, timer: PendingTimer, db: db.clone() };
	let (tell, mut told) = mpsc::unbounded();
	let run = pin!(reads.run(chains(), move || tell.unbounded_send(()).unwrap()));

	let first_told = executor::block_on(within(Duration::from_secs(10), select(run, told.next())));

	assert!(
		matches!(first_told, Some(Either::Right((Some(()), _)))),
		"the relay's endless retry must not hold up the Bulletin's token"
	);
	assert_eq!(
		executor::block_on(chain_property::stored(&db, &chains())).unwrap(),
		kept(&["release-bulletin", "release-relay"])
	);
}
