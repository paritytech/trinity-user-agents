//! A product's call on the live Paseo Next Asset Hub. Ignored by default; run
//! with
//! `cargo test -p truapi --all-features --lib product_transactions::tests::live -- --ignored
//! --nocapture`.
//!
//! Needs a wallet whose `myapp.dot` product account holds native tokens on
//! the Asset Hub. `TRUAPI_LIVE_PRODUCT_MNEMONIC` names it, and the test skips
//! without it. Each run pays the fee of one remark.

use core::time::Duration;
use std::sync::Arc;

use futures::{StreamExt, future::ready};
use truapi::latest::ProductAccountId;

use super::*;
use crate::{
	chain::{ExtrinsicService, FixedExtensionVersions, bundled_paseo_next_v2, live_chains},
	durable::live_engine,
	host_internal::extrinsic::Sr25519Signer,
	host_logic::{product_account::derivation_index_bytes, root_entropy::RootEntropy},
	nft::ASSET_HUB_PIPELINE,
	runtime::AuthorityError,
	unix_time,
};

/// Signs with the product accounts of one wallet.
struct LiveWallet(RootEntropy);

impl ProductSigner for LiveWallet {
	fn product_signer(&self, origin: &ProductAccountId) -> Result<Sr25519Signer, AuthorityError> {
		let index = derivation_index_bytes(&origin.derivation_index);
		let keypair = self.0.derive_product_keypair(&origin.dot_ns_identifier, index)?;
		Ok(Sr25519Signer::from_keypair(&keypair))
	}
}

/// The engine builds, signs and broadcasts a product's call, and the product
/// reads it finalized from its group.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the live Paseo Next chains and a funded product account"]
async fn a_product_call_finalizes_on_asset_hub() {
	let Ok(mnemonic) = std::env::var("TRUAPI_LIVE_PRODUCT_MNEMONIC") else {
		eprintln!("skipped: TRUAPI_LIVE_PRODUCT_MNEMONIC is not set");
		return;
	};
	let entropy = RootEntropy::new(bip39::Mnemonic::parse(mnemonic.trim()).unwrap().to_entropy());
	let stack = bundled_paseo_next_v2();
	let asset_hub_chain = stack.chain("AssetHub").expect("the stack has an Asset Hub");
	let chain = live_chains([asset_hub_chain]);
	let asset_hub = H256(asset_hub_chain.genesis());
	let versions = FixedExtensionVersions::one_chain(asset_hub, ASSET_HUB_PIPELINE);
	let extrinsics = Arc::new(ExtrinsicService::over_chain(chain.clone(), Arc::new(versions)));
	let signer: Arc<dyn ProductSigner> = Arc::new(LiveWallet(entropy));
	let domains = ProductDomains { asset_hub, people: PEOPLE };
	let (_dir, db) = open_temporary_core_db();
	let registry = with_product_transactions(
		DurableRegistry::new(),
		&domains,
		signer.clone(),
		extrinsics.clone(),
	);
	let engine = live_engine(&chain, db.clone(), registry);
	let heads = Arc::new(chain.clone());
	let deps = ProductTransactionsDeps {
		db,
		engine,
		domains,
		signer,
		extrinsics,
		heads: heads.clone(),
		blocks: heads,
	};
	let transactions = ProductTransactions::new(deps);
	let product = ProductId::for_test("myapp.dot");
	let key = format!("remark-{}", unix_time::current_unix_millis());
	let call = HostCreateAndSubmitTransactionRequest {
		genesis_hash: asset_hub.0,
		..remark_call("live", &key)
	};

	let prepared = transactions.prepare_call(&product, call).await.unwrap();
	transactions.register_call(prepared).await.unwrap();
	let finalized = transactions
		.observe_group(product, "live".to_owned())
		.filter(|group| ready(matches!(group, Ok(group) if is_finalized(group))));
	let first = tokio::time::timeout(Duration::from_mins(4), Box::pin(finalized).next()).await;

	first
		.expect("the call finalizes in time")
		.expect("the group stays readable")
		.unwrap();
}

fn is_finalized(group: &DurableGroup) -> bool {
	group
		.transactions
		.iter()
		.all(|transaction| matches!(transaction.status, DurableTransactionStatus::Finalized { .. }))
}
