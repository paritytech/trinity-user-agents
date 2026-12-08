//! Service tests against the scripted node, which serves the Bulletin fixture.

use std::sync::{
	Arc, Mutex,
	atomic::{AtomicUsize, Ordering},
};

use futures::{StreamExt, executor::block_on};
use serde_json::json;
use subxt::{
	dynamic::{Value, tx},
	utils::H256,
};
use truapi::latest::GenericError;

use super::ExtrinsicService;
use crate::{
	chain::{
		BlockBackend, ChainHeads, ExtrinsicBuildError, ExtrinsicVersion, HashAndNumber,
		MortalExtrinsic, Node, TxSubmitter, WatchEvent, announce, finalized_event, method_count,
		serve,
	},
	chain_runtime::{ChainRuntime, RuntimeFailureKind},
	host_internal::extrinsic::{Sr25519Signer, tests::split_v4},
	platform::{ChainExtensionVersion, ExtensionVersionMap, ExtrinsicVersionHost},
	test_support::{ScriptedProvider, rpc_refusal, wait_until},
};

const GENESIS: H256 = H256([0xab; 32]);
const FINALIZED: u64 = 5;

/// Answers the host map it was given, or fails, and counts the reads.
struct CountingHost {
	answer: Result<ExtensionVersionMap, GenericError>,
	reads: AtomicUsize,
}

impl CountingHost {
	fn answering(answer: Result<ExtensionVersionMap, GenericError>) -> Arc<Self> {
		Arc::new(Self { answer, reads: AtomicUsize::new(0) })
	}

	fn reads(&self) -> usize {
		self.reads.load(Ordering::SeqCst)
	}
}

#[async_trait::async_trait]
impl ExtrinsicVersionHost for CountingHost {
	async fn transaction_extension_versions(&self) -> Result<ExtensionVersionMap, GenericError> {
		self.reads.fetch_add(1, Ordering::SeqCst);
		self.answer.clone()
	}
}

fn service_over(node: Node, host: Arc<CountingHost>) -> (ExtrinsicService, Arc<ScriptedProvider>) {
	let (_node, provider, chain) = serve(node);
	let service = ExtrinsicService::over_chain(chain.clone(), host);
	(service, provider)
}

fn no_v5_chains() -> Arc<CountingHost> {
	CountingHost::answering(Ok(ExtensionVersionMap::default()))
}

fn test_signer() -> Sr25519Signer {
	let keypair = schnorrkel::MiniSecretKey::from_bytes(&[3; 32])
		.unwrap()
		.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
	Sr25519Signer::from_keypair(&keypair)
}

fn build_remark(
	service: &ExtrinsicService,
	signer: &Sr25519Signer,
	nonce: Option<u64>,
) -> Result<MortalExtrinsic, ExtrinsicBuildError> {
	let mut builder = service
		.build_mortal_extrinsic(GENESIS)
		.with_call(tx("System", "remark", vec![Value::from_bytes([1, 2, 3])]))
		.with_signer(signer);
	if let Some(nonce) = nonce {
		builder = builder.with_nonce(nonce);
	}
	block_on(builder.build())
}

/// The nonce `CheckNonce` carries in a Bulletin V4 extrinsic: right after
/// the two era bytes, compact encoded.
fn bulletin_nonce(extrinsic: &MortalExtrinsic) -> u8 {
	let (_, _, values_and_call) = split_v4(extrinsic.extrinsic.bytes());
	values_and_call[2] >> 2
}

/// The engine judges expiry from the birth it is handed, so the birth must
/// be the finalized head the era was signed against.
#[test]
fn an_extrinsic_is_born_at_the_finalized_head_for_64_blocks() {
	let (service, _) = service_over(Node::new(FINALIZED, 8), no_v5_chains());

	let built = build_remark(&service, &test_signer(), Some(0)).unwrap();

	assert_eq!(built.mortality.birth().number, FINALIZED);
	assert_eq!(built.mortality.period(), 64);
}

/// A signed build takes the signer's next nonce on the chain.
#[test]
fn a_signed_build_takes_the_chains_next_nonce() {
	let mut node = Node::new(FINALIZED, 8);
	node.account_next_index = 9;
	let (service, _) = service_over(node, no_v5_chains());

	let built = build_remark(&service, &test_signer(), None).unwrap();

	assert_eq!(bulletin_nonce(&built), 9);
}

#[test]
fn a_caller_nonce_skips_the_nonce_read() {
	let mut node = Node::new(FINALIZED, 8);
	node.account_next_index = 9;
	let (service, provider) = service_over(node, no_v5_chains());

	let built = build_remark(&service, &test_signer(), Some(3)).unwrap();

	assert_eq!(bulletin_nonce(&built), 3);
	assert_eq!(method_count(&provider, "AccountNonceApi_account_nonce"), 0);
}

