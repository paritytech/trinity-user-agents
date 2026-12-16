use super::{
	super::{
		HostRole, LocalActivation, RuntimeServices, SigningHost, signing_host::WalletAccountHolder,
	},
	*,
};
use crate::{
	Spawner,
	host_logic::{
		product_account::{SR25519_SIGNING_CONTEXT, index_bytes},
		root_entropy::RootEntropy,
		statement_store::{MAX_MATCH_ANY_TOPICS, SUBMIT_STATEMENT_METHOD, TopicFilterKind},
	},
	platform::{CoreStorageKey, ProductContext, ProductId},
	test_support::{
		StubPlatform, account_id, dot_test_stack, new_statements_frame, runtime_config,
		signed_statement, sso_session_info, sso_success_response_script, statement, stub_platform,
		submitted_remote_message, subscribe_ack_frame,
	},
};
use futures::StreamExt;
use parity_scale_codec::Encode;
use schnorrkel::{ExpansionMode, MiniSecretKey, PublicKey, Signature};
use std::sync::Arc;

const ENTROPY: [u8; 16] = [0xAB; 16];

fn statement_payload(statement: latest::Statement) -> Vec<u8> {
	unsigned_statement_signing_payload(statement_fields_from_v01(statement).unwrap()).unwrap()
}

fn allowance_key(seed: u8) -> ([u8; 64], [u8; 32]) {
	let mini_secret = MiniSecretKey::from_bytes(&[seed; 32]).unwrap();
	let keypair = mini_secret.expand_to_keypair(ExpansionMode::Ed25519);
	(keypair.secret.to_bytes(), keypair.public.to_bytes())
}

fn assert_sr25519_signature(signer: [u8; 32], signature: [u8; 64], payload: &[u8]) {
	let public = PublicKey::from_bytes(&signer).unwrap();
	let signature = Signature::from_bytes(&signature).unwrap();
	public.verify_simple(SR25519_SIGNING_CONTEXT, payload, &signature).unwrap();
}

