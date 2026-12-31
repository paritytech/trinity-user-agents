//! Service tests against the scripted node, which serves the Bulletin fixture.

use std::sync::Arc;

use futures::executor::block_on;
use subxt::{
	dynamic::{Value, tx},
	utils::H256,
};

use super::ExtrinsicService;
use crate::{
	chain::{
		BlockBackend, ChainHeads, ExtrinsicBuildError, HashAndNumber, MortalExtrinsic, Node,
		WatchedHead, method_count, serve,
	},
	host_internal::extrinsic::{Sr25519Signer, tests::split_v4},
	test_support::{ScriptedProvider, notification_sender, wait_until},
};

const GENESIS: H256 = H256([0xab; 32]);
const FINALIZED: u64 = 5;

fn service_over(node: Node) -> (ExtrinsicService, Arc<ScriptedProvider>) {
	let (_node, provider, chain) = serve(node);
	let service = ExtrinsicService::over_chain(chain.clone());
	(service, provider)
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
		.with_origin(signer);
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
	let (service, _) = service_over(Node::new(FINALIZED, 8));

	let built = build_remark(&service, &test_signer(), Some(0)).unwrap();

	assert_eq!(built.mortality.birth().number, FINALIZED);
	assert_eq!(built.mortality.period(), 64);
}

/// A signed build takes the pool's next index, so it does not reuse the
/// nonce of a transaction still waiting in the pool.
#[test]
fn a_signed_build_takes_the_pool_nonce() {
	let mut node = Node::new(FINALIZED, 8);
	node.account_next_index = 9;
	let (service, _) = service_over(node);

	let built = build_remark(&service, &test_signer(), None).unwrap();

	assert_eq!(bulletin_nonce(&built), 9);
}

#[test]
fn a_caller_nonce_skips_the_pool_read() {
	let mut node = Node::new(FINALIZED, 8);
	node.account_next_index = 9;
	let (service, provider) = service_over(node);

	let built = build_remark(&service, &test_signer(), Some(3)).unwrap();

	assert_eq!(bulletin_nonce(&built), 3);
	assert_eq!(method_count(&provider, "system_accountNextIndex"), 0);
}

/// Each build is born at the finalized head the follow hub reports then, so
/// a retry never reuses a birth block that has aged.
#[test]
fn every_build_is_born_at_the_newest_finalized_head() {
	let (node, provider, chain) = serve(Node::new(FINALIZED, 8));
	let service = ExtrinsicService::over_chain(chain.clone());
	let signer = test_signer();

	let first = build_remark(&service, &signer, Some(0)).unwrap();
	for frame in node.lock().unwrap().head_frames(WatchedHead::Finalized, FINALIZED + 1) {
		notification_sender(&provider).unbounded_send(frame).unwrap();
	}
	let finalized = || block_on(chain.finalized_block(GENESIS)).unwrap().number;
	wait_until(|| finalized() == FINALIZED + 1, "the hub reports the new finalized head");
	let second = build_remark(&service, &signer, Some(0)).unwrap();

	let births = [first, second].map(|built| built.mortality.birth().number);
	assert_eq!(births, [FINALIZED, FINALIZED + 1]);
	assert_eq!(method_count(&provider, "chain_getFinalizedHead"), 0);
}

/// A cached runtime fixes the birth of every build on its chain, so a batch
/// built from it shares one era wherever the finalized head moves meanwhile.
#[test]
fn builds_on_a_cached_runtime_are_born_at_its_block() {
	let (_node, _provider, chain) = serve(Node::new(FINALIZED, 8));
	let service = ExtrinsicService::over_chain(chain.clone());
	let hash = block_on(chain.block_hash(GENESIS, 2)).unwrap().unwrap();
	let block = HashAndNumber { hash, number: 2 };

	let cached = block_on(service.cache_runtime_at(GENESIS, block)).unwrap();
	let built = build_remark(&cached, &test_signer(), Some(0)).unwrap();

	assert_eq!(built.mortality.birth(), block);
}
