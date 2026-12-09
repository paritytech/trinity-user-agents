use super::*;

use futures::FutureExt;
use parity_scale_codec::Encode;

use crate::{
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::root_entropy::RootEntropy,
	runtime::{statement_allowance, statement_allowance::slot},
};

const PRODUCT_ID: &str = "myapp.dot";

const PEOPLE_METADATA: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// Slot 0 already holds the product's allowance.
fn chain_with_allocated_slot() -> Arc<StubPlatform> {
	let entropy = RootEntropy::new(ENTROPY);
	let allowance = entropy
		.derive_sr25519_hard_path(&["allowance", "statement-store", PRODUCT_ID])
		.expect("allowance derivation succeeds");
	chain_with_allocated_target(&entropy, allowance.public.to_bytes())
}

fn chain_with_allocated_target(entropy: &RootEntropy, target: [u8; 32]) -> Arc<StubPlatform> {
	let slot_entry = slot::StatementStoreAllowanceEntry {
		account_id: target,
		seq: 0,
		since: 0,
	}
	.encode();
	let people_row = slot::testing::slot_row(
		entropy.derive_full_person_ring_vrf_entropy(TEST_NETWORK_SUFFIX),
		TEST_NETWORK_SUFFIX.as_bytes(),
		slot::current_period(crate::unix_time::current_unix_secs()),
		&[Some(format!(r#""0x{}""#, hex::encode(&slot_entry)))],
	);
	Arc::new(StubPlatform {
		rpc_method_responses: vec![
			(
				"state_getRuntimeVersion",
				r#"{"specVersion":1000000,"transactionVersion":1}"#.to_string(),
			),
			("chain_getBlockHash", format!(r#""0x{}""#, hex::encode([0u8; 32]))),
			(
				"Metadata_metadata_at_version",
				format!(r#""0x{}""#, hex::encode(Some(PEOPLE_METADATA.to_vec()).encode()),),
			),
			(
				"RuntimeViewFunction_execute_view_function",
				format!(r#""0x{}""#, hex::encode(Ok::<Vec<u8>, ()>(20u32.encode()).encode()),),
			),
			(
				"RuntimeViewFunction_execute_view_function",
				format!(r#""0x{}""#, hex::encode(Ok::<Vec<u8>, ()>(10u32.encode()).encode()),),
			),
			("state_getStorage", format!(r#""0x{}""#, hex::encode(TEST_NETWORK_SUFFIX.encode()))),
			("state_queryStorageAt", people_row),
			// The LitePeople row, read alongside People's, is empty.
			("state_queryStorageAt", r#"[{"block":"0xb10c","changes":[]}]"#.to_string()),
		],
		..Default::default()
	})
}

/// Bounded so a regression waiting on an unanswered chain read fails instead
/// of hanging.
fn allowance_key(signing_host: &SigningHost) -> StatementStoreAllowanceKey {
	futures::executor::block_on(async {
		let session = signing_host.accounts().current_session().expect("a session is active");
		let cx = CallContext::default();
		let product = ProductContext::new(ProductId::for_test(PRODUCT_ID));
		futures::select! {
			result = signing_host
				.accounts()
				.statement_store_allowance_key(&cx, &session, &product)
				.fuse() => result,
			_ = futures_timer::Delay::new(std::time::Duration::from_secs(30)).fuse() => {
				panic!("the proof blocked on a chain read")
			}
		}
	})
	.expect("the proof is served")
}

fn sent_rpc_count(platform: &StubPlatform) -> usize {
	platform.sent_rpc.lock().expect("rpc list mutex poisoned").len()
}

/// An existing statement-store allowance must be served without resolving a
/// ring or submitting anything. The cache and the scan are covered on their
/// own; this pins the composition, so removing the early return fails here
/// rather than passing quietly.
#[test]
fn an_existing_allowance_is_served_without_touching_the_ring() {
	let allowance = RootEntropy::new(ENTROPY)
		.derive_sr25519_hard_path(&["allowance", "statement-store", PRODUCT_ID])
		.expect("allowance derivation succeeds");
	let platform = chain_with_allocated_slot();
	let signing_host = active_signing_host(platform.clone());
	let renewal_targets = || {
		futures::executor::block_on(crate::platform::CoreStorage::read_core_storage(
			platform.as_ref(),
			crate::platform::CoreStorageKey::StatementRenewalTargets,
		))
		.unwrap()
	};
	let before = renewal_targets();

	// Bounded, because the failure mode of losing the early return is a
	// wait on a chain read the stub deliberately does not answer — an
	// unbounded test would hang instead of reporting. The bound is generous
	// because it is catching a hang, not asserting latency.
	let allocation = futures::executor::block_on(async {
		let session = signing_host.wallet.current_session().unwrap();
		let product_id = ProductId::for_test(PRODUCT_ID);
		futures::select! {
			result = signing_host.wallet.allocate_statement_store_allowance(
				&session,
				&product_id,
				OnExistingAllowancePolicy::Ignore,
			)
			.fuse() => result,
			_ = futures_timer::Delay::new(std::time::Duration::from_secs(30)).fuse() => {
				panic!("allocation blocked on a chain read it should not have made")
			}
		}
	})
	.expect("an existing allowance is returned");

	assert_eq!(allocation.secret, allowance.secret.to_bytes().to_vec());
	assert_eq!(renewal_targets(), before, "product grants are not renewed in the background");

	let sent = platform.sent_rpc.lock().expect("rpc list mutex poisoned");
	let methods: Vec<String> = sent
		.iter()
		.filter_map(|request| {
			let value: serde_json::Value = serde_json::from_str(request).ok()?;
			value.get("method")?.as_str().map(ToString::to_string)
		})
		.collect();

	// `find_including_rings` opens with `chain_getFinalizedHead`, so none of
	// these means no ring was resolved.
	assert_eq!(
		methods.iter().filter(|method| *method == "chain_getFinalizedHead").count(),
		0,
		"a ring was resolved for an allowance already in place: {methods:?}"
	);
	assert!(
		!methods.iter().any(|method| method.starts_with("author_submit")),
		"an extrinsic was submitted for an allowance already in place: {methods:?}"
	);
}

#[test]
fn a_second_proof_in_the_same_session_sends_nothing_to_the_chain() {
	let platform = chain_with_allocated_slot();
	let signing_host = active_signing_host(platform.clone());

	let first = allowance_key(&signing_host);
	let sent_after_first = sent_rpc_count(&platform);
	let second = allowance_key(&signing_host);

	assert_eq!(
		(sent_after_first > 0, second.public_key, sent_rpc_count(&platform)),
		(true, first.public_key, sent_after_first),
		"the first proof must reach the chain, and a proof after it must not"
	);
}

#[derive(Clone, Copy, Debug)]
enum AuthorityChange {
	ClearOther,
	ClearProduct,
	Reactivate,
	ReplaceWallet,
	Disconnect,
}

impl AuthorityChange {
	const ALL: [Self; 5] = [
		Self::ClearOther, Self::ClearProduct, Self::Reactivate, Self::ReplaceWallet, Self::Disconnect,
	];

	async fn apply(self, host: &SigningHost) {
		match self {
			Self::ClearOther => host.clear_product_state(&ProductId::for_test("other.dot")),
			Self::ClearProduct => host.clear_product_state(&" MYAPP.DOT ".parse().unwrap()),
			Self::Reactivate => host.activate_local_session(RootEntropy::new(ENTROPY)).await.unwrap(),
			Self::ReplaceWallet =>
				host.activate_local_session(RootEntropy::new([0xCD; 16])).await.unwrap(),
			Self::Disconnect => host.disconnect().await,
		}
	}
}

async fn after_rpc_release<T>(work: impl Future<Output = T>) -> T {
	futures::select! {
		result = work.fuse() => result,
		_ = futures_timer::Delay::new(std::time::Duration::from_secs(5)).fuse() => {
			panic!("allocation blocked after releasing the chain response")
		}
	}
}

#[test]
fn clearing_another_product_preserves_in_flight_allowance_authority() {
	for previously_revoked in [false, true] {
		let platform = chain_with_allocated_slot();
		let host = active_signing_host(platform.clone());
		futures::executor::block_on(async {
			if previously_revoked {
				AuthorityChange::ClearOther.apply(&host).await;
			}
			let (release, gate) = futures::channel::oneshot::channel();
			*platform.rpc_method_responses_gate.lock().unwrap() = Some(gate);
			let session = host.accounts().current_session().unwrap();
			let cx = CallContext::default();
			let product = ProductContext::new(ProductId::for_test(PRODUCT_ID));
			let allocation = host.accounts().statement_store_allowance_key(&cx, &session, &product);
			futures::pin_mut!(allocation);
			assert!(allocation.as_mut().now_or_never().is_none());
			AuthorityChange::ClearOther.apply(&host).await;
			release.send(()).unwrap();
			let key = after_rpc_release(allocation).await.unwrap();
			let expected = RootEntropy::new(ENTROPY)
				.derive_sr25519_hard_path(&["allowance", "statement-store", PRODUCT_ID])
				.unwrap();
			assert_eq!(key.public_key, expected.public.to_bytes());
			let sent = sent_rpc_count(&platform);
			let cached = after_rpc_release(
				host.accounts().statement_store_allowance_key(&cx, &session, &product),
			).await.unwrap();
			assert_eq!(cached.public_key, key.public_key);
			assert_eq!(sent_rpc_count(&platform), sent, "the surviving key must be retained");
		});
	}
}

#[test]
fn product_and_account_revocation_fence_in_flight_allowance_keys() {
	for change in [
		AuthorityChange::ClearProduct, AuthorityChange::Reactivate, AuthorityChange::Disconnect,
	] {
		let platform = chain_with_allocated_slot();
		let host = active_signing_host(platform.clone());
		futures::executor::block_on(async {
			let (release, gate) = futures::channel::oneshot::channel();
			*platform.rpc_method_responses_gate.lock().unwrap() = Some(gate);
			let session = host.accounts().current_session().unwrap();
			let cx = CallContext::default();
			let product = ProductContext::new(ProductId::for_test(PRODUCT_ID));
			let allocation = host.accounts().statement_store_allowance_key(&cx, &session, &product);
			futures::pin_mut!(allocation);
			assert!(allocation.as_mut().now_or_never().is_none());
			change.apply(&host).await;
			release.send(()).unwrap();
			assert!(matches!(
				after_rpc_release(allocation).await, Err(AuthorityError::Disconnected)
			), "{change:?}");
		});
	}
}

#[test]
fn raw_product_allowance_revalidates_only_its_product_and_account() {
	use crate::runtime::authority::AccountGrantOutcome;
	use futures::StreamExt;

	for change in AuthorityChange::ALL {
		let product_id = ProductId::for_test(PRODUCT_ID);
		let entropy = RootEntropy::new(ENTROPY);
		let target = entropy
			.derive_product_keypair(&product_id, [0x44; 32])
			.unwrap().public.to_bytes();
		let platform = chain_with_allocated_target(&entropy, target);
		let host = active_signing_host(platform.clone());
		futures::executor::block_on(async {
			let (release, gate) = futures::channel::oneshot::channel();
			*platform.rpc_method_responses_gate.lock().unwrap() = Some(gate);
			let session = host.accounts().current_session().unwrap();
			let cx = CallContext::default();
			let product = ProductContext::new(product_id);
			let invocation = AccountInvocation {
				call: &cx, session: &session, caller: AccountCaller::Local { product: &product },
			};
			let mut grants = host.wallet.allocate_grants(
				invocation,
				crate::latest::HostRequestResourceAllocationRequest {
					resources: vec![crate::latest::AllocatableResource::ProductStatementStoreAllowance(
						crate::latest::DerivationIndex::Raw([0x44; 32]),
					)],
				},
				OnExistingAllowancePolicy::Ignore,
			).await.unwrap();
			let mut allocation = grants.next();
			assert!((&mut allocation).now_or_never().is_none());
			change.apply(&host).await;
			release.send(()).unwrap();
			let result = after_rpc_release(allocation).await;
			if matches!(change, AuthorityChange::ClearOther) {
				assert!(matches!(result, Some(Ok(AccountGrantOutcome::Allocated(_)))));
			} else {
				assert!(matches!(result, Some(Err(AuthorityError::Disconnected))), "{change:?}");
			}
		});
	}
}

#[test]
fn product_revocation_fences_allowance_cache_commits() {
	use crate::runtime::{
		allowances::AllowanceResource,
		authority::Allowance,
		host_grants::HostGrantStore,
	};

	let platform = Arc::new(StubPlatform::default());
	let host = active_signing_host(platform.clone());
	let state = host.wallet.session_state();
	let session = state.current().unwrap();
	let grants = HostGrantStore::new(platform, WalletAccountHolder::GRANT_KEEPING, state);
	let product = ProductId::for_test(PRODUCT_ID);
	let other = ProductId::for_test("other.dot");
	let key = RootEntropy::new(ENTROPY)
		.derive_sr25519_hard_path(&["allowance", "statement-store", PRODUCT_ID]).unwrap();
	let key = StatementStoreAllowanceKey::from_secret_bytes(key.secret.to_bytes().to_vec()).unwrap();
	let expected = key.public_key;
	let allowance = Allowance::StatementStore { key, period: Some(1) };
	futures::executor::block_on(async {
		let revision = grants.lifecycle().revision();
		grants.lifecycle().revoke_product(&product);
		assert!(matches!(
			grants.retain_allowance(&session, revision, &product, &allowance).await,
			Err(AuthorityError::Disconnected)
		));
		let revision = grants.lifecycle().revision();
		assert!(grants.cached_allowance(&session, revision, &product, AllowanceResource::StatementStore)
			.await.unwrap().is_none());

		grants.lifecycle().revoke_product(&other);
		grants.retain_allowance(&session, revision, &product, &allowance).await.unwrap();
		let current_revision = grants.lifecycle().revision();
		let cached = grants.cached_allowance(
			&session, current_revision, &product, AllowanceResource::StatementStore,
		).await.unwrap();
		let Some(Allowance::StatementStore { key, .. }) = cached else {
			panic!("another product's reset lost the allowance");
		};
		assert_eq!(key.public_key, expected);
	});
}

#[test]
fn product_review_revalidation_preserves_unrelated_work_and_fences_revocation() {
	for change in AuthorityChange::ALL {
		let platform = Arc::new(StubPlatform { resource_allocation_confirmed: true, ..Default::default() });
		let host = active_signing_host(platform.clone());
		let (release, gate) = futures::channel::oneshot::channel();
		*platform.resource_allocation_confirmation_gate.lock().unwrap() = Some(gate);
		let runtime = product_runtime_for(host.services.clone(), host.clone(), PRODUCT_ID);
		let cx = CallContext::default();
		let allocation = ResourceAllocation::request(
			&runtime,
			&cx,
			HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest {
				resources: vec![v01::AllocatableResource::AutoSigning],
			}),
		);
		futures::pin_mut!(allocation);
		assert!(allocation.as_mut().now_or_never().is_none());
		futures::executor::block_on(async {
			change.apply(&host).await;
			release.send(()).unwrap();
			let result = allocation.await;
			if matches!(change, AuthorityChange::ClearOther) {
				assert_eq!(
					result.unwrap(),
					HostRequestResourceAllocationResponse::V1(v01::HostRequestResourceAllocationResponse {
						outcomes: vec![v01::AllocationOutcome::Allocated],
					}),
				);
			} else {
				assert!(result.is_err(), "{change:?}: {result:?}");
				if host.accounts().current_session().is_some() {
					let raw = runtime.sign_raw(
						&cx,
						HostSignRawRequest::V1(v01::HostSignRawRequest {
							account: crate::test_support::account_id(PRODUCT_ID, 0),
							payload: v01::RawPayload::Bytes { bytes: b"no stale grant".to_vec() },
						}),
					).await;
					assert!(raw.is_err(), "a revoked review left an AutoSigning key");
					assert_eq!(platform.sign_raw_reviews.lock().unwrap().len(), 1);
				}
			}
		});
	}
}

#[test]
fn product_reset_preserves_the_neutral_wallet_and_other_product_snapshots() {
	let host = active_signing_host(Arc::new(StubPlatform::default()));
	let session = host.accounts().current_session().unwrap();
	let product = ProductId::for_test(PRODUCT_ID);
	let other = ProductId::for_test("other.dot");
	let entropy = host.wallet.derive_entropy(&session, &other, b"test").unwrap();
	host.clear_product_state(&product);
	assert!(host.wallet.require_current_session(&session).is_ok());
	assert!(matches!(
		host.wallet.derive_entropy(&session, &product, b"test"), Err(AuthorityError::Disconnected)
	));
	assert_eq!(host.wallet.derive_entropy(&session, &other, b"test"), Ok(entropy));
	futures::executor::block_on(host.activate_local_session(RootEntropy::new(ENTROPY))).unwrap();
	assert!(matches!(
		host.wallet.derive_entropy(&session, &other, b"test"), Err(AuthorityError::Disconnected)
	));
}

fn sent_methods(platform: &StubPlatform) -> Vec<String> {
	platform
		.sent_rpc
		.lock()
		.expect("rpc list mutex poisoned")
		.iter()
		.map(|request| {
			let request: serde_json::Value = serde_json::from_str(request).unwrap();
			request["method"].as_str().unwrap().to_string()
		})
		.collect()
}

/// A Bulletin `Authorizations` entry for one transaction with `remaining` bytes left.
fn bulletin_authorization(remaining: u64) -> String {
	let entry = statement_allowance::BulletinAuthorization {
		transactions: 0,
		transactions_allowance: 1,
		bytes: 0,
		bytes_permanent: 0,
		bytes_allowance: remaining,
		expiration: 100,
	}
	.encode();
	format!(r#""0x{}""#, hex::encode(entry))
}

/// A payload the authorization cannot hold is extended before it is signed,
/// rather than signed, rejected by the chain and signed again.
#[test]
fn a_preimage_larger_than_the_bulletin_authorization_extends_it_before_submitting() {
	let header = r#"{"number":"0x1"}"#.to_string();
	let platform = Arc::new(StubPlatform {
		remote_permission_decisions: std::sync::Mutex::new(
			[crate::platform::PermissionDecision::AllowAlways].into(),
		),
		rpc_method_responses: vec![
			("state_getStorage", bulletin_authorization(4)),
			("state_getStorage", bulletin_authorization(4)),
			("state_getStorage", bulletin_authorization(4)),
			("chain_getHeader", header.clone()),
			("chain_getHeader", header.clone()),
			("chain_getHeader", header),
		],
		// The People chain is unreachable, so the extension itself fails.
		unreachable_genesis: Some([0; 32]),
		..Default::default()
	});
	let (services, signing_host) = signing_runtime_with_platform(platform.clone());
	futures::executor::block_on(signing_host.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	let runtime = product_runtime(services, signing_host);

	let cx = CallContext::default();
	let submitted = futures::executor::block_on(async {
		futures::select! {
			result = truapi::api::Preimage::submit(
				&runtime,
				&cx,
				truapi::versioned::preimage::RemotePreimageSubmitRequest::V1(
					b"longer than four bytes".to_vec(),
				),
			).fuse() => result.is_ok(),
			() = futures_timer::Delay::new(std::time::Duration::from_secs(5)).fuse() => {
				panic!("the submission waited on an unscripted chain read")
			},
		}
	});
	assert_eq!(
		(submitted, sent_methods(&platform)),
		(
			false,
			["state_getStorage", "chain_getHeader"]
				.repeat(3)
				.iter()
				.map(|method| method.to_string())
				.collect()
		),
	);
}

/// A payload the authorization already holds goes straight to the submit,
/// without asking for more.
#[test]
fn a_preimage_the_bulletin_authorization_holds_is_submitted_without_extending_it() {
	let header = r#"{"number":"0x1"}"#.to_string();
	let platform = Arc::new(StubPlatform {
		remote_permission_decisions: std::sync::Mutex::new(
			[crate::platform::PermissionDecision::AllowAlways].into(),
		),
		rpc_method_responses: vec![
			("state_getStorage", bulletin_authorization(64)),
			("state_getStorage", bulletin_authorization(64)),
			("chain_getHeader", header.clone()),
			("chain_getHeader", header),
			("chainHead_v1_follow", "null".to_string()),
		],
		unreachable_genesis: Some([0; 32]),
		..Default::default()
	});
	let (services, signing_host) = signing_runtime_with_platform(platform.clone());
	futures::executor::block_on(signing_host.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	let runtime = product_runtime(services, signing_host);

	let cx = CallContext::default();
	let submitted = futures::executor::block_on(async {
		futures::select! {
			result = truapi::api::Preimage::submit(
				&runtime,
				&cx,
				truapi::versioned::preimage::RemotePreimageSubmitRequest::V1(b"fits".to_vec()),
			).fuse() => result.is_ok(),
			() = futures_timer::Delay::new(std::time::Duration::from_secs(5)).fuse() => {
				panic!("the submission waited on an unscripted chain read")
			},
		}
	});

	// The scripted Bulletin node drops the follow subscription, so the submit
	// itself fails; the two authorization reads before it are what matter.
	assert_eq!(
		(submitted, sent_methods(&platform)),
		(
			false,
			[
				"state_getStorage",
				"chain_getHeader",
				"state_getStorage",
				"chain_getHeader",
				"chainHead_v1_follow",
			]
			.map(String::from)
			.to_vec()
		),
	);
}