/// Seed `owner`'s manifest cache so its `context` grant to `grantee`
/// resolves without a chain.
fn cache_context_grant(platform: &StubPlatform, owner: &str, grantee: &str) {
	let entry = crate::runtime::product_manifest::encode_cached_root_manifest(
		&dot_test_stack().run(),
		Some(&format!(r#"{{"$v":1,"trustedProducts":{{"{grantee}":["context"]}}}}"#)),
		crate::unix_time::current_unix_secs(),
	);
	futures::executor::block_on(crate::platform::CoreStorage::write_core_storage(
		platform,
		CoreStorageKey::product_manifest(&ProductId::for_test(owner)),
		entry,
	))
	.expect("stub core storage accepts the entry");
}

fn signing_host_runtime(
	product_id: &str,
) -> (ProductRuntimeHost<WalletAccountHolder>, Arc<SigningHost>) {
	signing_host_runtime_on(product_id, Arc::new(StubPlatform::default()))
}

fn signing_host_runtime_on(
	product_id: &str,
	platform: Arc<StubPlatform>,
) -> (ProductRuntimeHost<WalletAccountHolder>, Arc<SigningHost>) {
	let platform: Arc<dyn crate::platform::Platform> = platform;
	let services = RuntimeServices::new(
		platform.clone(),
		crate::platform::HostInfo {
			name: "Polkadot Mobile".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		dot_test_stack(),
		Spawner::for_test(),
	);
	let signing_host = SigningHost::new(services.clone(), None);
	futures::executor::block_on(signing_host.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	let host = ProductRuntimeHost::from_services(
		services.clone(),
		crate::host_core::ConnectionAdapters::from_services(&services),
		signing_host.accounts().clone(),
		signing_host.clone(),
		ProductContext::new(ProductId::for_test(product_id)),
	);
	(host, signing_host)
}

#[test]
fn statement_store_create_proof_pairing_host_does_not_use_session_key() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	let session = sso_session_info();
	host.test_cache_product_subtree(
		&session,
		&ProductId::for_test("myapp.dot"),
		session.public_key,
	);
	host.test_session_state().set_session(session);
	let cx = CallContext::default();
	let request = RemoteStatementStoreCreateProofRequest::V1(
		latest::RemoteStatementStoreCreateProofRequest {
			product_account_id: account_id("myapp.dot", 0),
			statement: statement(),
		},
	);

	let err =
		futures::executor::block_on(StatementStore::create_proof(&host, &cx, request)).unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(RemoteStatementStoreCreateProofError::V1(
			latest::RemoteStatementStoreCreateProofError::UnableToSign
		))
	);
}

#[test]
fn statement_store_create_proof_signing_host_uses_product_key() {
	let (host, _signing_host) = signing_host_runtime("myapp.dot");
	let statement = statement();
	let payload = statement_payload(statement.clone());
	let product_keypair = RootEntropy::new(ENTROPY)
		.derive_product_keypair(&ProductId::for_test("myapp.dot"), index_bytes(0))
		.unwrap();
	let expected_signer = product_keypair.public.to_bytes();
	let cx = CallContext::default();
	let request = RemoteStatementStoreCreateProofRequest::V1(
		latest::RemoteStatementStoreCreateProofRequest {
			product_account_id: account_id("myapp.dot", 0),
			statement,
		},
	);

	let response =
		futures::executor::block_on(StatementStore::create_proof(&host, &cx, request)).unwrap();

	let RemoteStatementStoreCreateProofResponse::V1(inner) = response;
	let latest::StatementProof::Sr25519 { signer, signature } = inner.proof else {
		panic!("expected sr25519 statement proof");
	};
	assert_eq!(signer, expected_signer);
	assert_sr25519_signature(signer, signature, &payload);
}

/// The three signing capabilities reach a user confirmation through their
/// AutoSigning gate, which never covers a caller that is not the account's
/// own product. This path has no such gate, so signing as another product
/// raises the confirmation itself rather than going out silently.
#[test]
fn statement_store_create_proof_confirms_a_cross_product_account() {
	let platform = Arc::new(StubPlatform { sign_raw_confirmed: true, ..Default::default() });
	cache_context_grant(&platform, "dim2.dot", "dim2next");
	let (host, _signing_host) = signing_host_runtime_on("dim2next.dot", platform.clone());
	let statement = statement();
	let payload = statement_payload(statement.clone());
	let owner = RootEntropy::new(ENTROPY)
		.derive_product_keypair(&ProductId::for_test("dim2.dot"), index_bytes(0))
		.unwrap();
	let request = RemoteStatementStoreCreateProofRequest::V1(
		latest::RemoteStatementStoreCreateProofRequest {
			product_account_id: account_id("dim2.dot", 0),
			statement,
		},
	);

	let response = futures::executor::block_on(StatementStore::create_proof(
		&host,
		&CallContext::default(),
		request,
	))
	.expect("the grant admits the account");

	let RemoteStatementStoreCreateProofResponse::V1(inner) = response;
	let latest::StatementProof::Sr25519 { signer, signature } = inner.proof else {
		panic!("expected sr25519 statement proof");
	};
	assert_eq!(signer, owner.public.to_bytes(), "the owner's account signed");
	assert_sr25519_signature(signer, signature, &payload);

	let reviews = platform
		.statement_store_product_sign_reviews
		.lock()
		.expect("statement store product sign review list mutex poisoned");
	assert_eq!(reviews.len(), 1, "the user saw the signature");
	assert_eq!(
		reviews[0].calling_product_id,
		Some(ProductId::for_test("dim2next.dot")),
		"and saw which product asked",
	);
}

#[test]
fn statement_store_create_proof_refuses_a_cross_product_account_the_user_declines() {
	let platform = Arc::new(StubPlatform { sign_raw_confirmed: false, ..Default::default() });
	cache_context_grant(&platform, "dim2.dot", "dim2next");
	let (host, _signing_host) = signing_host_runtime_on("dim2next.dot", platform);
	let request = RemoteStatementStoreCreateProofRequest::V1(
		latest::RemoteStatementStoreCreateProofRequest {
			product_account_id: account_id("dim2.dot", 0),
			statement: statement(),
		},
	);

	let err = futures::executor::block_on(StatementStore::create_proof(
		&host,
		&CallContext::default(),
		request,
	))
	.unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(RemoteStatementStoreCreateProofError::V1(
			latest::RemoteStatementStoreCreateProofError::UnableToSign
		))
	);
}

fn create_proof_as(
	host: &ProductRuntimeHost<WalletAccountHolder>,
	account: latest::ProductAccountId,
) -> Result<RemoteStatementStoreCreateProofResponse, CallError<RemoteStatementStoreCreateProofError>>
{
	futures::executor::block_on(StatementStore::create_proof(
		host,
		&CallContext::default(),
		RemoteStatementStoreCreateProofRequest::V1(
			latest::RemoteStatementStoreCreateProofRequest {
				product_account_id: account,
				statement: statement(),
			},
		),
	))
}

/// A game signals with one statement per move, so asking for each one
/// would put a prompt in front of every move. One approval covers every
/// account of that product for the rest of the execution, and only that
/// product.
#[test]
fn statement_store_create_proof_asks_once_per_cross_product_owner() {
	let platform = Arc::new(StubPlatform { sign_raw_confirmed: true, ..Default::default() });
	cache_context_grant(&platform, "dim2.dot", "dim2next");
	let (host, _signing_host) = signing_host_runtime_on("dim2next.dot", platform.clone());

	for _ in 0..3 {
		create_proof_as(&host, account_id("dim2.dot", 0)).expect("the grant admits the account");
	}
	create_proof_as(&host, account_id("dim2.dot", 1)).expect("the grant admits the account");
	cache_context_grant(&platform, "stash.dot", "dim2next");
	create_proof_as(&host, account_id("stash.dot", 0)).expect("the grant admits the account");

	let reviewed: Vec<_> = platform
		.statement_store_product_sign_reviews
		.lock()
		.expect("statement store product sign review list mutex poisoned")
		.iter()
		.map(|review| review.account.clone())
		.collect();
	assert_eq!(reviewed, vec![account_id("dim2.dot", 0), account_id("stash.dot", 0)]);
}

#[test]
fn statement_store_create_proof_asks_again_after_a_refusal() {
	let platform = Arc::new(StubPlatform { sign_raw_confirmed: false, ..Default::default() });
	cache_context_grant(&platform, "dim2.dot", "dim2next");
	let (host, _signing_host) = signing_host_runtime_on("dim2next.dot", platform.clone());

	for _ in 0..2 {
		create_proof_as(&host, account_id("dim2.dot", 0)).expect_err("the user refused");
	}

	let reviews = platform
		.statement_store_product_sign_reviews
		.lock()
		.expect("statement store product sign review list mutex poisoned");
	assert_eq!(reviews.len(), 2, "a refusal is not remembered");
}

#[test]
fn statement_store_create_proof_rejects_wrong_product_account() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(sso_session_info());
	let cx = CallContext::default();
	let request = RemoteStatementStoreCreateProofRequest::V1(
		latest::RemoteStatementStoreCreateProofRequest {
			product_account_id: account_id("other.dot", 0),
			statement: statement(),
		},
	);

	let err =
		futures::executor::block_on(StatementStore::create_proof(&host, &cx, request)).unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(RemoteStatementStoreCreateProofError::V1(
			latest::RemoteStatementStoreCreateProofError::UnknownAccount
		))
	);
}