/// The host is asked once; its answer holds for the life of the service.
#[test]
fn the_host_map_is_read_once() {
	let host = no_v5_chains();
	let (service, _) = service_over(Node::new(FINALIZED, 8), host.clone());
	let signer = test_signer();

	build_remark(&service, &signer, Some(0)).unwrap();
	build_remark(&service, &signer, Some(0)).unwrap();

	assert_eq!(host.reads(), 1);
}

/// A failed read is not an empty map: the build fails, and the next build
/// asks the host again.
#[test]
fn a_failed_host_map_read_fails_the_build_and_is_not_kept() {
	let failure = GenericError { reason: "remote config unavailable".to_string() };
	let host = CountingHost::answering(Err(failure));
	let (service, _) = service_over(Node::new(FINALIZED, 8), host.clone());
	let signer = test_signer();

	let first = build_remark(&service, &signer, Some(0));
	let second = build_remark(&service, &signer, Some(0));

	std::assert_matches!(
		first, Err(ExtrinsicBuildError::HostVersions(reason)) if reason == "remote config unavailable"
	);
	assert!(second.is_err());
	assert_eq!(host.reads(), 2);
}

/// A signed build on a chain the host lists as V5 falls back to V4 when
/// that pipeline cannot carry a signature, as the native hosts do. Bulletin's
/// pipeline has no `VerifyMultiSignature`.
#[test]
fn a_signed_build_falls_back_to_v4_where_the_pipeline_cannot_sign() {
	let map = ExtensionVersionMap {
		chains: vec![ChainExtensionVersion { genesis_hash: GENESIS.0, extension_version: 0 }],
	};
	let (service, _) = service_over(Node::new(FINALIZED, 8), CountingHost::answering(Ok(map)));

	let built = build_remark(&service, &test_signer(), Some(0)).unwrap();

	assert_eq!(bulletin_nonce(&built), 0);
}

/// A build that pins its version never needs the host's map, so a host that
/// cannot answer does not stop it.
#[test]
fn a_pinned_build_does_not_read_the_host_map() {
	let failure = GenericError { reason: "remote config unavailable".to_string() };
	let host = CountingHost::answering(Err(failure));
	let (service, _) = service_over(Node::new(FINALIZED, 8), host.clone());
	let signer = test_signer();
	let v4 = ExtrinsicVersion::V4;

	let builder = service
		.build_mortal_extrinsic(GENESIS)
		.with_call(tx("System", "remark", vec![Value::from_bytes([1, 2, 3])]))
		.with_signer(&signer)
		.with_nonce(0)
		.with_extrinsic_version(v4);
	let built = block_on(builder.build());

	assert!(built.is_ok());
	assert_eq!(host.reads(), 0);
}

/// Each build is born at the finalized head of its own moment, so a retry
/// never reuses a birth block that has aged.
#[test]
fn every_build_reads_a_fresh_birth() {
	let (node, provider, chain) = serve(Node::new(FINALIZED, 8));
	let service = ExtrinsicService::over_chain(chain.clone(), no_v5_chains());
	let signer = test_signer();

	let first = build_remark(&service, &signer, Some(0)).unwrap();
	finalize(&node, &provider, &chain, FINALIZED + 1);
	let second = build_remark(&service, &signer, Some(0)).unwrap();

	let births = [first, second].map(|built| built.mortality.birth().number);
	assert_eq!(births, [FINALIZED, FINALIZED + 1]);
}

/// The node finalizes the block at `number`, and the chain's hub has heard.
fn finalize(node: &Mutex<Node>, provider: &ScriptedProvider, chain: &ChainRuntime, number: u64) {
	announce(node, provider, finalized_event(node, number));
	wait_until(
		|| block_on(chain.finalized_block(GENESIS)).is_ok_and(|head| head.number == number),
		"the hub reports the finalized block",
	);
}

/// A chain whose every account is at nonce 9 on the chain, and a service
/// that builds on it.
fn chain_at_nonce_nine(
	change: impl FnOnce(&mut Node),
) -> (Arc<Mutex<Node>>, Arc<ScriptedProvider>, ChainRuntime, ExtrinsicService) {
	let mut node = Node::new(FINALIZED, 9);
	node.account_next_index = 9;
	change(&mut node);
	let (node, provider, chain) = serve(node);
	let service = ExtrinsicService::over_chain(chain.clone(), no_v5_chains());
	(node, provider, chain, service)
}

