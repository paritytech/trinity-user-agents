use super::*;
use crate::{
	Spawner, platform::HostInfo, runtime::statement_allowance::ASSET_HUB_TEST_METADATA_BYTES,
	test_support::test_stack,
};
use parity_scale_codec::Encode;

fn services(platform: Arc<StubPlatform>) -> Arc<RuntimeServices> {
	RuntimeServices::new(
		platform,
		HostInfo {
			name: "Resource recovery".into(),
			icon: None,
			version: None,
			platform: v01::HostPlatform::Unknown,
		},
		test_stack("dot", [0x22; 32], [0xbb; 32], [0xaa; 32]),
		Spawner::for_test(),
	)
}

fn fixture(bulletin: &str, asset_hub: &str) -> (Arc<SigningHost>, Arc<StubPlatform>) {
	let bulletin = bulletin.to_owned();
	let asset_hub = asset_hub.to_owned();
	let platform = Arc::new(StubPlatform {
		chain_rpc_responder: Some(Arc::new(move |genesis, request| {
			let request: serde_json::Value = serde_json::from_str(request).unwrap();
			let method = request["method"].as_str().unwrap();
			let result = if genesis == [0xbb; 32] {
				match method {
					"state_getStorage" => bulletin.clone(),
					"chain_getHeader" => r#"{"number":"0x1"}"#.into(),
					_ => panic!("unexpected Bulletin operation: {method}"),
				}
			} else {
				assert_eq!(genesis, [0xaa; 32]);
				match method {
					"state_getStorage" => asset_hub.clone(),
					"state_getRuntimeVersion" => {
						r#"{"specVersion":3000000,"transactionVersion":1}"#.into()
					},
					"chain_getBlockHash" => format!(r#""0x{}""#, hex::encode(genesis)),
					"state_call" if request["params"][0] == "Metadata_metadata_at_version" => {
						format!(
							r#""0x{}""#,
							hex::encode(Some(ASSET_HUB_TEST_METADATA_BYTES.to_vec()).encode())
						)
					},
					_ => panic!("unexpected Asset Hub operation: {method}"),
				}
			};
			vec![format!(r#"{{"jsonrpc":"2.0","id":{},"result":{result}}}"#, request["id"])]
		})),
		..Default::default()
	});
	let host = SigningHost::new(services(platform.clone()), None);
	// No background username lookup competing for the scripted chain reads.
	host.wallet
		.install(host.wallet.prepare_activation(RootEntropy::new(ENTROPY), None).unwrap());
	(host, platform)
}

async fn bounded<T>(future: impl Future<Output = T>) -> T {
	futures::pin_mut!(future);
	futures::select! {
		result = future.fuse() => result,
		_ = futures_timer::Delay::new(std::time::Duration::from_secs(30)).fuse() => {
			panic!("resource recovery waited on an unexpected chain operation")
		}
	}
}

fn assert_read_only(platform: &StubPlatform) {
	for request in platform.sent_rpc.lock().unwrap().iter() {
		let request: serde_json::Value = serde_json::from_str(request).unwrap();
		assert!(
			matches!(
				request["method"].as_str(),
				Some(
					"state_getStorage" |
						"chain_getHeader" | "state_getRuntimeVersion" |
						"chain_getBlockHash" |
						"state_call"
				)
			),
			"unexpected mutation or proof discovery: {request}"
		);
	}
}

#[test]
fn recovery_preserves_partial_funding_and_grants_only_after_both_chain_reads() {
	let authorization = (0u32, 10u32, 0u64, 0u64, 1024u64, 100u32).encode();
	let (host, platform) = fixture(
		&format!(r#""0x{}""#, hex::encode(authorization)),
		&format!(r#""0x{}""#, hex::encode(1u128.to_le_bytes())),
	);
	let product = ProductId::for_test("myapp.dot");
	futures::executor::block_on(async {
		let before = bounded(host.product_resources(&product, None)).await.unwrap();
		assert!(before.bulletin_available && before.contract_funded);
		assert!(!before.auto_signing, "inspection must not grant authority");
		let recovered = bounded(host.product_resources(&product, Some(false))).await.unwrap();
		assert!(
			recovered.bulletin_available && recovered.contract_funded && recovered.auto_signing
		);
		assert_eq!(recovered.bulletin_account, before.bulletin_account);
		assert_eq!(recovered.contract_account, before.contract_account);
	});
	assert_read_only(&platform);
}

#[test]
fn unconfirmed_recovery_cannot_reallocate_missing_capacity_or_grant_signing() {
	let (host, platform) = fixture("null", "null");
	let product = ProductId::for_test("myapp.dot");
	futures::executor::block_on(async {
		let status = bounded(host.product_resources(&product, None)).await.unwrap();
		assert!(!status.bulletin_available && !status.contract_funded && !status.auto_signing);
		assert!(matches!(
			bounded(host.product_resources(&product, Some(false))).await,
			Err(AuthorityError::Unavailable { .. })
		));
		let status = bounded(host.product_resources(&product, None)).await.unwrap();
		assert!(!status.bulletin_available && !status.contract_funded && !status.auto_signing);
	});
	assert_read_only(&platform);
}

#[test]
fn unreadable_resources_never_become_permission_to_allocate() {
	for invalid_bulletin in [false, true] {
		let (host, platform) = fixture(if invalid_bulletin { "{}" } else { "null" }, "{}");
		let product = ProductId::for_test("myapp.dot");
		futures::executor::block_on(async {
			assert!(bounded(host.product_resources(&product, Some(true))).await.is_err());
			let session = host.wallet.session_state().current().unwrap();
			assert!(
				host.accounts
					.grants()
					.auto_signing_key(&session, &product)
					.await
					.unwrap()
					.is_none()
			);
		});
		assert_read_only(&platform);
	}
}
