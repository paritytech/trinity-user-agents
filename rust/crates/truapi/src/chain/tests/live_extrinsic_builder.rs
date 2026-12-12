//! Extrinsics the builder makes for each migrated path, dry-run against the
//! live nodes of a Trinity stack. Ignored by default; run with
//! `cargo test -p truapi --lib chain::tests::live_extrinsic_builder -- --ignored --nocapture`.
//!
//! `LIVE_STACK` names the stack among the repository's `stacks/`, for
//! instance `previewnet` or `pcf-devnet`; paseo-next-v2 when unset. The tests
//! reach each chain through the first RPC node the stack lists.
//!
//! No personhood keys are needed. Each authorizer carries a proof the
//! runtime cannot verify, so the expected answer is a validity verdict, most
//! likely invalid. What these check is that the live runtime decodes the
//! bytes and judges them: an extrinsic it cannot decode fails the dry run
//! itself.

use subxt::{tx::ValidationResult, utils::H256};
use trinity_stack::Document;

use super::live_chain;
use crate::{
	chain::{EncodedExtrinsic, ExtrinsicService, TxValidator},
	chain_runtime::ChainRuntime,
	host_internal::{bulletin::build_signed_store_transaction, extrinsic::Sr25519Signer},
	host_logic::dotns_gateway::{AsDotnsGatewayExtension, Link, RegisterNameCallArgs},
	runtime::statement_allowance::{
		AsPgasExtension, AsResourcesExtension, PersonhoodSigner, RingProof,
		StatementAllowanceError,
		collection::PersonhoodCollection,
		extrinsic::{ClaimPgasCallArgs, SetStatementStoreAccountCallArgs},
		ring::RingParams,
	},
};

/// A chain of the stack under test.
struct LiveChain {
	runtime: ChainRuntime,
	genesis: H256,
}

/// A ring proof of the right length that no ring verifies.
const UNVERIFIABLE_PROOF: [u8; 785] = [0xEE; 785];

/// The chain with `role` in the stack `LIVE_STACK` names.
fn live_stack_chain(role: &str) -> LiveChain {
	let stack: String = std::env::var("LIVE_STACK").unwrap_or_else(|_| "paseo-next-v2".into());
	let path = format!("{}/../../../stacks/{stack}.json", env!("CARGO_MANIFEST_DIR"));
	let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("reading {path}: {error}"));
	let document = Document::parse(&bytes).expect("a stack descriptor");
	let chain = document
		.descriptor()
		.chain(role)
		.unwrap_or_else(|| panic!("{stack} has no {role} chain"));
	let genesis = H256(chain.genesis());
	LiveChain { runtime: live_chain(&chain.rpc[0], genesis), genesis }
}

/// Answers every proof with [`UNVERIFIABLE_PROOF`], so no personhood keys are
/// needed; the runtime rejects the proof, which still shows it decoded it.
struct UnverifiableProofs;

impl PersonhoodSigner for UnverifiableProofs {
	fn member(
		&self,
		_collection: PersonhoodCollection,
	) -> Result<[u8; 32], StatementAllowanceError> {
		Ok([0; 32])
	}

	fn alias(
		&self,
		_collection: PersonhoodCollection,
		_context: &[u8],
	) -> Result<[u8; 32], StatementAllowanceError> {
		Ok([0; 32])
	}

	fn prove(
		&self,
		_ring: &RingParams,
		_context: &[u8],
		_message: &[u8],
	) -> Result<Vec<u8>, StatementAllowanceError> {
		Ok(UNVERIFIABLE_PROOF.to_vec())
	}

	fn prove_multi_context(
		&self,
		_ring: &RingParams,
		_contexts: &[[u8; 32]],
		_message: &[u8],
	) -> Result<Vec<u8>, StatementAllowanceError> {
		Ok(UNVERIFIABLE_PROOF.to_vec())
	}
}

fn lite_people_ring() -> RingParams {
	RingParams {
		collection: PersonhoodCollection::LitePeople,
		members: Vec::new(),
		exponent: 9,
		ring_index: 0,
		block_hash: String::new(),
	}
}