#[test]
fn statement_store_create_proof_authorized_signs_with_allowance_key() {
	let session = sso_session_info();
	let statement = statement();
	let payload = statement_payload(statement.clone());
	let (allowance_secret, expected_signer) = allowance_key(11);
	let platform = Arc::new(StubPlatform {
		resource_allocation_confirmed: true,
        sso_response_script: Some(sso_success_response_script(
            &session,
            crate::host_internal::sso_messages::RemoteMessage {
                message_id: "wallet-proof-auth-1".to_string(),
                data: crate::host_internal::sso_messages::RemoteMessageData::V1(
                    crate::host_internal::sso_messages::v1::RemoteMessage::ResourceAllocationResponse(
                        crate::host_internal::sso_messages::Response {
                            responding_to: "proof-auth-1".to_string(),
                            payload: Ok(vec![
                                crate::host_internal::sso_messages::SsoAllocationOutcome::Allocated(
                                    crate::host_internal::sso_messages::SsoAllocatedResource::StatementStoreAllowance {
                                        slot_account_key: allowance_secret.to_vec(),
                                    },
                                ),
                            ]),
                        },
                    ),
                ),
            },
        )),
        ..Default::default()
    });
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(session.clone());
	let cx = CallContext::with_request_id("proof-auth-1".to_string());
	let request = RemoteStatementStoreCreateProofAuthorizedRequest::V1(statement);

	let response =
		futures::executor::block_on(StatementStore::create_proof_authorized(&host, &cx, request))
			.unwrap();

	let RemoteStatementStoreCreateProofAuthorizedResponse::V1(inner) = response;
	let latest::StatementProof::Sr25519 { signer, signature } = inner.proof else {
		panic!("expected sr25519 statement proof");
	};
	assert_eq!(signer, expected_signer);
	assert_sr25519_signature(signer, signature, &payload);
	assert_eq!(
		*platform.resource_allocation_reviews.lock().unwrap(),
		vec![crate::platform::ResourceAllocationReview {
			calling_product_id: ProductId::for_test("myapp.dot"),
			resources: vec![latest::AllocatableResource::StatementStoreAllowance],
		}]
	);
	assert_eq!(
		futures::executor::block_on(host.connection.permission_authorization_status(
			crate::platform::PermissionAuthorizationRequest::StatementStoreAllowance {
				derivation_index: None,
			},
		))
		.unwrap(),
		crate::platform::PermissionAuthorizationStatus::Authorized,
	);

	let message = submitted_remote_message(&platform, &session);
	let crate::host_internal::sso_messages::RemoteMessageData::V1(
		crate::host_internal::sso_messages::v1::RemoteMessage::ResourceAllocationRequest(request),
	) = message.data
	else {
		panic!("expected resource allocation request");
	};
	assert_eq!(request.calling_product_id, "myapp.dot");
	assert_eq!(
		request.on_existing,
		crate::host_internal::sso_messages::OnExistingAllowancePolicy::Ignore
	);
	assert_eq!(
		request.resources,
		vec![truapi::latest::AllocatableResource::StatementStoreAllowance]
	);
}

