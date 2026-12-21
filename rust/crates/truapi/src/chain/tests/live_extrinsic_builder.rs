//! Extrinsics the builder makes for each migrated path, dry-run against live
//! paseo-next-v2 nodes. Ignored by default; run with
//! `cargo test -p truapi --lib chain::tests::live_extrinsic_builder -- --ignored --nocapture`.
//!
//! No personhood keys are needed. Each authorizer carries a proof the
//! runtime cannot verify, so the expected answer is a validity verdict, most
//! likely invalid. What these check is that the live runtime decodes the
//! bytes and judges them: an extrinsic it cannot decode fails the dry run
//! itself.

use crate::runtime::personhood::{PersonhoodCollection, PersonhoodMembership};
use std::sync::Arc;

use subxt::{tx::ValidationResult, utils::H256};
use truapi_provider::{ChainSource, EmbeddedChainProvider};

use crate::{
	Spawner,
	chain::{EncodedExtrinsic, ExtrinsicService, FixedExtensionVersions, TxValidator},
	chain_runtime::{ChainRuntime, HostChainProvider},
	host_internal::{bulletin::build_signed_store_transaction, extrinsic::Sr25519Signer},
	host_logic::dotns_gateway::{AsDotnsGatewayExtension, Link, RegisterNameCallArgs},
	platform::{ChainExtensionVersion, ExtensionVersionMap},
	runtime::{
		membership::{
			RingExponent, RingSnapshot, RingVrfMultiContextProof, RingVrfProof, RingVrfPublicKey,
			RingVrfSigner, RingVrfSignerError,
		},
		statement_allowance::{
			AsPgasExtension, AsResourcesExtension, RingProof,
			extrinsic::{ClaimPgasCallArgs, SetStatementStoreAccountCallArgs},
		},
	},
};

/// A paseo-next-v2 chain: its node and the genesis the host configures.
struct LiveChain {
	ws: &'static str,
	genesis: &'static str,
}

const PEOPLE: LiveChain = LiveChain {
	ws: "wss://paseo-people-next-system-rpc.polkadot.io",
	genesis: "4a2b5b737de1da59e209b0000a876ec2fa20035dc34fd292a848da32d255ad48",
};
const ASSET_HUB: LiveChain = LiveChain {
	ws: "wss://paseo-asset-hub-next-rpc.polkadot.io",
	genesis: "4349b00e54897e21196fd331015fc5be0f14e118beb0375ed2bb1793737bb57a",
};
const BULLETIN: LiveChain = LiveChain {
	ws: "wss://paseo-bulletin-next-rpc.polkadot.io",
	genesis: "8cfe6717dc4becfda2e13c488a1e2061ff2dfee96e7d031157f72d36716c0a22",
};

/// A ring proof of the right length that no ring verifies.
const UNVERIFIABLE_PROOF: [u8; 785] = [0xEE; 785];

impl LiveChain {
	fn genesis(&self) -> H256 {
		H256::from_slice(&hex::decode(self.genesis).expect("genesis is hex"))
	}

	/// The chain runtime over this node, its tasks on the test's runtime.
	fn chain_runtime(&self) -> ChainRuntime {
		let source = ChainSource::rpc_node(self.ws.parse().expect("a WebSocket URL"));
		let provider = EmbeddedChainProvider::builder().chain(self.genesis().0, source).build();
		let spawner = Spawner::new(tokio::runtime::Handle::current());
		ChainRuntime::new(Arc::new(HostChainProvider::new(Arc::new(provider))), spawner)
	}
}

/// A service following the host map the CLI answers: People and Asset Hub on
/// pipeline 1.
fn extrinsic_service(chain: &ChainRuntime) -> ExtrinsicService {
	let chains = [(PEOPLE.genesis(), 1), (ASSET_HUB.genesis(), 1)]
		.map(|(genesis, extension_version)| ChainExtensionVersion {
			genesis_hash: genesis.0,
			extension_version,
		})
		.to_vec();
	let versions = FixedExtensionVersions(ExtensionVersionMap { chains });
	ExtrinsicService::over_chain(chain.clone(), Arc::new(versions))
}

/// Answers every proof with [`UNVERIFIABLE_PROOF`], so no personhood keys are
/// needed; the runtime rejects the proof, which still shows it decoded it.
struct UnverifiableProofs;

/// The key [`UnverifiableProofs`] claims to prove for.
const UNVERIFIABLE_MEMBER: RingVrfPublicKey = RingVrfPublicKey([0; 32]);

impl RingVrfSigner for UnverifiableProofs {
	fn member_key(&self) -> Result<RingVrfPublicKey, RingVrfSignerError> {
		Ok(UNVERIFIABLE_MEMBER)
	}

	fn alias(&self, _context: &[u8; 32]) -> Result<[u8; 32], RingVrfSignerError> {
		Ok([0; 32])
	}