/// The nonce the next signed build takes.
fn next_built_nonce(service: &ExtrinsicService) -> u8 {
	bulletin_nonce(&build_remark(service, &test_signer(), None).unwrap())
}

/// Submits `built` and returns its watch events, which end with the terminal
/// one the node scripted.
fn submit(chain: &ChainRuntime, built: &MortalExtrinsic) -> Vec<WatchEvent> {
	let events = block_on(chain.submit_and_watch(GENESIS, &built.extrinsic)).unwrap();
	block_on(events.collect())
}

/// The chain's own nonce does not move until a block includes the first
/// extrinsic, so the second build counts the first.
#[test]
fn back_to_back_submissions_take_consecutive_nonces() {
	let (_node, _provider, chain, service) = chain_at_nonce_nine(|_| {});
	let signer = test_signer();

	let first = build_remark(&service, &signer, None).unwrap();
	let _first_watch = block_on(chain.submit_and_watch(GENESIS, &first.extrinsic)).unwrap();
	let second = build_remark(&service, &signer, None).unwrap();
	let _second_watch = block_on(chain.submit_and_watch(GENESIS, &second.extrinsic)).unwrap();

	assert_eq!([bulletin_nonce(&first), bulletin_nonce(&second)], [9, 10]);
	assert_eq!(next_built_nonce(&service), 11);
}

/// A caller that stops watching leaves its extrinsic in the node's pool.
#[test]
fn a_submission_whose_watch_was_dropped_keeps_its_nonce() {
	let (_node, _provider, chain, service) = chain_at_nonce_nine(|_| {});

	let built = build_remark(&service, &test_signer(), None).unwrap();
	drop(block_on(chain.submit_and_watch(GENESIS, &built.extrinsic)).unwrap());

	assert_eq!(next_built_nonce(&service), 10);
}

#[test]
fn a_build_that_is_never_submitted_does_not_take_its_nonce() {
	let (_node, _provider, _chain, service) = chain_at_nonce_nine(|_| {});

	assert_eq!([next_built_nonce(&service), next_built_nonce(&service)], [9, 9]);
}

#[test]
fn an_extrinsic_the_node_calls_invalid_or_drops_frees_its_nonce() {
	for verdict in ["invalid", "dropped"] {
		let (_node, _provider, chain, service) = chain_at_nonce_nine(|node| {
			node.watch_events = vec![json!({"event": verdict, "error": "scripted"})];
		});

		let built = build_remark(&service, &test_signer(), None).unwrap();
		let events = submit(&chain, &built);

		assert_eq!(events.len(), 1, "{verdict}: {events:?}");
		assert_eq!(next_built_nonce(&service), 9, "{verdict}");
	}
}

/// A watch that failed says nothing of the pool, so the extrinsic no longer
/// holds its nonce. It is still known: sent again, it holds the nonce again.
#[test]
fn an_extrinsic_whose_watch_failed_holds_its_nonce_only_once_sent_again() {
	let (node, _provider, chain, service) = chain_at_nonce_nine(|node| {
		node.watch_events = vec![json!({"event": "error", "error": "scripted"})];
	});

	let built = build_remark(&service, &test_signer(), None).unwrap();
	let events = submit(&chain, &built);
	let after_failed_watch = next_built_nonce(&service);
	node.lock().unwrap().watch_events = Vec::new();
	let _watch = block_on(chain.submit_and_watch(GENESIS, &built.extrinsic)).unwrap();

	assert_eq!(events, vec![WatchEvent::Error("scripted".into())]);
	assert_eq!([after_failed_watch, next_built_nonce(&service)], [9, 10]);
}

/// A watch that ends with its extrinsic finalized leaves the nonce held until
/// the chain's own nonce counts it, which the hub may read a block behind.
#[test]
fn an_extrinsic_whose_watch_ended_in_a_finalized_block_keeps_its_nonce() {
	let mut included = H256::zero();
	let (_node, _provider, chain, service) = chain_at_nonce_nine(|node| {
		included = node.block(9).hash;
		let finalized: Vec<H256> =
			(FINALIZED + 1..=9).map(|number| node.block(number).hash).collect();
		node.follow_events = vec![json!({
			"event": "finalized", "finalizedBlockHashes": finalized, "prunedBlockHashes": []
		})];
		node.watch_events =
			vec![json!({"event": "finalized", "block": {"hash": included, "index": "0"}})];
	});

	let built = build_remark(&service, &test_signer(), None).unwrap();
	let events = submit(&chain, &built);

	assert_eq!(events, vec![WatchEvent::InFinalizedBlock(included)]);
	assert_eq!(next_built_nonce(&service), 10);
}