#[test]
fn statement_store_create_proof_authorized_refuses_without_allowance_approval() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new(
		platform.clone(),
		runtime_config("myapp.dot"),
		crate::Spawner::for_test(),
	);
	host.test_session_state().set_session(sso_session_info());
	let request = RemoteStatementStoreCreateProofAuthorizedRequest::V1(statement());

	let result = futures::executor::block_on(StatementStore::create_proof_authorized(
		&host,
		&CallContext::default(),
		request,
	));

	assert_eq!(
		result,
		Err(CallError::Domain(RemoteStatementStoreCreateProofAuthorizedError::V1(
			latest::RemoteStatementStoreCreateProofError::UnableToSign,
		)))
	);
	assert_eq!(
		*platform.resource_allocation_reviews.lock().unwrap(),
		vec![crate::platform::ResourceAllocationReview {
			calling_product_id: ProductId::for_test("myapp.dot"),
			resources: vec![latest::AllocatableResource::StatementStoreAllowance],
		}]
	);
	assert_eq!(
		futures::executor::block_on(host.connection.permission_authorization_status(
			crate::platform::PermissionAuthorizationRequest::StatementStoreAllowance {
				derivation_index: None,
			},
		))
		.unwrap(),
		crate::platform::PermissionAuthorizationStatus::Denied,
	);
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}