	fn create_proof(
		&self,
		_ring: &[RingVrfPublicKey],
		_exponent: RingExponent,
		_context: &[u8; 32],
		_message: &[u8],
	) -> Result<RingVrfProof, RingVrfSignerError> {
		Ok(RingVrfProof { proof: UNVERIFIABLE_PROOF.to_vec(), alias: [0; 32] })
	}

	fn create_multi_context_proof(
		&self,
		_ring: &[RingVrfPublicKey],
		_exponent: RingExponent,
		_contexts: &[[u8; 32]],
		_message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError> {
		Ok(RingVrfMultiContextProof { proof: UNVERIFIABLE_PROOF.to_vec(), aliases: Vec::new() })
	}
}

/// A LitePeople membership in ring 0 that [`UnverifiableProofs`] proves.
fn lite_people_membership() -> PersonhoodMembership<'static> {
	let ring = RingSnapshot {
		collection: PersonhoodCollection::LitePeople.ring_collection(),
		ring_index: 0,
		revision: 0,
		exponent: RingExponent::R2e9,
		members: vec![UNVERIFIABLE_MEMBER],
		at: H256::zero(),
	};
	let signer = Box::new(UnverifiableProofs);
	PersonhoodMembership { collection: PersonhoodCollection::LitePeople, ring, signer }
}

/// Dry-runs `extrinsic` at the best block and returns the runtime's verdict.
/// Panics when the runtime cannot judge it, which is what a malformed
/// extrinsic does.
async fn dry_run(chain: &ChainRuntime, genesis: H256, extrinsic: Vec<u8>) -> ValidationResult {
	let verdict = chain
		.validate(genesis, &EncodedExtrinsic::new(extrinsic))
		.await
		.expect("the live runtime decodes and judges the extrinsic");
	println!("verdict: {verdict:?}");
	verdict
}

#[tokio::test]
#[ignore = "needs network access to the live People chain"]
async fn a_statement_store_registration_is_judged_by_people() {
	let chain = PEOPLE.chain_runtime();
	let extrinsics = extrinsic_service(&chain);
	let membership = lite_people_membership();
	let proof = RingProof { membership: &membership, context: [0; 32] };
	let call = SetStatementStoreAccountCallArgs { period: 1, seq: 0, target_account: [0x22; 32] };

	let authorizer = AsResourcesExtension::statement_store_allowance(proof);
	let built = extrinsics
		.build_mortal_extrinsic(PEOPLE.genesis())
		.with_call_args("Resources", "set_statement_store_account", call)
		.with_origin(&authorizer)
		.build()
		.await
		.expect("build");

	dry_run(&chain, PEOPLE.genesis(), built.extrinsic.bytes().to_vec()).await;
}

#[tokio::test]
#[ignore = "needs network access to the live Asset Hub"]
async fn a_pgas_claim_is_judged_by_asset_hub() {
	let chain = ASSET_HUB.chain_runtime();
	let extrinsics = extrinsic_service(&chain);
	let membership = lite_people_membership();
	let proof = RingProof { membership: &membership, context: [0; 32] };
	let call = ClaimPgasCallArgs { slot_index: 0, target: [0x22; 32] };

	let authorizer = AsPgasExtension::new(proof, 1);
	let built = extrinsics
		.build_mortal_extrinsic(ASSET_HUB.genesis())
		.with_call_args("Pgas", "claim_pgas", call)
		.with_origin(&authorizer)
		.build()
		.await
		.expect("build");

	dry_run(&chain, ASSET_HUB.genesis(), built.extrinsic.bytes().to_vec()).await;
}

#[tokio::test]
#[ignore = "needs network access to the live Asset Hub"]
async fn a_dotns_registration_is_judged_by_asset_hub() {
	let chain = ASSET_HUB.chain_runtime();
	let extrinsics = extrinsic_service(&chain);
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
		.build_mortal_extrinsic(ASSET_HUB.genesis())
		.with_call_args("DotnsGateway", "register_name", call)
		.with_origin(&authorizer)
		.build()
		.await
		.expect("build");

	dry_run(&chain, ASSET_HUB.genesis(), built.extrinsic.bytes().to_vec()).await;
}

#[tokio::test]
#[ignore = "needs network access to the live Bulletin chain"]
async fn a_signed_store_is_judged_by_bulletin() {
	let chain = BULLETIN.chain_runtime();
	let extrinsics = extrinsic_service(&chain);
	let signer = Sr25519Signer::from_secret_bytes(&[0x07; 64]).expect("a signer");

	let built = build_signed_store_transaction(&extrinsics, BULLETIN.genesis(), &signer, b"live")
		.await
		.expect("build");

	dry_run(&chain, BULLETIN.genesis(), built.extrinsic.bytes().to_vec()).await;
}