#[test]
fn a_submission_the_node_answers_with_a_rejection_frees_its_nonce() {
	let (_node, _provider, chain, service) = chain_at_nonce_nine(|node| {
		node.rejects_submissions = true;
	});

	let built = build_remark(&service, &test_signer(), None).unwrap();
	let rejected = block_on(chain.submit_and_watch(GENESIS, &built.extrinsic)).err().unwrap();

	assert_eq!(rejected.kind(), RuntimeFailureKind::HostFailure);
	assert_eq!(next_built_nonce(&service), 9);
}

/// Nothing says whether the node took an extrinsic whose submit failed on
/// the transport, so it holds no nonce until it is sent again, and only an
/// answer from the node forgets it.
#[test]
fn a_submission_that_failed_on_the_transport_holds_its_nonce_only_once_sent_again() {
	let (_node, _provider, chain, service) = chain_at_nonce_nine(|_| {});
	let built = build_remark(&service, &test_signer(), None).unwrap();
	let hash = built.extrinsic.hash();
	let closed = subxt_rpcs::Error::Client("the socket closed".into());
	let refused = rpc_refusal(None);

	chain.note_submitted(GENESIS, hash);
	chain.note_submit_failed(GENESIS, hash, &closed);
	let after_transport_failure = next_built_nonce(&service);
	chain.note_submitted(GENESIS, hash);
	let sent_again = next_built_nonce(&service);
	chain.note_submit_failed(GENESIS, hash, &refused);
	chain.note_submitted(GENESIS, hash);
	let after_refusal = next_built_nonce(&service);

	assert_eq!([after_transport_failure, sent_again, after_refusal], [9, 10, 9]);
}

/// The same bytes sent again, as after a lost watch, hold one nonce, and
/// one verdict from the node frees it.
#[test]
fn submitting_the_same_extrinsic_again_holds_one_nonce() {
	let (node, _provider, chain, service) = chain_at_nonce_nine(|_| {});
	let built = build_remark(&service, &test_signer(), None).unwrap();

	let _first_watch = block_on(chain.submit_and_watch(GENESIS, &built.extrinsic)).unwrap();
	let _second_watch = block_on(chain.submit_and_watch(GENESIS, &built.extrinsic)).unwrap();
	let while_live = next_built_nonce(&service);
	node.lock().unwrap().watch_events = vec![json!({"event": "invalid", "error": "scripted"})];
	submit(&chain, &built);

	assert_eq!([while_live, next_built_nonce(&service)], [10, 9]);
}

/// An extrinsic no block can include any more no longer holds its nonce.
#[test]
fn a_submitted_extrinsic_is_forgotten_once_its_era_has_died() {
	let (node, provider, chain, service) = chain_at_nonce_nine(|_| {});
	let signer = test_signer();
	let builder = service
		.build_mortal_extrinsic(GENESIS)
		.with_call(tx("System", "remark", vec![Value::from_bytes([1, 2, 3])]))
		.with_signer(&signer)
		.with_mortality_period(4);
	let built = block_on(builder.build()).unwrap();
	let death = built.mortality.death();
	let _watch = block_on(chain.submit_and_watch(GENESIS, &built.extrinsic)).unwrap();

	finalize(&node, &provider, &chain, death - 1);
	let before_death = next_built_nonce(&service);
	finalize(&node, &provider, &chain, death);
	let at_death = next_built_nonce(&service);

	assert_eq!([before_death, at_death], [10, 9]);
}

/// A nonce the caller chose is the caller's to track.
#[test]
fn a_pinned_nonce_is_never_recorded() {
	let (_node, _provider, chain, service) = chain_at_nonce_nine(|_| {});

	let pinned = build_remark(&service, &test_signer(), Some(9)).unwrap();
	let _watch = block_on(chain.submit_and_watch(GENESIS, &pinned.extrinsic)).unwrap();

	assert_eq!(next_built_nonce(&service), 9);
}

/// A cached runtime fixes the birth of every build on its chain, so a batch
/// built from it shares one era wherever the finalized head moves meanwhile.
#[test]
fn builds_on_a_cached_runtime_are_born_at_its_block() {
	let (_node, _provider, chain) = serve(Node::new(FINALIZED, 8));
	let service = ExtrinsicService::over_chain(chain.clone(), no_v5_chains());
	let hash = block_on(chain.block_hash(GENESIS, 2)).unwrap().unwrap();
	let block = HashAndNumber { hash, number: 2 };

	let cached = block_on(service.cache_runtime_at(GENESIS, block)).unwrap();
	let built = build_remark(&cached, &test_signer(), Some(0)).unwrap();

	assert_eq!(built.mortality.birth(), block);
}