#[test]
fn statement_store_submit_posts_signed_statement_and_waits_for_ack() {
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			r#"{"jsonrpc":"2.0","id":"truapi:1","result":{"status":"new"}}"#.to_string(),
		],
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("submit-1".to_string());
	let request = RemoteStatementStoreSubmitRequest::V1(unexpired_statement([7; 32]));

	futures::executor::block_on(StatementStore::submit(&host, &cx, request)).unwrap();

	let sent = platform.sent_rpc.lock().expect("rpc list mutex poisoned");
	assert_eq!(sent.len(), 1);
	let request: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
	assert_eq!(request["method"], SUBMIT_STATEMENT_METHOD);
	let statement_hex = request["params"][0].as_str().unwrap();
	let statement = hex::decode(statement_hex.strip_prefix("0x").unwrap_or(statement_hex)).unwrap();
	assert_eq!(
		crate::host_logic::statement_store::decode_signed_statement(&statement).unwrap(),
		unexpired_statement([7; 32])
	);
	let services = &host.connection.services;
	assert_eq!(
		services.cached_statements(
			&ProductId::for_test("myapp.dot"),
			TopicFilterKind::MatchAll,
			&[[7; 32]]
		),
		vec![unexpired_statement([7; 32])]
	);
	assert!(
		services
			.cached_statements(
				&ProductId::for_test("other.dot"),
				TopicFilterKind::MatchAll,
				&[[7; 32]]
			)
			.is_empty()
	);
}

/// A node's `new` is its store's verdict. The light provider marks its own,
/// which means only that the statement went to its peers.
#[test]
fn statement_store_submit_answers_how_far_the_statement_got() {
	for (result, verdict) in [
		(r#"{"status":"new"}"#, latest::RemoteStatementStoreSubmitResponse::Stored),
		(r#"{"status":"known"}"#, latest::RemoteStatementStoreSubmitResponse::Stored),
		(
			r#"{"status":"new","retention":"unverified"}"#,
			latest::RemoteStatementStoreSubmitResponse::Broadcast,
		),
	] {
		let platform = Arc::new(StubPlatform {
			rpc_responses: vec![format!(r#"{{"jsonrpc":"2.0","id":"truapi:1","result":{result}}}"#)],
			..Default::default()
		});
		let host =
			ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
		let cx = CallContext::with_request_id("submit-1".to_string());
		let request = RemoteStatementStoreSubmitRequest::V2(signed_statement([7; 32]));

		let answer = futures::executor::block_on(StatementStore::submit(&host, &cx, request));

		assert_eq!(answer, Ok(RemoteStatementStoreSubmitResponse::V2(verdict)));
	}
}

#[test]
fn statement_store_submit_answers_a_version_1_caller_with_an_empty_success() {
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			r#"{"jsonrpc":"2.0","id":"truapi:1","result":{"status":"new","retention":"unverified"}}"#
				.to_string(),
		],
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("submit-1".to_string());
	let request = RemoteStatementStoreSubmitRequest::V1(signed_statement([7; 32]));

	let answer = futures::executor::block_on(StatementStore::submit(&host, &cx, request));

	assert_eq!(answer, Ok(RemoteStatementStoreSubmitResponse::V1));
}

/// The permission prompt ends on its own terms, but a call withdrawn while
/// it was up must not go on to publish the statement.
#[test]
fn statement_store_submit_withdrawn_before_it_is_sent_publishes_nothing() {
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			r#"{"jsonrpc":"2.0","id":"truapi:1","result":{"status":"new"}}"#.to_string(),
		],
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cancel = truapi::CancellationToken::default();
	cancel.cancel();
	let cx = CallContext::with_parts("submit-withdrawn".to_string(), cancel);
	let request = RemoteStatementStoreSubmitRequest::V1(signed_statement([7; 32]));

	let result = futures::executor::block_on(StatementStore::submit(&host, &cx, request));

	assert_eq!(
		result,
		Err(CallError::Domain(RemoteStatementStoreSubmitError::V1(latest::GenericError {
			reason: "statement submit cancelled".to_string(),
		})))
	);
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}

#[test]
fn statement_store_submit_requires_remote_permission_before_rpc() {
	let platform = Arc::new(StubPlatform { remote_permission_denied: true, ..Default::default() });
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("submit-1".to_string());
	let request = RemoteStatementStoreSubmitRequest::V1(signed_statement([7; 32]));

	let err = futures::executor::block_on(StatementStore::submit(&host, &cx, request)).unwrap_err();

	match err {
		CallError::Domain(RemoteStatementStoreSubmitError::V1(latest::GenericError { reason })) => {
			assert_eq!(reason, PERMISSION_DENIED_REASON)
		},
		other => panic!("expected statement-store permission denial, got {other:?}"),
	}
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}

#[test]
fn statement_store_subscribe_maps_signed_pages() {
	let signed =
		crate::host_logic::statement_store::signed_statement_to_scale(signed_statement([7; 32]))
			.unwrap();
	let unsigned = vec![crate::host_logic::statement_store::StatementField::Data(vec![1])].encode();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "remote-sub"),
			new_statements_frame("remote-sub", vec![unsigned, signed]),
		],
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("sub-1".to_string());
	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&cx,
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));

	let item = futures::executor::block_on(subscription.next()).expect("statement page");

	let Ok(RemoteStatementStoreSubscribeItem::V1(inner)) = item else {
		panic!("expected a statement page")
	};
	assert!(inner.is_complete);
	assert_eq!(inner.statements, vec![signed_statement([7; 32])]);
	let sent = platform.sent_rpc.lock().expect("rpc list mutex poisoned");
	let request: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
	assert_eq!(request["method"], "statement_subscribeStatement");
	assert_eq!(
		request["params"][0]["matchAny"][0],
		"0x0707070707070707070707070707070707070707070707070707070707070707"
	);
}