/// Dry-runs `extrinsic` at the best block and returns the runtime's verdict.
/// Panics when the runtime cannot judge it, which is what a malformed
/// extrinsic does.
async fn dry_run(chain: &LiveChain, extrinsic: Vec<u8>) -> ValidationResult {
	let verdict = chain
		.runtime
		.validate(chain.genesis, &EncodedExtrinsic::new(extrinsic))
		.await
		.expect("the live runtime decodes and judges the extrinsic");
	println!("verdict: {verdict:?}");
	verdict
}

#[tokio::test]
#[ignore = "needs network access to the live People chain"]
async fn a_statement_store_registration_is_judged_by_people() {
	let people = live_stack_chain("People");
	let extrinsics = ExtrinsicService::over_chain(people.runtime.clone());
	let ring = lite_people_ring();
	let proof =
		RingProof { signer: &UnverifiableProofs, ring: &ring, context: [0; 32], revision: 0 };
	let call = SetStatementStoreAccountCallArgs { period: 1, seq: 0, target_account: [0x22; 32] };

	let authorizer = AsResourcesExtension::statement_store_allowance(proof);
	let built = extrinsics
		.build_mortal_extrinsic(people.genesis)
		.with_call_args("Resources", "set_statement_store_account", call)
		.with_origin(&authorizer)
		.build()
		.await
		.expect("build");

	dry_run(&people, built.extrinsic.bytes().to_vec()).await;
}

#[tokio::test]
#[ignore = "needs network access to the live Asset Hub"]
async fn a_pgas_claim_is_judged_by_asset_hub() {
	let asset_hub = live_stack_chain("AssetHub");
	let extrinsics = ExtrinsicService::over_chain(asset_hub.runtime.clone());
	let ring = lite_people_ring();
	let proof =
		RingProof { signer: &UnverifiableProofs, ring: &ring, context: [0; 32], revision: 0 };
	let call = ClaimPgasCallArgs { slot_index: 0, target: [0x22; 32] };

	let authorizer = AsPgasExtension::new(proof, 1);
	let built = extrinsics
		.build_mortal_extrinsic(asset_hub.genesis)
		.with_call_args("Pgas", "claim_pgas", call)
		.with_origin(&authorizer)
		.build()
		.await
		.expect("build");

	dry_run(&asset_hub, built.extrinsic.bytes().to_vec()).await;
}

#[tokio::test]
#[ignore = "needs network access to the live Asset Hub"]
async fn a_dotns_registration_is_judged_by_asset_hub() {
	let asset_hub = live_stack_chain("AssetHub");
	let extrinsics = ExtrinsicService::over_chain(asset_hub.runtime.clone());
	let keypair = schnorrkel::MiniSecretKey::from_bytes(&[0x09; 32])
		.expect("a mini secret")
		.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
	let who = Sr25519Signer::from_keypair(&keypair);
	let authorizer = AsDotnsGatewayExtension {
		ring_proof: UNVERIFIABLE_PROOF.to_vec(),
		ring_index: 0,
		revision: 0,
		who: &who,
	};
	let call = RegisterNameCallArgs {
		who: [0x22; 32],
		label: b"livebuildercheck".to_vec(),
		link: Link::None([0x04; 65]),
	};

	let built = extrinsics
		.build_mortal_extrinsic(asset_hub.genesis)
		.with_call_args("DotnsGateway", "register_name", call)
		.with_origin(&authorizer)
		.build()
		.await
		.expect("build");

	dry_run(&asset_hub, built.extrinsic.bytes().to_vec()).await;
}

#[tokio::test]
#[ignore = "needs network access to the live Bulletin chain"]
async fn a_signed_store_is_judged_by_bulletin() {
	let bulletin = live_stack_chain("Bulletin");
	let extrinsics = ExtrinsicService::over_chain(bulletin.runtime.clone());
	let signer = Sr25519Signer::from_secret_bytes(&[0x07; 64]).expect("a signer");

	let built = build_signed_store_transaction(&extrinsics, bulletin.genesis, &signer, b"live")
		.await
		.expect("build");

	dry_run(&bulletin, built.extrinsic.bytes().to_vec()).await;
}