#[test]
fn statement_store_subscription_bridges_then_suppresses_remote_echo() {
	let cached = unexpired_statement([7; 32]);
	let encoded =
		crate::host_logic::statement_store::signed_statement_to_scale(cached.clone()).unwrap();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "remote-sub-cached"),
			new_statements_frame("remote-sub-cached", vec![encoded]),
		],
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	host.connection
		.services
		.cache_statement(&ProductId::for_test("myapp.dot"), cached.clone());
	let cx = CallContext::with_request_id("sub-cached".to_string());
	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&cx,
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));

	assert_eq!(
		futures::executor::block_on(subscription.next()),
		Some(Ok(RemoteStatementStoreSubscribeItem::V1(
			latest::RemoteStatementStoreSubscribeItem {
				statements: vec![cached],
				is_complete: false,
			}
		)))
	);
	assert_eq!(
		futures::executor::block_on(subscription.next()),
		Some(Ok(RemoteStatementStoreSubscribeItem::V1(
			latest::RemoteStatementStoreSubscribeItem { statements: vec![], is_complete: true }
		)))
	);
	assert!(
		host.connection
			.services
			.cached_statements(
				&ProductId::for_test("myapp.dot"),
				TopicFilterKind::MatchAny,
				&[[7; 32]]
			)
			.is_empty()
	);
}

/// A statement one product submitted is shown to that product only: to any
/// other it would pass for a statement the Statement Store served.
#[test]
fn statement_store_subscription_leaves_out_another_products_statement() {
	let first_page = first_page_with_cached("other.dot", unexpired_statement([7; 32]));

	assert_eq!(first_page.statements, vec![signed_statement([9; 32])]);
}

/// A statement past its expiry is no longer shown, whether or not a store
/// ever held it.
#[test]
fn statement_store_subscription_leaves_out_an_expired_statement() {
	let expired = signed_statement([7; 32]);
	assert!(crate::host_logic::statement_store::statement_expiry_elapsed(
		expired.expiry.expect("the statement has an expiry"),
		crate::unix_time::current_unix_secs(),
	));

	let first_page = first_page_with_cached("myapp.dot", expired);

	assert_eq!(first_page.statements, vec![signed_statement([9; 32])]);
}

/// Once the Statement Store reports a statement to any subscription, the
/// store serves it and the host stops keeping it, whichever product
/// submitted it.
#[test]
fn statement_store_page_drops_a_statement_another_product_submitted() {
	let submitted = unexpired_statement([7; 32]);
	let stored =
		crate::host_logic::statement_store::signed_statement_to_scale(submitted.clone()).unwrap();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "remote-sub"),
			new_statements_frame("remote-sub", vec![stored]),
		],
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	let services = &host.connection.services;
	services.cache_statement(&ProductId::for_test("other.dot"), submitted.clone());
	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&CallContext::with_request_id("sub-other".to_string()),
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));

	let Some(Ok(RemoteStatementStoreSubscribeItem::V1(page))) =
		futures::executor::block_on(subscription.next())
	else {
		panic!("expected a statement page")
	};

	assert_eq!(page.statements, vec![submitted]);
	assert!(
		services
			.cached_statements(
				&ProductId::for_test("other.dot"),
				TopicFilterKind::MatchAny,
				&[[7; 32]]
			)
			.is_empty()
	);
}

/// A statement already past its expiry is not kept, so at the bound it does
/// not push out a statement that is still live.
#[test]
fn an_expired_statement_does_not_push_out_a_live_one() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	let services = &host.connection.services;
	let live = ProductId::for_test("myapp.dot");
	for topic in 0..64u8 {
		services.cache_statement(&live, unexpired_statement([topic; 32]));
	}

	services.cache_statement(&ProductId::for_test("other.dot"), signed_statement([200; 32]));

	assert_eq!(
		services.cached_statements(&live, TopicFilterKind::MatchAny, &[[0; 32]]),
		vec![unexpired_statement([0; 32])]
	);
}

/// A signed statement on `topic` whose expiry is far in the future.
fn unexpired_statement(topic: [u8; 32]) -> latest::SignedStatement {
	latest::SignedStatement { expiry: Some(u64::MAX), ..signed_statement(topic) }
}

/// The first page `myapp.dot` gets when it subscribes to topic `[7; 32]` while
/// the host keeps `cached` as submitted by `submitter`, and the Statement
/// Store answers with one statement on topic `[9; 32]`.
fn first_page_with_cached(
	submitter: &str,
	cached: latest::SignedStatement,
) -> latest::RemoteStatementStoreSubscribeItem {
	let stored =
		crate::host_logic::statement_store::signed_statement_to_scale(signed_statement([9; 32]))
			.unwrap();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "remote-sub"),
			new_statements_frame("remote-sub", vec![stored]),
		],
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	host.connection
		.services
		.cache_statement(&ProductId::for_test(submitter), cached);
	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&CallContext::with_request_id("sub-first-page".to_string()),
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));
	let Some(Ok(RemoteStatementStoreSubscribeItem::V1(page))) =
		futures::executor::block_on(subscription.next())
	else {
		panic!("expected a statement page")
	};
	page
}

/// Pages that arrive before the subscribe ack are buffered by remote
/// subscription id and replayed once the ack confirms the subscription.
#[test]
fn statement_store_subscribe_buffers_pages_before_subscribe_ack() {
	let rogue =
		crate::host_logic::statement_store::signed_statement_to_scale(signed_statement([9; 32]))
			.unwrap();
	let signed =
		crate::host_logic::statement_store::signed_statement_to_scale(signed_statement([7; 32]))
			.unwrap();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			new_statements_frame("remote-sub-pre", vec![rogue]),
			subscribe_ack_frame("truapi:1", "remote-sub-pre"),
			new_statements_frame("remote-sub-pre", vec![signed]),
		],
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("sub-pre".to_string());
	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&cx,
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));

	let item = futures::executor::block_on(subscription.next()).expect("statement page");

	assert_eq!(
		item,
		Ok(RemoteStatementStoreSubscribeItem::V1(latest::RemoteStatementStoreSubscribeItem {
			statements: vec![signed_statement([9; 32])],
			is_complete: true,
		}))
	);
}

#[test]
fn statement_store_subscribe_unsubscribes_remote_subscription_on_drop() {
	let signed =
		crate::host_logic::statement_store::signed_statement_to_scale(signed_statement([7; 32]))
			.unwrap();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "remote-sub-drop"),
			new_statements_frame("remote-sub-drop", vec![signed]),
		],
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("sub-drop".to_string());
	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&cx,
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));

	let _ = futures::executor::block_on(subscription.next()).expect("statement page");
	drop(subscription);

	let sent = platform.sent_rpc.lock().expect("rpc list mutex poisoned");
	assert_eq!(sent.len(), 2);
	let unsubscribe: serde_json::Value = serde_json::from_str(&sent[1]).unwrap();
	assert_eq!(unsubscribe["method"], "statement_unsubscribeStatement");
	assert_eq!(unsubscribe["params"][0], "remote-sub-drop");
}

#[test]
fn statement_store_subscribe_emits_empty_completion_page_after_filtering() {
	let unsigned = vec![crate::host_logic::statement_store::StatementField::Data(vec![1])].encode();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "remote-sub-empty"),
			new_statements_frame("remote-sub-empty", vec![unsigned]),
		],
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("sub-empty-complete".to_string());
	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&cx,
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));

	let item = futures::executor::block_on(subscription.next()).expect("completion page");

	let Ok(RemoteStatementStoreSubscribeItem::V1(inner)) = item else {
		panic!("expected a statement page")
	};
	assert!(inner.is_complete);
	assert!(inner.statements.is_empty());
}

#[test]
fn statement_store_subscribe_rejects_topic_limit_violations() {
	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("sub-too-many".to_string());
	let topics = vec![[7; 32]; MAX_MATCH_ANY_TOPICS + 1];

	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&cx,
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(topics),
		),
	));
	let Some(Err(err)) = futures::executor::block_on(subscription.next()) else {
		panic!("topic limit violation should interrupt the subscription");
	};

	let CallError::Domain(RemoteStatementStoreSubscribeError::V1(reason)) = err else {
		panic!("expected statement-store subscribe domain error");
	};
	assert_eq!(
		reason.reason,
		format!(
			"MatchAny has {} topics, maximum is {}",
			MAX_MATCH_ANY_TOPICS + 1,
			MAX_MATCH_ANY_TOPICS
		)
	);
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}

#[test]
fn statement_store_subscribe_reports_chain_connect_failure() {
	let platform = Arc::new(StubPlatform {
		chain_connect_error: Some("chain unavailable"),
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::with_request_id("sub-connect-fail".to_string());

	let mut subscription = futures::executor::block_on(StatementStore::subscribe(
		&host,
		&cx,
		RemoteStatementStoreSubscribeRequest::V1(
			latest::RemoteStatementStoreSubscribeRequest::MatchAny(vec![[7; 32]]),
		),
	));
	let Some(Err(err)) = futures::executor::block_on(subscription.next()) else {
		panic!("chain connect failure should interrupt the subscription");
	};

	let CallError::Domain(RemoteStatementStoreSubscribeError::V1(reason)) = err else {
		panic!("expected statement-store subscribe domain error");
	};
	assert!(
		reason.reason.contains("statement-store connect failed:"),
		"unexpected reason: {}",
		reason.reason
	);
	assert!(reason.reason.contains("chain unavailable"), "unexpected reason: {}", reason.reason);
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}
