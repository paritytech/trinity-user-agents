//! Shared runtime fixtures and cross-capability integration tests.

use std::sync::{
	Mutex,
	atomic::{AtomicBool, Ordering},
};

use crate::{
	host_logic::funding::{CancelConfirmation, CancelOutcome, FundingCancel},
	platform::{
		AccountAccessReview, AuthState, CoreStorage as PlatformCoreStorage, CoreStorageKey,
		CreateTransactionReview, ExecutableKind, HostScan, LegacySigningAccount,
		PermissionAuthorizationRequest, ProductStorageKey, ProductStorageScope,
		ProductSubtreeReview, SignRawReview,
	},
	runtime::signing_host::LocalActivation,
};
use parity_scale_codec::{Decode, Encode};
use truapi::{
	api::{
		Account, Chain, Chat, Entropy, ExpandedCard, Game, LocalStorage, Notifications,
		Permissions, Preimage, ResourceAllocation, Scanner, Signing, StatementStore, System, Theme,
	},
	latest::PocketCardSide,
	v01, v02,
	versioned::{
		account::{
			HostAccountConnectionStatusSubscribeItem, HostAccountCreateProofError,
			HostAccountCreateProofRequest, HostAccountCreateProofResponse,
			HostAccountGetAliasError, HostAccountGetAliasResponse, HostAccountGetError,
			HostAccountGetRequest, HostAccountGetResponse, HostAccountListRingVrfKeysRequest,
			HostAccountRingVrfSignError, HostAccountRingVrfSignRequest, HostAccountSignVrfError,
			HostAccountSignVrfRequest, HostAccountSignVrfResponse, HostGetLegacyAccountsRequest,
			HostGetLegacyAccountsResponse, HostGetUserIdError, HostGetUserIdRequest,
			HostGetUserIdResponse,
		},
		chain::{
			RemoteChainInfoError, RemoteChainInfoRequest, RemoteChainInfoResponse,
			RemoteChainTransactionBroadcastError, RemoteChainTransactionBroadcastRequest,
			RemoteChainTransactionBroadcastResponse,
		},
		chat::{
			HostChatCreateRoomError, HostChatCreateRoomRequest, HostChatCreateRoomResponse,
			HostChatPostMessageError, HostChatPostMessageRequest, HostChatRegisterBotError,
			HostChatRegisterBotRequest, HostChatRegisterBotResponse, HostChatSetRoomFooterError,
			HostChatSetRoomFooterRequest,
		},
		contacts::{
			HostContactsUsernamesError, HostContactsUsernamesRequest, HostContactsUsernamesResponse,
		},
		entropy::{HostDeriveEntropyError, HostDeriveEntropyRequest, HostDeriveEntropyResponse},
		expanded_card::{
			HostExpandedCardSetCardCoveredError, HostExpandedCardSetCardCoveredRequest,
			HostExpandedCardSetCardCoveredResponse, HostExpandedCardTurnCardError,
			HostExpandedCardTurnCardRequest, HostExpandedCardTurnCardResponse,
		},
		game::{
			HostCancelNextGameError, HostCancelNextGameRequest, HostCancelNextGameResponse,
			HostRemindNextGameError, HostRemindNextGameRequest, HostRemindNextGameResponse,
		},
		local_storage::{
			HostLocalStorageChangeItem, HostLocalStorageClearRequest, HostLocalStorageReadError,
			HostLocalStorageReadRequest, HostLocalStorageReadResponse,
			HostLocalStorageSubscribeError, HostLocalStorageSubscribeRequest,
			HostLocalStorageWriteRequest,
		},
		notifications::{
			HostPushNotificationCancelRequest, HostPushNotificationCancelResponse,
			HostPushNotificationError, HostPushNotificationRequest, HostPushNotificationResponse,
		},
		permissions::{HostDevicePermissionRequest, HostDevicePermissionResponse},
		preimage::{
			PreimageSubmitError, RemotePreimageLookupSubscribeItem,
			RemotePreimageLookupSubscribeRequest, RemotePreimageSubmitRequest,
		},
		resource_allocation::{
			HostRequestResourceAllocationError, HostRequestResourceAllocationRequest,
			HostRequestResourceAllocationResponse,
		},
		scanner::{HostScannerScanError, HostScannerScanRequest, HostScannerScanResponse},
		signing::{
			HostCreateTransactionError, HostCreateTransactionResponse,
			HostCreateTransactionWithLegacyAccountError,
			HostCreateTransactionWithLegacyAccountResponse, HostSignPayloadError,
			HostSignPayloadRequest, HostSignPayloadResponse, HostSignPayloadWithLegacyAccountError,
			HostSignPayloadWithLegacyAccountRequest, HostSignRawError, HostSignRawRequest,
			HostSignRawResponse, HostSignRawWithLegacyAccountError,
			HostSignRawWithLegacyAccountRequest, HostSignRawWithLegacyAccountResponse,
			LegacyAccountTxPayload, ProductAccountTxPayload,
		},
		statement_store::{
			RemoteStatementStoreCreateProofRequest, RemoteStatementStoreCreateProofResponse,
		},
		system::{
			HostFeatureSupportedRequest, HostFeatureSupportedResponse,
			HostGetProductContextRequest, HostGetProductContextResponse, HostInfoRequest,
			HostInfoResponse, HostNavigateToError, HostNavigateToRequest, HostNavigateToResponse,
		},
		theme::HostThemeSubscribeItem,
	},
};

use super::{
	product_manifest::{MANIFEST_TTL_SECS, encode_cached_root_manifest},
	sso_request_service::SsoRequestService,
	*,
};
use crate::{
	host_internal::{
		permissions::{authorization_status, set_authorization_status},
		product_manifest::test_manifest_json,
		sso_messages::{RemoteMessage, RemoteMessageData, Response, v1},
	},
	host_logic::{
		product_account::{derive_product_public_key, index_bytes},
		root_entropy::RootEntropy,
		session::encode_persisted_session,
		statement_store::SUBMIT_STATEMENT_METHOD,
	},
	platform::{Stack, StackIdentity, StackRun},
	test_support::*,
	unix_time::current_unix_secs,
};

fn test_product_subtree(product_id: &str) -> [u8; 32] {
	RootEntropy::new([0xAB; 16])
		.derive_product_subtree_keypair(&ProductId::for_test(product_id))
		.expect("test product id derives a subtree")
		.public
		.to_bytes()
}

fn test_product_account_public(product_id: &str, index: u32) -> [u8; 32] {
	derive_product_public_key(test_product_subtree(product_id), index_bytes(index))
		.expect("test subtree derives an account")
}

/// Root entropy the signing-host fixtures activate their wallet with.
pub const ENTROPY: [u8; 16] = [0xAB; 16];

/// Wraps `value` in `Served` for the account calls. Every product these tests
/// name is under `dot`, the TLD of the stack they run on.
pub fn served<T: NamesProducts>(value: T) -> Served<T> {
	serve(&crate::test_support::dot_test_stack(), value).expect("a dot stack serves a .dot product")
}

/// A locked signing host on `.dot`. With no dotNS Asset Hub, activation looks
/// up no username on the scripted chain.
pub fn signing_runtime_on_asset_hub(
	platform: Arc<dyn Platform>,
	asset_hub_chain_genesis_hash: [u8; 32],
) -> (Arc<RuntimeServices>, Arc<SigningHost>) {
	let services = services_on_asset_hub(platform, asset_hub_chain_genesis_hash);
	let signing_host = SigningHost::new(services.clone(), None);
	(services, signing_host)
}

/// The services of a signing host on `.dot` whose Asset Hub has the genesis
/// `asset_hub_chain_genesis_hash`.
pub fn services_on_asset_hub(
	platform: Arc<dyn Platform>,
	asset_hub_chain_genesis_hash: [u8; 32],
) -> Arc<RuntimeServices> {
	let config = crate::platform::SigningHostConfig::new(
		crate::platform::HostInfo {
			name: "Polkadot Mobile".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Ios,
		},
		crate::platform::PlatformInfo::default(),
		crate::test_support::test_stack("dot", [0; 32], [0xbb; 32], asset_hub_chain_genesis_hash),
	)
	.expect("signing host config is valid");
	RuntimeServices::new(
		platform.clone(),
		config.host.host_info.clone(),
		config.stack.clone(),
		Spawner::for_test(),
	)
}

/// A signing host whose wallet is active under [`ENTROPY`].
pub fn active_signing_host(platform: Arc<StubPlatform>) -> Arc<SigningHost> {
	let (_services, signing_host) =
		signing_runtime_on_asset_hub(platform, crate::test_support::UNSERVED_GENESIS);
	futures::executor::block_on(signing_host.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	signing_host
}

pub fn product_runtime_for(
	services: Arc<RuntimeServices>,
	authority: Arc<SigningHost>,
	product_id: &str,
) -> ProductRuntimeHost<signing_host::WalletAccountHolder> {
	ProductRuntimeHost::from_services(
		services.clone(),
		crate::host_core::ConnectionAdapters::from_services(&services),
		authority.accounts().clone(),
		authority,
		ProductContext::new(ProductId::for_test(product_id)),
	)
}

/// Allocate an AutoSigning grant for the runtime's own product.
pub fn grant_auto_signing(runtime: &ProductRuntimeHost<signing_host::WalletAccountHolder>) {
	let allocation = futures::executor::block_on(ResourceAllocation::request(
		runtime,
		&CallContext::default(),
		HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest {
			resources: vec![v01::AllocatableResource::AutoSigning],
		}),
	))
	.expect("approved AutoSigning allocation succeeds");
	let HostRequestResourceAllocationResponse::V1(allocation) = allocation;
	assert_eq!(allocation.outcomes, vec![v01::AllocationOutcome::Allocated]);
}

pub fn install_pairing_session(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	session: SessionInfo,
) {
	let product_id = host.connection.product_id();
	if session.sso.is_some() {
		host.test_cache_product_subtree(
			&session,
			product_id,
			test_product_subtree(product_id.as_str()),
		);
	}
	host.test_session_state().set_session(session);
}

pub fn cache_test_product_subtree(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	session: &SessionInfo,
	product_id: &str,
) {
	host.test_cache_product_subtree(
		session,
		&ProductId::for_test(product_id),
		test_product_subtree(product_id),
	);
}

#[test]
fn preimage_reports_bulletin_allocation_rejection_with_context() {
	assert_eq!(
		bulletin_allowance_error_reason(AuthorityError::Rejected),
		"Bulletin allowance allocation was rejected by the signing host"
	);
}

#[test]
fn feature_supported_round_trips_through_runtime() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let request = HostFeatureSupportedRequest::V1(v01::HostFeatureSupportedRequest::Chain {
		genesis_hash: vec![0u8; 32],
	});
	let response = futures::executor::block_on(host.feature_supported(&cx, request)).unwrap();
	let HostFeatureSupportedResponse::V1(inner) = response;
	assert!(inner.supported);
}

#[test]
fn host_info_reports_the_truapi_release_the_runtime_was_built_from() {
	// Telemetry groups products' errors by this value, so it has to be the
	// runtime's own release rather than anything the embedding app configures.
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let response =
		futures::executor::block_on(host.host_info(&CallContext::default(), HostInfoRequest::V1))
			.unwrap();
	assert_eq!(
		response,
		HostInfoResponse::V1(v01::HostInfo {
			platform: truapi::latest::HostPlatform::Web,
			name: "Polkadot Web".to_string(),
			version: String::new(),
			truapi_version: env!("CARGO_PKG_VERSION").to_string(),
		})
	);
}

#[test]
fn host_info_response_decodes_with_the_extended_client_schema() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), crate::Spawner::for_test());
	let response = futures::executor::block_on(
		host.host_info(&CallContext::default(), truapi::versioned::system::HostInfoRequest::V1),
	)
	.unwrap();
	let bytes = response.encode();
	let mut input = bytes.as_slice();
	// The deployed client reads the fourth field even from a V1 response.
	let (version, platform, name, host_version, truapi_version) =
		<(u8, v01::HostPlatform, String, String, String)>::decode(&mut input)
			.expect("the extended client can decode the complete HostInfo response");
	assert_eq!(version, 0);
	assert_eq!(platform, v01::HostPlatform::Web);
	assert_eq!(name, "Polkadot Web");
	assert_eq!(host_version, "");
	assert_eq!(truapi_version, env!("CARGO_PKG_VERSION"));
	assert!(input.is_empty(), "the response contains no unversioned extra fields");
}

#[test]
fn get_product_context_returns_the_runtime_canonical_product_id() {
	for (configured, expected) in [
		(" TrUAPI-Playground.DOT ", "truapi-playground.dot"),
		("truapi-playground.paseo", "truapi-playground.paseo"),
		("truapi-playground.testnet", "truapi-playground.testnet"),
		("localhost", "localhost"),
		("LOCALHOST:3000", "localhost:3000"),
	] {
		let host = ProductRuntimeHost::new(
			stub_platform(),
			runtime_config(configured),
			Spawner::for_test(),
		);
		let response = futures::executor::block_on(
			host.get_product_context(&CallContext::default(), HostGetProductContextRequest::V1),
		)
		.unwrap();
		let HostGetProductContextResponse::V1(context) = response;

		assert_eq!(
			context,
			v01::HostGetProductContextResponse { product_id: ProductId::for_test(expected) },
			"configured product id {configured:?}",
		);
	}
}

/// `get_chain_info` answers from the host's stack, not from a host callback.
#[test]
fn get_chain_info_round_trips_through_runtime() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let request = RemoteChainInfoRequest::V1(v01::RemoteChainInfoRequest {
		chain: v01::ChainIdentifier::AssetHub,
	});
	let response = futures::executor::block_on(host.get_chain_info(&cx, request)).unwrap();
	assert_eq!(
		response,
		RemoteChainInfoResponse::V1(v01::RemoteChainInfoResponse {
			network: "paseo".to_string(),
			chain: v01::ChainIdentifier::AssetHub,
			genesis_hash: [0xcc; 32],
		})
	);
}

#[test]
fn local_storage_read_success_preserves_the_request_version() {
	let platform = stub_platform();
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let key = futures::executor::block_on(
		host.connection
			.product_storage_key(host.connection.product_id(), "k".to_string()),
	)
	.expect("the key resolves");
	platform.local_storage.lock().expect("mutex").insert(key, b"value".to_vec());
	let response = v01::HostLocalStorageReadResponse { value: Some(b"value".to_vec()) };
	for (request, expected) in [
		(
			HostLocalStorageReadRequest::V1(v01::HostLocalStorageReadRequest {
				key: "k".to_string(),
			}),
			HostLocalStorageReadResponse::V1(response.clone()),
		),
		(
			HostLocalStorageReadRequest::V2(v02::HostLocalStorageReadRequest {
				product: None,
				key: "k".to_string(),
			}),
			HostLocalStorageReadResponse::V2(response),
		),
	] {
		assert_eq!(
			futures::executor::block_on(LocalStorage::read(
				&host,
				&CallContext::default(),
				request
			)),
			Ok(expected),
		);
	}
}

#[test]
fn local_storage_read_platform_error_preserves_the_request_version() {
	let platform = Arc::new(StubPlatform {
		local_storage_error: Some("store unavailable"),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	for (request, expected) in [
		(
			HostLocalStorageReadRequest::V1(v01::HostLocalStorageReadRequest {
				key: "k".to_string(),
			}),
			HostLocalStorageReadError::V1(v01::HostLocalStorageReadError::Unknown {
				reason: "store unavailable".to_string(),
			}),
		),
		(
			HostLocalStorageReadRequest::V2(v02::HostLocalStorageReadRequest {
				product: None,
				key: "k".to_string(),
			}),
			HostLocalStorageReadError::V2(v02::HostLocalStorageReadError::Unknown {
				reason: "store unavailable".to_string(),
			}),
		),
	] {
		assert_eq!(
			futures::executor::block_on(LocalStorage::read(
				&host,
				&CallContext::default(),
				request
			)),
			Err(CallError::Domain(expected)),
		);
	}
}

fn read_storage(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	product: Option<&str>,
	key: &str,
) -> Result<HostLocalStorageReadResponse, CallError<HostLocalStorageReadError>> {
	futures::executor::block_on(LocalStorage::read(
		host,
		&CallContext::default(),
		HostLocalStorageReadRequest::V2(v02::HostLocalStorageReadRequest {
			product: product.map(ProductId::for_test),
			key: key.to_string(),
		}),
	))
}

#[test]
fn a_storage_key_is_namespaced_under_its_owner() {
	// The owner is an argument, not `self`: keying off the caller would hand a
	// granted foreign read the caller's own values under the target's name.
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let key = futures::executor::block_on(
		host.connection
			.product_storage_key(&ProductId::for_test("wallet.dot"), "k".to_string()),
	)
	.expect("the key resolves");
	assert_eq!(ProductStorageKey::owner_of(&key), Some(ProductId::for_test("wallet.dot")));
}

#[test]
fn a_read_naming_the_caller_however_it_is_spelled_reaches_its_own_storage() {
	// `product: None` is what every v0.1 read meant, naming your own id is the
	// same call, and casing is normalized before the comparison. None of the
	// three is a cross-product access, so none consults a grant.
	let platform = stub_platform();
	let storage = platform.clone();
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	let own = host.connection.product_id().to_string();
	storage.local_storage.lock().expect("mutex").insert(
		ProductStorageKey::new(
			host.connection.product_id().clone(),
			ProductStorageScope::Anonymous,
			"k",
		)
		.encode(),
		b"my own value".to_vec(),
	);

	for spelling in [None, Some(own.clone()), Some(own.to_uppercase())] {
		let answered = read_storage(&host, spelling.as_deref(), "k")
			.unwrap_or_else(|err| panic!("{spelling:?} must reach own storage: {err:?}"));
		let HostLocalStorageReadResponse::V2(v01::HostLocalStorageReadResponse { value }) =
			answered
		else {
			panic!("a v2 request answers with a v2 response");
		};
		assert_eq!(value.as_deref(), Some(&b"my own value"[..]), "spelling {spelling:?}");
	}
}

#[test]
fn an_unresolvable_product_is_refused_identically_to_an_ungranted_one() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	for target in ["missing.dot", "wallet.dot"] {
		assert_eq!(
			read_storage(&host, Some(target), "k").unwrap_err(),
			access_not_granted(),
			"target {target:?}"
		);
	}
}

/// The one refusal every unmet grant answers with.
fn access_not_granted() -> CallError<HostLocalStorageReadError> {
	CallError::Domain(HostLocalStorageReadError::V2(
		v02::HostLocalStorageReadError::AccessNotGranted,
	))
}

/// Reads `owner`'s stored value at `k`, requiring the grant to admit it.
fn granted_value(host: &ProductRuntimeHost<RemoteAccountHolder>, owner: &str) -> Option<Vec<u8>> {
	let HostLocalStorageReadResponse::V2(v01::HostLocalStorageReadResponse { value }) =
		read_storage(host, Some(owner), "k").expect("the grant admits the read")
	else {
		panic!("a v2 request answers with a v2 response");
	};
	value
}

/// Seeds `owner`'s storage with a value only a granted read can reach.
fn seed_owner_value(platform: &StubPlatform, owner: &str) {
	platform.local_storage.lock().expect("mutex").insert(
		ProductStorageKey::new(ProductId::for_test(owner), ProductStorageScope::Anonymous, "k")
			.encode(),
		b"wallet's own value".to_vec(),
	);
}

/// Seeds `owner`'s cached manifest, so a grant resolves without a chain.
fn cache_manifest(platform: &StubPlatform, owner: &str, trusted: &str, age_secs: u64) {
	cache_manifest_entry(platform, owner, Some(test_manifest_json(trusted)), age_secs);
}

/// Seed `owner`'s cached lookup with an explicit `fetched_at`, for tests about
/// the freshness bound itself rather than about grants.
fn cache_manifest_at(platform: &StubPlatform, owner: &str, trusted: &str, fetched_at_secs: u64) {
	let json = format!(
		r#"{{"$v":1,"displayName":"D","description":"d",
                "icon":{{"cid":"c","format":"png"}},"trustedProducts":{trusted}}}"#
	);
	let entry = encode_cached_root_manifest(&dot_test_stack().run(), Some(&json), fetched_at_secs);
	futures::executor::block_on(
		platform.write_core_storage(
			CoreStorageKey::product_manifest(&ProductId::for_test(owner)),
			entry,
		),
	)
	.expect("stub core storage accepts the entry");
}

/// Seeds `owner`'s cached lookup, `None` standing for "publishes no manifest".
fn cache_manifest_entry(platform: &StubPlatform, owner: &str, json: Option<String>, age_secs: u64) {
	cache_manifest_entry_in(platform, &dot_test_stack().run(), owner, json, age_secs);
}

/// [`cache_manifest_entry`] for a host whose stack is in `run`.
fn cache_manifest_entry_in(
	platform: &StubPlatform,
	run: &StackRun,
	owner: &str,
	json: Option<String>,
	age_secs: u64,
) {
	let fetched_at_secs = current_unix_secs().saturating_sub(age_secs);
	let entry = encode_cached_root_manifest(run, json.as_deref(), fetched_at_secs);
	futures::executor::block_on(
		platform.write_core_storage(
			CoreStorageKey::product_manifest(&ProductId::for_test(owner)),
			entry,
		),
	)
	.expect("stub core storage accepts the entry");
}

#[test]
fn a_cached_grant_reads_the_granting_products_storage() {
	// The caller is `unknown.dot`, so the manifest names the bare label.
	//
	// Seeding only the target's namespace is what makes this a regression pin:
	// keying the read off the caller instead would miss the value entirely.
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["storage"]}"#, 0);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(granted_value(&host, "wallet.dot").as_deref(), Some(&b"wallet's own value"[..]));
}

#[test]
fn all_satisfies_a_storage_read() {
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["all"]}"#, 0);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(granted_value(&host, "wallet.dot").as_deref(), Some(&b"wallet's own value"[..]));
}

#[test]
fn a_grant_to_another_product_does_not_admit_this_caller() {
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"stash":["storage"]}"#, 0);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(read_storage(&host, Some("wallet.dot"), "k").unwrap_err(), access_not_granted());
}

/// The account gate, which decides whether a signature may be made with
/// another product's account. The caller is `unknown.dot` throughout, so a
/// manifest names the bare label `unknown`.
fn may_use_account_of(host: &ProductRuntimeHost<RemoteAccountHolder>, owner: &str) -> bool {
	futures::executor::block_on(
		host.may_use_product_account(&ProductId::for_test(owner), &CallContext::default()),
	)
}

#[test]
fn the_callers_own_account_needs_no_grant_and_no_manifest() {
	// No manifest is cached for anyone: reaching for one here would be a
	// chain read in front of every signature a product makes for itself.
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	assert!(may_use_account_of(&host, "unknown.dot"));
}

#[test]
fn a_context_grant_admits_the_granting_products_account() {
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["context"]}"#, 0);
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert!(may_use_account_of(&host, "wallet.dot"));
}

#[test]
fn all_admits_the_granting_products_account() {
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["all"]}"#, 0);
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert!(may_use_account_of(&host, "wallet.dot"));
}

#[test]
fn a_storage_grant_alone_does_not_admit_the_account() {
	// The scopes are separable on purpose: "read what I stored" is not "act
	// as me", and a publisher that wrote the narrower one meant it.
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["storage"]}"#, 0);
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert!(!may_use_account_of(&host, "wallet.dot"));
}

#[test]
fn a_context_grant_to_another_product_does_not_admit_this_caller() {
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"stash":["context"]}"#, 0);
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert!(!may_use_account_of(&host, "wallet.dot"));
}

#[test]
fn a_product_publishing_no_manifest_admits_nobody() {
	let platform = stub_platform();
	cache_manifest_entry(&platform, "wallet.dot", None, 0);
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert!(!may_use_account_of(&host, "wallet.dot"));
}

/// A subname of the granting product is that product, as it is for every
/// other grant: the grant is filed under the bare label.
#[test]
fn a_subname_of_the_granting_product_is_admitted_under_its_base_grant() {
	let platform = stub_platform();
	cache_manifest(&platform, "app.wallet.dot", r#"{"unknown":["context"]}"#, 0);
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert!(may_use_account_of(&host, "app.wallet.dot"));
}

/// What `sign_payload` answers for an account owned by `wallet.dot`.
fn sign_with_wallets_account(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> CallError<HostSignPayloadError> {
	futures::executor::block_on(host.sign_payload(
		&CallContext::default(),
		HostSignPayloadRequest::V1(v01::HostSignPayloadRequest {
			account: account_id("wallet.dot", 0),
			payload: crate::test_support::sign_payload_data(),
		}),
	))
	.expect_err("no session is connected, so nothing signs here")
}

/// The grant is consulted after the session, so a caller with no session is
/// told the same thing whether or not the account it named would have admitted
/// it. Consulting the grant first made the pair of refusals a probe for which
/// products grant which, and reached the chain to answer it.
#[test]
fn a_caller_without_a_session_cannot_tell_a_granted_account_from_an_ungranted_one() {
	let granting = stub_platform();
	cache_manifest(&granting, "wallet.dot", r#"{"unknown":["context"]}"#, 0);
	let granted = ProductRuntimeHost::new_compat(granting, Spawner::for_test());

	let withholding = stub_platform();
	cache_manifest(&withholding, "wallet.dot", r#"{"stash":["context"]}"#, 0);
	let ungranted = ProductRuntimeHost::new_compat(withholding, Spawner::for_test());

	for host in [&granted, &ungranted] {
		std::assert_matches!(
			sign_with_wallets_account(host),
			CallError::Domain(HostSignPayloadError::V1(v01::HostSignPayloadError::Rejected)),
			"a session-less caller learns only that there is no session",
		);
	}
}

#[test]
fn a_cached_miss_refuses_without_returning_to_the_chain() {
	// "This product publishes no manifest" is an answer worth keeping. Without
	// it every refusal re-reads the contracts, and the round trip separates a
	// target that has a manifest from one that does not.
	let platform = stub_platform();
	cache_manifest_entry(&platform, "wallet.dot", None, 0);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(read_storage(&host, Some("wallet.dot"), "k").unwrap_err(), access_not_granted());
}

#[test]
fn a_grant_of_some_other_scope_does_not_open_storage() {
	// Only `storage` and `all` open a read. A value naming anything else, now
	// or once a later scope is defined, must leave storage refusing.
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["storage-write"]}"#, 0);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(read_storage(&host, Some("wallet.dot"), "k").unwrap_err(), access_not_granted());
}

#[test]
fn a_context_grant_does_not_open_storage() {
	// Scopes are independent, and `context` is the case worth pinning rather
	// than an unrecognised value: it is a scope this core does honour, just
	// not for storage.
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["context"]}"#, 0);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(read_storage(&host, Some("wallet.dot"), "k").unwrap_err(), access_not_granted());
}

/// A cache entry stamped in the future is stale, not immortal.
///
/// The TTL is the revocation bound: a grant a publisher withdraws stays in force
/// until the document is read again. An entry written while the device clock ran
/// ahead used to satisfy the bound forever, because `saturating_sub` floors at
/// zero, so that one entry could never be revoked.
#[test]
fn a_cache_entry_stamped_in_the_future_is_not_honoured() {
	let platform = stub_platform();
	// A year ahead: `saturating_sub` gives 0, which is below any TTL.
	cache_manifest_at(
		&platform,
		"wallet.dot",
		r#"{"unknown":["storage"]}"#,
		crate::unix_time::current_unix_secs() + 365 * 24 * 60 * 60,
	);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(
		read_storage(&host, Some("wallet.dot"), "k").unwrap_err(),
		access_not_granted(),
		"a future-stamped entry must be re-read, not trusted forever"
	);
}

#[test]
fn a_cached_grant_stops_being_honoured_once_it_expires() {
	// The lifetime is the revocation bound. Past it the entry is ignored,
	// and the stub serves no chain to re-read it from, so the grant is gone.
	let platform = stub_platform();
	cache_manifest(&platform, "wallet.dot", r#"{"unknown":["storage"]}"#, MANIFEST_TTL_SECS + 1);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	assert_eq!(read_storage(&host, Some("wallet.dot"), "k").unwrap_err(), access_not_granted());
}

/// A product runtime for `unknown.dot` on a stack in this `generation`. The
/// id and the chains are the same for every generation.
fn host_in_generation(
	platform: Arc<StubPlatform>,
	generation: &str,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let identity = StackIdentity { id: "stack".to_string(), generation: generation.to_string() };
	let chains = dot_test_stack().chains().clone();
	let allowed = crate::platform::ReservedValuesPolicy::ALLOWED;
	let stack =
		Stack::new(identity, "paseo".to_string(), "dot".to_string(), chains, Vec::new(), &allowed)
			.expect("test stack is valid");
	let product = ProductContext::new(ProductId::for_test("unknown.dot"));
	ProductRuntimeHost::new_pairing_for_tests(
		platform,
		pairing_config_on(stack),
		product,
		Spawner::for_test(),
	)
	.0
}

/// Stores, on `platform`, a manifest cached in the run of `host`'s stack in
/// which `wallet.dot` grants storage access, and an allowed identity
/// disclosure.
fn store_grant_and_permission(
	platform: &StubPlatform,
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) {
	let run = host.connection.services.stack().run();
	let grant = test_manifest_json(r#"{"unknown":["storage"]}"#);
	cache_manifest_entry_in(platform, &run, "wallet.dot", Some(grant), 0);
	futures::executor::block_on(set_authorization_status(
		platform,
		identity_disclosure_key(),
		PermissionAuthorizationStatus::Authorized,
	))
	.expect("stub core storage accepts the decision");
}

fn identity_disclosure_key() -> CoreStorageKey {
	CoreStorageKey::identity_disclosure_authorization(&ProductId::for_test("unknown.dot"))
}

fn stored_identity_disclosure(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> PermissionAuthorizationStatus {
	futures::executor::block_on(authorization_status(
		host.connection.services.platform.as_ref(),
		identity_disclosure_key(),
	))
	.expect("stub core storage reads")
}

/// After a wipe the stack has a new generation. A grant cached in the old
/// one must not apply. The stored permission is kept.
#[test]
fn a_new_generation_drops_the_cached_manifest_and_keeps_stored_permissions() {
	let platform = stub_platform();
	seed_owner_value(&platform, "wallet.dot");
	let before_wipe = host_in_generation(platform.clone(), "first");
	store_grant_and_permission(&platform, &before_wipe);
	assert!(granted_value(&before_wipe, "wallet.dot").is_some());

	let after_wipe = host_in_generation(platform, "second");
	assert_eq!(
		(
			read_storage(&after_wipe, Some("wallet.dot"), "k").unwrap_err(),
			stored_identity_disclosure(&after_wipe),
		),
		(access_not_granted(), PermissionAuthorizationStatus::Authorized)
	);
}

/// An operator can wipe a stack and leave `generation` as it was. The genesis
/// hashes still change, so a grant read from the old Asset Hub must not apply.
#[test]
fn a_grant_cached_from_another_asset_hub_is_not_honoured() {
	let platform = stub_platform();
	let manifest = test_manifest_json(r#"{"unknown":["storage"]}"#);
	let other_asset_hub = test_run([0x99; 32]);
	cache_manifest_entry_in(&platform, &other_asset_hub, "wallet.dot", Some(manifest), 0);
	seed_owner_value(&platform, "wallet.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());

	assert_eq!(read_storage(&host, Some("wallet.dot"), "k").unwrap_err(), access_not_granted());
}

/// With no session, every proof refusal is the same refusal.
///
/// This is the ordering hazard closed. `create_account_proof` consults the
/// session before the grant, so a granting target, a non-granting target and
/// the caller's own key all answer `Rejected`, and the pair of refusals stops
/// being a probe for who granted whom. The grant path itself is covered
/// end-to-end, with a live session, in
/// `runtime::signing_host::tests::a_context_grant_lets_a_foreign_product_prove_with_the_owners_key`.
#[test]
fn with_no_session_a_proof_refusal_never_discloses_whether_a_grant_exists() {
	let platform = stub_platform();
	cache_manifest(&platform, "granting.dot", r#"{"unknown":["context"]}"#, 0);
	cache_manifest(&platform, "silent.dot", r#"{"someone-else":["context"]}"#, 0);
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	let sessionless = Some(CallError::Domain(HostAccountCreateProofError::V1(
		v01::HostAccountCreateProofError::Rejected,
	)));

	assert_eq!(proof_refusal(&host, "granting.dot"), sessionless);
	assert_eq!(proof_refusal(&host, "silent.dot"), sessionless);
	assert_eq!(proof_refusal(&host, host.connection.product_id().as_str()), sessionless);
}

fn proof_refusal(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	product: &str,
) -> Option<CallError<HostAccountCreateProofError>> {
	futures::executor::block_on(
		host.create_account_proof(&CallContext::default(), create_proof_request(product)),
	)
	.err()
}

#[test]
fn a_proof_naming_the_caller_in_another_spelling_is_still_its_own() {
	// Normalized before comparison, so casing cannot turn a product's own
	// key into a cross-product refusal.
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let shouted = host.connection.product_id().as_str().to_uppercase();
	assert_eq!(
		proof_refusal(&host, &shouted),
		Some(CallError::Domain(HostAccountCreateProofError::V1(
			v01::HostAccountCreateProofError::Rejected
		)))
	);
}

/// The compat stack has no relay, so a product asking for one is told the
/// host does not serve it.
#[test]
fn get_chain_info_unserved_identifier_is_not_supported() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let request = RemoteChainInfoRequest::V1(v01::RemoteChainInfoRequest {
		chain: v01::ChainIdentifier::Relay,
	});
	let error = futures::executor::block_on(host.get_chain_info(&cx, request)).unwrap_err();
	assert_eq!(
		error,
		CallError::Domain(RemoteChainInfoError::V1(v01::RemoteChainInfoError::NotSupported))
	);
}

/// A picker whose answer is fixed at construction.
struct StubContactsPlatform {
	/// The host's list; a test removes a contact by editing it.
	listed: Mutex<Vec<[u8; 32]>>,
	pick: crate::platform::HostContactPick,
	failure: Option<&'static str>,
	/// Products the picker was opened on behalf of, in order.
	asked_for: Mutex<Vec<String>>,
	/// The usernames the host lists, in host order.
	usernames: Vec<String>,
	/// How many times the core read the usernames.
	username_reads: std::sync::atomic::AtomicUsize,
}

impl StubContactsPlatform {
	fn new(listed: Vec<[u8; 32]>, pick: crate::platform::HostContactPick) -> Arc<Self> {
		Arc::new(Self::answering(listed, pick))
	}

	fn answering(listed: Vec<[u8; 32]>, pick: crate::platform::HostContactPick) -> Self {
		Self {
			listed: Mutex::new(listed),
			pick,
			failure: None,
			asked_for: Mutex::new(Vec::new()),
			usernames: Vec::new(),
			username_reads: Default::default(),
		}
	}

	fn listing(usernames: &[&str]) -> Arc<Self> {
		Arc::new(Self {
			usernames: usernames.iter().map(|username| username.to_string()).collect(),
			..Self::answering(vec![[10u8; 32]], crate::platform::HostContactPick::Dismissed)
		})
	}

	fn picking(account: [u8; 32]) -> Arc<Self> {
		Self::new(vec![account], crate::platform::HostContactPick::Picked { account })
	}

	fn dismissing() -> Arc<Self> {
		Self::new(vec![[10u8; 32]], crate::platform::HostContactPick::Dismissed)
	}

	fn empty() -> Arc<Self> {
		Self::new(vec![], crate::platform::HostContactPick::NoContacts)
	}

	fn without_a_picker() -> Arc<Self> {
		Self::new(vec![[10u8; 32]], crate::platform::HostContactPick::Unsupported)
	}

	fn failing(reason: &'static str) -> Arc<Self> {
		Arc::new(Self {
			failure: Some(reason),
			..Self::answering(vec![[10u8; 32]], crate::platform::HostContactPick::Dismissed)
		})
	}
}

#[async_trait::async_trait]
impl crate::platform::ContactsPlatform for StubContactsPlatform {
	async fn contacts(
		&self,
		lookup: &crate::platform::HostContactLookup,
	) -> Result<crate::platform::HostContactMatches, truapi::latest::GenericError> {
		if let Some(reason) = self.failure {
			return Err(truapi::latest::GenericError { reason: reason.to_string() });
		}
		let listed = self.listed.lock().expect("listed mutex poisoned");
		Ok(crate::platform::HostContactMatches {
			accounts: lookup
				.handles
				.iter()
				.map(|handle| {
					listed.iter().copied().find(|account| {
						&crate::runtime::contacts::contact_handle(&lookup.handle_key, account) ==
							handle
					})
				})
				.collect(),
		})
	}

	async fn pick_contact(
		&self,
		product: &ProductContext,
	) -> Result<crate::platform::HostContactPick, truapi::latest::GenericError> {
		self.asked_for
			.lock()
			.expect("asked_for mutex poisoned")
			.push(product.product_id.to_string());
		match self.failure {
			Some(reason) => Err(truapi::latest::GenericError { reason: reason.to_string() }),
			None => Ok(self.pick),
		}
	}

	async fn contact_usernames(
		&self,
		_product: &ProductContext,
	) -> Result<crate::platform::HostContactUsernames, truapi::latest::GenericError> {
		self.username_reads.fetch_add(1, Ordering::SeqCst);
		match self.failure {
			Some(reason) => Err(truapi::latest::GenericError { reason: reason.to_string() }),
			None => Ok(crate::platform::HostContactUsernames::Listed {
				usernames: self.usernames.clone(),
			}),
		}
	}
}

/// A picker-capable runtime for `product_id`, with a session unless
/// `connected` is false.
fn contacts_host(
	product_id: &str,
	platform: Arc<StubPlatform>,
	contacts: Option<Arc<dyn crate::platform::ContactsPlatform>>,
	connected: bool,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	contacts_host_with(product_id, platform, contacts, connected, |_, _| {})
}

/// [`contacts_host`] whose connection adapters and product are adjusted by
/// `configure` before the connection is shared.
fn contacts_host_with(
	product_id: &str,
	platform: Arc<StubPlatform>,
	contacts: Option<Arc<dyn crate::platform::ContactsPlatform>>,
	connected: bool,
	configure: impl FnOnce(&mut crate::host_core::ConnectionAdapters, &mut ProductContext),
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, mut product) = runtime_config(product_id);
	let services = RuntimeServices::new(
		platform as Arc<dyn Platform>,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	if let Some(contacts) = contacts {
		services.install_contacts_platform(contacts);
	}
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	configure(&mut adapters, &mut product);
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	if connected {
		install_pairing_session(&host, session_info());
	}
	host
}

fn pick(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<HostContactsPickResponse, CallError<HostContactsPickError>> {
	futures::executor::block_on(Contacts::pick(
		host,
		&CallContext::default(),
		HostContactsPickRequest::V1(v01::HostContactsPickRequest {}),
	))
}

fn usernames(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<HostContactsUsernamesResponse, CallError<HostContactsUsernamesError>> {
	futures::executor::block_on(Contacts::usernames(
		host,
		&CallContext::default(),
		HostContactsUsernamesRequest::V1(v01::HostContactsUsernamesRequest {}),
	))
}

struct AudienceContactsPlatform {
	directory: Arc<StubContactsPlatform>,
	outcome: parking_lot::Mutex<crate::platform::HostContactsPick>,
	selected: parking_lot::Mutex<Vec<Vec<[u8; 32]>>>,
	labels: parking_lot::Mutex<Vec<crate::platform::PlacedContactLabels>>,
	labels_error: parking_lot::Mutex<Option<truapi::latest::HostContactsPlaceLabelsError>>,
	after_lookup: parking_lot::Mutex<Option<Box<dyn FnOnce() + Send>>>,
	after_pick: parking_lot::Mutex<Option<Box<dyn FnOnce() + Send>>>,
	after_labels: parking_lot::Mutex<Option<Box<dyn FnOnce() + Send>>>,
	pick_gate: Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	labels_gate: Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
}

impl AudienceContactsPlatform {
	fn new(accounts: Vec<[u8; 32]>, outcome: crate::platform::HostContactsPick) -> Arc<Self> {
		Arc::new(Self {
			directory: StubContactsPlatform::new(
				accounts,
				crate::platform::HostContactPick::Dismissed,
			),
			outcome: parking_lot::Mutex::new(outcome),
			selected: Default::default(),
			labels: Default::default(),
			labels_error: Default::default(),
			after_lookup: Default::default(),
			after_pick: Default::default(),
			after_labels: Default::default(),
			pick_gate: Default::default(),
			labels_gate: Default::default(),
		})
	}
}

#[async_trait::async_trait]
impl crate::platform::ContactsPlatform for AudienceContactsPlatform {
	async fn contacts(
		&self,
		lookup: &crate::platform::HostContactLookup,
	) -> Result<crate::platform::HostContactMatches, truapi::latest::GenericError> {
		let answer =
			crate::platform::ContactsPlatform::contacts(self.directory.as_ref(), lookup).await;
		if let Some(changed) = self.after_lookup.lock().take() {
			changed();
		}
		answer
	}

	async fn pick_contacts(
		&self,
		_product: &ProductContext,
		selection: crate::platform::ContactSelection,
	) -> Result<crate::platform::HostContactsPick, truapi::latest::GenericError> {
		self.selected.lock().push(selection.selected);
		let gate = self.pick_gate.lock().unwrap().take();
		if let Some(gate) = gate {
			let _ = gate.await;
		}
		if let Some(changed) = self.after_pick.lock().take() {
			changed();
		}
		Ok(self.outcome.lock().clone())
	}

	async fn place_contact_labels(
		&self,
		_product: &ProductContext,
		placed: crate::platform::PlacedContactLabels,
	) -> Result<bool, truapi::latest::HostContactsPlaceLabelsError> {
		self.labels.lock().push(placed);
		let gate = self.labels_gate.lock().unwrap().take();
		if let Some(gate) = gate {
			let _ = gate.await;
		}
		if let Some(changed) = self.after_labels.lock().take() {
			changed();
		}
		match self.labels_error.lock().take() {
			Some(error) => Err(error),
			None => Ok(true),
		}
	}
}

fn pick_many<H: AccountHolder>(
	host: &ProductRuntimeHost<H>,
	selected: Vec<truapi::latest::ContactHandle>,
) -> Result<HostContactsPickManyResponse, CallError<HostContactsPickManyError>> {
	futures::executor::block_on(Contacts::pick_many(
		host,
		&CallContext::default(),
		HostContactsPickManyRequest::V1(truapi::latest::HostContactsPickManyRequest { selected }),
	))
}

fn local_contacts_host(
	contacts: Arc<AudienceContactsPlatform>,
) -> (ProductRuntimeHost<signing_host::WalletAccountHolder>, Arc<SigningHost>) {
	let (host_config, _) = runtime_config("seity.dot");
	let services = RuntimeServices::with_platforms(
		stub_platform() as Arc<dyn Platform>,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
		None,
		Some(contacts),
		None,
	);
	let authority = SigningHost::new(services.clone(), None);
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.unwrap();
	(product_runtime_for(services, authority.clone(), "seity.dot"), authority)
}

fn revoke_contact_authority(authority: &SigningHost, product: Option<&str>) {
	futures::executor::block_on(async {
		if let Some(product) = product {
			authority.clear_product_state(&ProductId::for_test(product)).await.unwrap();
		} else {
			authority.activate_local_session(RootEntropy::new(ENTROPY)).await.unwrap();
		}
	});
}

#[test]
fn local_contact_selection_preserves_directory_and_authority_fences() {
	for revoked_product in [Some("other.dot"), Some("seity.dot"), None] {
		let account = [10; 32];
		let contacts = AudienceContactsPlatform::new(
			vec![account],
			crate::platform::HostContactsPick::Picked { accounts: vec![account] },
		);
		let (host, authority) = local_contacts_host(contacts.clone());
		let (_, handles) = host.contacts_picker().unwrap();
		let handle = truapi::latest::ContactHandle { bytes: handles.mint(&account) };
		let (release, gate) = futures::channel::oneshot::channel();
		*contacts.pick_gate.lock().unwrap() = Some(gate);
		let cx = CallContext::default();
		let mut call = Box::pin(Contacts::pick_many(
			&host,
			&cx,
			HostContactsPickManyRequest::V1(truapi::latest::HostContactsPickManyRequest {
				selected: vec![],
			}),
		));
		assert!(call.as_mut().now_or_never().is_none());
		revoke_contact_authority(&authority, revoked_product);
		release.send(()).unwrap();
		let result = futures::executor::block_on(call);
		if revoked_product == Some("other.dot") {
			// Product clearing also invalidates the shared contact directory.
			// Retry that selection, but do not report the account disconnected.
			assert!(matches!(
				result,
				Err(CallError::Domain(HostContactsPickManyError::V1(
					truapi::latest::HostContactsPickManyError::Unknown { .. }
				)))
			));
			assert_eq!(
				host.connection.services.contact_handle_cache.get(&handle.bytes, &handles),
				None
			);
			let HostContactsPickManyResponse::V1(response) = pick_many(&host, vec![]).unwrap();
			assert_eq!(
				response.outcome,
				truapi::latest::ContactPickManyOutcome::Picked { handles: vec![handle] }
			);
			assert_eq!(
				host.connection.services.contact_handle_cache.get(&handle.bytes, &handles),
				Some(account)
			);
		} else {
			assert_eq!(
				result,
				Err(CallError::Domain(HostContactsPickManyError::V1(
					truapi::latest::HostContactsPickManyError::NotConnected,
				)))
			);
			assert_eq!(
				host.connection.services.contact_handle_cache.get(&handle.bytes, &handles),
				None
			);
		}
	}
}

#[test]
fn local_contact_cancellation_drops_the_picker_without_hiding_revocation() {
	for revoked_product in [Some("other.dot"), Some("seity.dot"), None] {
		let account = [10; 32];
		let contacts = AudienceContactsPlatform::new(
			vec![account],
			crate::platform::HostContactsPick::Picked { accounts: vec![account] },
		);
		let (host, authority) = local_contacts_host(contacts.clone());
		let (_, handles) = host.contacts_picker().unwrap();
		let handle = handles.mint(&account);
		let (release, gate) = futures::channel::oneshot::channel();
		*contacts.pick_gate.lock().unwrap() = Some(gate);
		let cx = CallContext::default();
		let mut call = Box::pin(Contacts::pick_many(
			&host,
			&cx,
			HostContactsPickManyRequest::V1(truapi::latest::HostContactsPickManyRequest {
				selected: vec![],
			}),
		));
		assert!(call.as_mut().now_or_never().is_none());
		revoke_contact_authority(&authority, revoked_product);
		cx.cancel().cancel();
		let result = futures::executor::block_on(call);
		let expected = if revoked_product == Some("other.dot") {
			truapi::latest::HostContactsPickManyError::Unknown {
				reason: "contact selection interrupted".into(),
			}
		} else {
			truapi::latest::HostContactsPickManyError::NotConnected
		};
		assert_eq!(result, Err(CallError::Domain(HostContactsPickManyError::V1(expected))));
		assert!(release.send(()).is_err(), "cancellation must drop the pending picker");
		assert_eq!(host.connection.services.contact_handle_cache.get(&handle, &handles), None);
	}
}

#[test]
fn local_contact_labels_withdraw_on_product_or_directory_revocation() {
	for revoked_product in [Some("other.dot"), Some("seity.dot"), None] {
		let account = [10; 32];
		let contacts = AudienceContactsPlatform::new(
			vec![account],
			crate::platform::HostContactsPick::Dismissed,
		);
		let (host, authority) = local_contacts_host(contacts.clone());
		let (_, handles) = host.contacts_picker().unwrap();
		let (release, gate) = futures::channel::oneshot::channel();
		*contacts.labels_gate.lock().unwrap() = Some(gate);
		let rect = truapi::latest::AvatarRect { x: 0, y: 0, width: 180, height: 24 };
		let cx = CallContext::default();
		let mut call = Box::pin(Contacts::place_labels(
			&host,
			&cx,
			HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
				surface_width: 300,
				surface_height: 200,
				slots: vec![truapi::latest::ContactLabelSlot {
					slot: 0,
					handle: truapi::latest::ContactHandle { bytes: handles.mint(&account) },
					rect,
					clip: rect,
				}],
			}),
		));
		assert!(call.as_mut().now_or_never().is_none());
		revoke_contact_authority(&authority, revoked_product);
		release.send(()).unwrap();
		let result = futures::executor::block_on(call);
		if revoked_product == Some("other.dot") {
			assert!(matches!(
				result,
				Err(CallError::Domain(HostContactsPlaceLabelsError::V1(
					truapi::latest::HostContactsPlaceLabelsError::Unknown { .. }
				)))
			));
		} else {
			assert_eq!(
				result,
				Err(CallError::Domain(HostContactsPlaceLabelsError::V1(
					truapi::latest::HostContactsPlaceLabelsError::NotConnected,
				)))
			);
		}
		assert!(contacts.labels.lock().last().unwrap().labels.is_empty());
	}
}

#[test]
fn multi_picker_preserves_confirmed_empty_and_dismissed_outcomes() {
	use crate::platform::HostContactsPick;
	use truapi::latest::ContactPickManyOutcome;
	let contacts = AudienceContactsPlatform::new(
		vec![[10; 32]],
		HostContactsPick::Picked { accounts: vec![] },
	);
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	for (answer, expected) in [
		(
			HostContactsPick::Picked { accounts: vec![] },
			ContactPickManyOutcome::Picked { handles: vec![] },
		),
		(HostContactsPick::Dismissed, ContactPickManyOutcome::Dismissed),
		(HostContactsPick::NoContacts, ContactPickManyOutcome::NoContacts),
	] {
		*contacts.outcome.lock() = answer;
		assert_eq!(
			pick_many(&host, vec![]),
			Ok(HostContactsPickManyResponse::V1(truapi::latest::HostContactsPickManyResponse {
				outcome: expected
			},))
		);
	}
}

#[test]
fn multi_picker_rejects_unresolved_or_oversized_initial_audiences_without_opening() {
	let account = [10; 32];
	let contacts =
		AudienceContactsPlatform::new(vec![account], crate::platform::HostContactsPick::Dismissed);
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	let (_, handles) = host.contacts_picker().unwrap();
	let known = truapi::latest::ContactHandle { bytes: handles.mint(&account) };
	let missing = truapi::latest::ContactHandle { bytes: handles.mint(&[11; 32]) };
	for selected in [vec![known, missing], vec![known; 257]] {
		assert_eq!(
			pick_many(&host, selected),
			Err(CallError::Domain(HostContactsPickManyError::V1(
				truapi::latest::HostContactsPickManyError::InvalidSelection,
			)))
		);
	}
	assert!(contacts.selected.lock().is_empty());
}

#[test]
fn multi_picker_deduplicates_and_returns_only_wallet_scoped_handles() {
	let account = [10; 32];
	let contacts = AudienceContactsPlatform::new(
		vec![account],
		crate::platform::HostContactsPick::Picked { accounts: vec![account, account] },
	);
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	let (_, handles) = host.contacts_picker().unwrap();
	let handle = truapi::latest::ContactHandle { bytes: handles.mint(&account) };
	assert_eq!(
		pick_many(&host, vec![handle, handle]),
		Ok(HostContactsPickManyResponse::V1(truapi::latest::HostContactsPickManyResponse {
			outcome: truapi::latest::ContactPickManyOutcome::Picked { handles: vec![handle] },
		},))
	);
	assert_eq!(*contacts.selected.lock(), vec![vec![account]]);
	assert_ne!(handle.bytes, account);
}

#[test]
fn multi_picker_rejects_lookup_invalidation_and_session_change_during_confirmation() {
	let account = [10; 32];
	let contacts = AudienceContactsPlatform::new(
		vec![account],
		crate::platform::HostContactsPick::Picked { accounts: vec![account] },
	);
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	let (_, handles) = host.contacts_picker().unwrap();
	let handle = truapi::latest::ContactHandle { bytes: handles.mint(&account) };
	let cache = host.connection.services.contact_handle_cache.clone();
	*contacts.after_lookup.lock() = Some(Box::new(move || cache.clear()));
	assert!(matches!(
		pick_many(&host, vec![handle]),
		Err(CallError::Domain(HostContactsPickManyError::V1(
			truapi::latest::HostContactsPickManyError::Unknown { .. }
		)))
	));
	assert!(contacts.selected.lock().is_empty());
	let session = host.test_session_state();
	*contacts.after_pick.lock() = Some(Box::new(move || session.clear_session()));
	assert_eq!(
		pick_many(&host, vec![]),
		Err(CallError::Domain(HostContactsPickManyError::V1(
			truapi::latest::HostContactsPickManyError::NotConnected,
		)))
	);
	assert_eq!(host.connection.services.contact_handle_cache.get(&handle.bytes, &handles), None);
}

#[test]
fn multi_picker_cancellation_cannot_confirm_a_late_selection() {
	let account = [10; 32];
	let contacts = AudienceContactsPlatform::new(
		vec![account],
		crate::platform::HostContactsPick::Picked { accounts: vec![account] },
	);
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	let cx = CallContext::default();
	let cancel = cx.cancel().clone();
	*contacts.after_pick.lock() = Some(Box::new(move || cancel.cancel()));
	assert!(matches!(
		futures::executor::block_on(Contacts::pick_many(
			&host,
			&cx,
			HostContactsPickManyRequest::V1(truapi::latest::HostContactsPickManyRequest {
				selected: vec![]
			}),
		)),
		Err(CallError::Domain(HostContactsPickManyError::V1(
			truapi::latest::HostContactsPickManyError::Unknown { .. }
		)))
	));
}

#[test]
fn contact_labels_need_no_profile_grant_and_hide_missing_contact_availability() {
	let account = [10; 32];
	let contacts =
		AudienceContactsPlatform::new(vec![account], crate::platform::HostContactsPick::Dismissed);
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	let (_, handles) = host.contacts_picker().unwrap();
	let rect = truapi::latest::AvatarRect { x: 0, y: 0, width: 180, height: 24 };
	let request = |account| {
		HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
			surface_width: 300,
			surface_height: 200,
			slots: vec![truapi::latest::ContactLabelSlot {
				slot: 0,
				handle: truapi::latest::ContactHandle { bytes: handles.mint(&account) },
				rect,
				clip: rect,
			}],
		})
	};
	let place = |request| {
		futures::executor::block_on(Contacts::place_labels(&host, &CallContext::default(), request))
	};
	let known = place(request(account));
	let missing = place(request([11; 32]));
	assert_eq!(
		known,
		Ok(HostContactsPlaceLabelsResponse::V1(truapi::latest::HostContactsPlaceLabelsResponse {}))
	);
	assert_eq!(known, missing);
	assert_eq!(
		*contacts.labels.lock(),
		vec![
			crate::platform::PlacedContactLabels {
				surface_width: 300,
				surface_height: 200,
				labels: vec![crate::platform::PlacedContactLabel {
					slot: 0,
					account,
					rect,
					clip: rect
				}],
			},
			crate::platform::PlacedContactLabels {
				surface_width: 300,
				surface_height: 200,
				labels: vec![]
			},
		]
	);
}

#[test]
fn contact_label_lookup_failure_does_not_clear_the_surface() {
	let mut contacts =
		AudienceContactsPlatform::new(vec![], crate::platform::HostContactsPick::Dismissed);
	Arc::get_mut(&mut contacts).unwrap().directory = StubContactsPlatform::failing("store offline");
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	let rect = truapi::latest::AvatarRect { x: 0, y: 0, width: 180, height: 24 };
	let result = futures::executor::block_on(Contacts::place_labels(
		&host,
		&CallContext::default(),
		HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
			surface_width: 300,
			surface_height: 200,
			slots: vec![truapi::latest::ContactLabelSlot {
				slot: 0,
				handle: truapi::latest::ContactHandle { bytes: [0x42; 32] },
				rect,
				clip: rect,
			}],
		}),
	));
	assert!(matches!(
		result,
		Err(CallError::Domain(HostContactsPlaceLabelsError::V1(
			truapi::latest::HostContactsPlaceLabelsError::Unknown { .. }
		)))
	));
	assert!(contacts.labels.lock().is_empty());
}

#[test]
fn contact_labels_are_cleared_if_the_session_changes_while_drawing() {
	let account = [10; 32];
	let contacts =
		AudienceContactsPlatform::new(vec![account], crate::platform::HostContactsPick::Dismissed);
	let host = contacts_host("seity.dot", stub_platform(), Some(contacts.clone()), true);
	let (_, handles) = host.contacts_picker().unwrap();
	let session = host.test_session_state();
	*contacts.after_labels.lock() = Some(Box::new(move || session.clear_session()));
	let rect = truapi::latest::AvatarRect { x: 0, y: 0, width: 180, height: 24 };
	let result = futures::executor::block_on(Contacts::place_labels(
		&host,
		&CallContext::default(),
		HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
			surface_width: 300,
			surface_height: 200,
			slots: vec![truapi::latest::ContactLabelSlot {
				slot: 0,
				handle: truapi::latest::ContactHandle { bytes: handles.mint(&account) },
				rect,
				clip: rect,
			}],
		}),
	));
	assert_eq!(
		result,
		Err(CallError::Domain(HostContactsPlaceLabelsError::V1(
			truapi::latest::HostContactsPlaceLabelsError::NotConnected,
		)))
	);
	assert_eq!(
		contacts.labels.lock().last(),
		Some(&crate::platform::PlacedContactLabels {
			surface_width: 300,
			surface_height: 200,
			labels: vec![],
		})
	);
}

#[test]
fn contact_label_drawing_failures_are_not_successful_placements() {
	use truapi::latest::HostContactsPlaceLabelsError as Error;
	let contacts =
		AudienceContactsPlatform::new(vec![], crate::platform::HostContactsPick::Dismissed);
	let (host, _) = local_contacts_host(contacts.clone());
	for failure in [
		Error::Unknown { reason: "drawing failed".into() },
		Error::NotConnected,
		Error::Unsupported,
	] {
		*contacts.labels_error.lock() = Some(failure.clone());
		let result = futures::executor::block_on(Contacts::place_labels(
			&host,
			&CallContext::default(),
			HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
				surface_width: 300,
				surface_height: 200,
				slots: vec![],
			}),
		));
		let expected = if failure == Error::Unsupported {
			CallError::Unsupported
		} else {
			CallError::Domain(HostContactsPlaceLabelsError::V1(failure))
		};
		assert_eq!(result, Err(expected));
	}
}

#[test]
fn contact_label_cancellation_withdraws_the_surface_without_disconnecting() {
	let account = [10; 32];
	let contacts =
		AudienceContactsPlatform::new(vec![account], crate::platform::HostContactsPick::Dismissed);
	let (host, _) = local_contacts_host(contacts.clone());
	let (_, handles) = host.contacts_picker().unwrap();
	let cx = CallContext::default();
	let cancel = cx.cancel().clone();
	*contacts.after_labels.lock() = Some(Box::new(move || cancel.cancel()));
	let rect = truapi::latest::AvatarRect { x: 0, y: 0, width: 180, height: 24 };
	let result = futures::executor::block_on(Contacts::place_labels(
		&host,
		&cx,
		HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
			surface_width: 300,
			surface_height: 200,
			slots: vec![truapi::latest::ContactLabelSlot {
				slot: 0,
				handle: truapi::latest::ContactHandle { bytes: handles.mint(&account) },
				rect,
				clip: rect,
			}],
		}),
	));
	assert_eq!(
		result,
		Err(CallError::Domain(HostContactsPlaceLabelsError::V1(
			truapi::latest::HostContactsPlaceLabelsError::Unknown {
				reason: "contact labels interrupted".into(),
			},
		))),
	);
	let labels = contacts.labels.lock();
	assert_eq!(labels.len(), 2);
	assert_eq!(labels[0].labels.len(), 1);
	assert!(labels[1].labels.is_empty());
}

/// A connected runtime with a host-owned contact directory.
fn host_with_contacts(
	product_id: &str,
	contacts: Arc<dyn crate::platform::ContactsPlatform>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, product) = runtime_config(product_id);
	let services = RuntimeServices::with_platforms(
		stub_platform() as Arc<dyn Platform>,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
		None,
		Some(contacts),
		None,
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());
	host
}

/// A host that serves no picker.
struct PickerlessContactsPlatform;

#[async_trait::async_trait]
impl crate::platform::ContactsPlatform for PickerlessContactsPlatform {}

#[test]
fn a_host_without_a_picker_reports_unsupported() {
	// `pick_contact` is defaulted. The default is truthful: a product learns
	// the picker will never work here, rather than a dismissal it would keep
	// retrying.
	let host = host_with_contacts("voting.dot", Arc::new(PickerlessContactsPlatform));

	assert_eq!(pick(&host).unwrap_err(), CallError::Unsupported);
	assert_eq!(
		futures::executor::block_on(Contacts::place_labels(
			&host,
			&CallContext::default(),
			HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
				surface_width: 300,
				surface_height: 200,
				slots: vec![],
			}),
		)),
		Err(CallError::Unsupported),
	);
}

#[test]
fn workers_cannot_place_contact_labels_even_when_the_host_supports_them() {
	let contacts =
		AudienceContactsPlatform::new(vec![], crate::platform::HostContactsPick::Dismissed);
	let host = contacts_host_with(
		"seity.dot",
		stub_platform(),
		Some(contacts.clone()),
		true,
		|_, product| product.execution_kind = crate::platform::ExecutableKind::Worker,
	);
	assert_eq!(
		futures::executor::block_on(Contacts::place_labels(
			&host,
			&CallContext::default(),
			HostContactsPlaceLabelsRequest::V1(truapi::latest::HostContactsPlaceLabelsRequest {
				surface_width: 300,
				surface_height: 200,
				slots: vec![],
			}),
		)),
		Err(CallError::Denied),
	);
	assert!(contacts.labels.lock().is_empty());
}

#[test]
fn contacts_pick_without_a_platform_is_unsupported() {
	// No picker means no overlay, and nothing to ask the user.
	let host = contacts_host("voting.dot", stub_platform(), None, true);
	assert_eq!(pick(&host).unwrap_err(), CallError::Unsupported);
}

#[test]
fn contacts_pick_without_a_session_reports_not_connected() {
	let host = contacts_host(
		"voting.dot",
		stub_platform(),
		Some(StubContactsPlatform::picking([10u8; 32])),
		false,
	);

	assert_eq!(
		pick(&host).unwrap_err(),
		CallError::Domain(HostContactsPickError::V1(v01::HostContactsPickError::NotConnected))
	);
}

#[test]
fn contacts_pick_never_prompts_for_a_permission() {
	// The user's selection is the consent, so there is no grant to request
	// and nothing persisted per product.
	let platform = stub_platform();
	let host = contacts_host(
		"voting.dot",
		platform.clone(),
		Some(StubContactsPlatform::picking([10u8; 32])),
		true,
	);

	pick(&host).expect("the picker opens");

	assert!(
		platform
			.device_permission_requests
			.lock()
			.expect("device permission list mutex poisoned")
			.is_empty(),
		"a user-mediated picker must not also request a permission"
	);
}

#[test]
fn contacts_pick_tells_the_host_which_product_is_asking() {
	// The host draws the overlay, so it has to be able to name the caller.
	let contacts = StubContactsPlatform::picking([10u8; 32]);
	let host = contacts_host("voting.dot", stub_platform(), Some(contacts.clone()), true);

	pick(&host).expect("the picker opens");

	assert_eq!(
		*contacts.asked_for.lock().expect("asked_for mutex poisoned"),
		vec!["voting.dot".to_string()]
	);
}

#[test]
fn the_handle_is_derived_from_the_sessions_secret_entropy_source() {
	// The security property of the whole design, pinned end to end: the
	// handle a product receives must be the one derived from this session's
	// root entropy source. Keying on anything public (session.public_key is
	// published on chain) or on a constant would satisfy every other test
	// here, so this is the only thing standing between the design and a
	// handle an adversary can recompute.
	let account = [10u8; 32];
	let host = contacts_host(
		"voting.dot",
		stub_platform(),
		Some(StubContactsPlatform::picking(account)),
		true,
	);

	let HostContactsPickResponse::V1(response) = pick(&host).expect("the picker opens");
	let v01::ContactPickOutcome::Picked { handle } = response.outcome else {
		panic!("the user picked someone");
	};
	let handle = handle.bytes;

	let source = session_info()
		.root_entropy_source
		.expect("the test session carries an entropy source");
	let voting = ProductId::for_test("voting.dot");
	let key_from = |source: &[u8; 32]| {
		crate::runtime::contacts::product_handle_key(
			&crate::runtime::contacts::user_handle_key(source),
			&voting,
		)
	};
	let expected = crate::runtime::contacts::contact_handle(&key_from(&source), &account);
	assert_eq!(handle, expected, "the handle must key on the session's root entropy source");
	// And is not what the public alternatives would have produced.
	for public in [session_info().public_key, [0u8; 32]] {
		assert_ne!(
			handle,
			crate::runtime::contacts::contact_handle(&key_from(&public), &account),
			"the handle must not be derivable from public material"
		);
	}
}

#[test]
fn contacts_pick_returns_a_handle_and_never_the_account() {
	let account = [10u8; 32];
	let host = contacts_host(
		"voting.dot",
		stub_platform(),
		Some(StubContactsPlatform::picking(account)),
		true,
	);

	let HostContactsPickResponse::V1(response) = pick(&host).expect("the picker opens");
	let v01::ContactPickOutcome::Picked { handle } = response.outcome else {
		panic!("the user picked someone");
	};
	assert_ne!(handle.bytes, account, "the account must not be passed through as the handle");
}

#[test]
fn a_dismissal_an_empty_list_and_no_picker_are_three_answers() {
	// The distinction a product acts on: retry a dismissal, do not retry an
	// empty list, and never retry a host that has no picker.
	let dismissed = contacts_host(
		"voting.dot",
		stub_platform(),
		Some(StubContactsPlatform::dismissing()),
		true,
	);
	let HostContactsPickResponse::V1(response) =
		pick(&dismissed).expect("a dismissal is not an error");
	assert_eq!(response.outcome, v01::ContactPickOutcome::Dismissed);

	let empty =
		contacts_host("voting.dot", stub_platform(), Some(StubContactsPlatform::empty()), true);
	let HostContactsPickResponse::V1(response) =
		pick(&empty).expect("an empty list is not an error");
	assert_eq!(response.outcome, v01::ContactPickOutcome::NoContacts);

	let no_picker = contacts_host(
		"voting.dot",
		stub_platform(),
		Some(StubContactsPlatform::without_a_picker()),
		true,
	);
	assert_eq!(pick(&no_picker).unwrap_err(), CallError::Unsupported);
}

#[test]
fn the_host_answers_an_empty_list_itself() {
	// The core never sees the list, so emptiness is the host's to report: the
	// picker is asked, and its `NoContacts` reaches the product as is.
	let contacts = StubContactsPlatform::empty();
	let host = contacts_host("voting.dot", stub_platform(), Some(contacts.clone()), true);

	let HostContactsPickResponse::V1(response) = pick(&host).expect("the call succeeds");
	assert_eq!(response.outcome, v01::ContactPickOutcome::NoContacts);
	assert_eq!(
		*contacts.asked_for.lock().expect("asked_for mutex poisoned"),
		vec!["voting.dot".to_string()]
	);
}

#[test]
fn contacts_pick_maps_a_platform_failure_to_unknown() {
	let host = contacts_host(
		"voting.dot",
		stub_platform(),
		Some(StubContactsPlatform::failing("overlay unavailable")),
		true,
	);

	assert_eq!(
		pick(&host).unwrap_err(),
		CallError::Domain(HostContactsPickError::V1(v01::HostContactsPickError::Unknown {
			reason: "overlay unavailable".to_string(),
		}))
	);
}

#[test]
fn contacts_usernames_returns_the_hosts_list_to_the_game_product() {
	// Given
	let host = contacts_host(
		"dim2.dot",
		stub_platform(),
		Some(StubContactsPlatform::listing(&["alice", "bob"])),
		true,
	);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		response,
		Ok(HostContactsUsernamesResponse::V1(v01::HostContactsUsernamesResponse {
			usernames: vec!["alice".to_string(), "bob".to_string()],
		}))
	);
}

#[test]
fn contacts_usernames_is_unsupported_for_a_product_that_is_not_the_game() {
	// Given
	let contacts = StubContactsPlatform::listing(&["alice", "bob"]);
	let host = contacts_host("voting.dot", stub_platform(), Some(contacts.clone()), true);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		(response, contacts.username_reads.load(Ordering::SeqCst)),
		(Err(CallError::Unsupported), 0)
	);
}

#[test]
fn contacts_usernames_is_unsupported_for_a_signed_out_product_that_is_not_the_game() {
	// Given
	let contacts = StubContactsPlatform::listing(&["alice", "bob"]);
	let host = contacts_host("voting.dot", stub_platform(), Some(contacts.clone()), false);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		(response, contacts.username_reads.load(Ordering::SeqCst)),
		(Err(CallError::Unsupported), 0)
	);
}

#[test]
fn contacts_usernames_is_unsupported_for_the_other_trusted_products() {
	// Given
	let contacts = StubContactsPlatform::listing(&["alice", "bob"]);
	let hosts = ["peopl.dot", "stash.dot"]
		.map(|product_id| contacts_host(product_id, stub_platform(), Some(contacts.clone()), true));

	// When
	let responses = hosts.each_ref().map(usernames);

	// Then
	assert_eq!(
		(responses, contacts.username_reads.load(Ordering::SeqCst)),
		([Err(CallError::Unsupported), Err(CallError::Unsupported)], 0)
	);
}

#[test]
fn contacts_usernames_without_a_platform_is_unsupported() {
	// Given
	let host = contacts_host("dim2.dot", stub_platform(), None, true);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(response, Err(CallError::Unsupported));
}

#[test]
fn contacts_usernames_signed_out_without_a_platform_is_unsupported() {
	// Given
	let host = contacts_host("dim2.dot", stub_platform(), None, false);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(response, Err(CallError::Unsupported));
}

#[test]
fn a_host_that_does_not_list_usernames_reports_unsupported() {
	// Given
	let host = host_with_contacts("dim2.dot", Arc::new(PickerlessContactsPlatform));

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(response, Err(CallError::Unsupported));
}

#[test]
fn contacts_usernames_with_no_contacts_is_an_empty_list() {
	// Given
	let host =
		contacts_host("dim2.dot", stub_platform(), Some(StubContactsPlatform::listing(&[])), true);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		response,
		Ok(HostContactsUsernamesResponse::V1(v01::HostContactsUsernamesResponse {
			usernames: Vec::new(),
		}))
	);
}

#[test]
fn contacts_usernames_leaves_out_a_contact_without_a_username() {
	// Given
	let host = contacts_host(
		"dim2.dot",
		stub_platform(),
		Some(StubContactsPlatform::listing(&["alice", "", "bob.07"])),
		true,
	);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		response,
		Ok(HostContactsUsernamesResponse::V1(v01::HostContactsUsernamesResponse {
			usernames: vec!["alice".to_string(), "bob.07".to_string()],
		}))
	);
}

#[test]
fn contacts_usernames_leaves_out_a_name_that_is_not_a_bare_dotns_label() {
	// Given
	let host = contacts_host(
		"dim2.dot",
		stub_platform(),
		Some(StubContactsPlatform::listing(&["alice", "alice.07", "bob.dot", "Alice Smith"])),
		true,
	);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		response,
		Ok(HostContactsUsernamesResponse::V1(v01::HostContactsUsernamesResponse {
			usernames: vec!["alice".to_string(), "alice.07".to_string()],
		}))
	);
}

#[test]
fn contacts_usernames_passes_a_platform_failure_through() {
	// Given
	let host = contacts_host(
		"dim2.dot",
		stub_platform(),
		Some(StubContactsPlatform::failing("contacts store unavailable")),
		true,
	);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		response,
		Err(CallError::Domain(HostContactsUsernamesError::V1(v01::GenericError {
			reason: "contacts store unavailable".to_string(),
		})))
	);
}

#[test]
fn contacts_usernames_without_a_session_reports_no_active_session() {
	// Given
	let contacts = StubContactsPlatform::listing(&["alice"]);
	let host = contacts_host("dim2.dot", stub_platform(), Some(contacts.clone()), false);

	// When
	let response = usernames(&host);

	// Then
	assert_eq!(
		(response, contacts.username_reads.load(Ordering::SeqCst)),
		(
			Err(CallError::Domain(HostContactsUsernamesError::V1(v01::GenericError {
				reason: "No active session".to_string(),
			}))),
			0
		)
	);
}

#[test]
fn contacts_pick_is_available_to_an_app_execution() {
	// Unlike Chat, the picker is not gated on an execution kind.
	let (_, product) = runtime_config("voting.dot");
	assert_eq!(product.execution_kind, crate::platform::ExecutableKind::App);

	let host = contacts_host(
		"voting.dot",
		stub_platform(),
		Some(StubContactsPlatform::picking([10u8; 32])),
		true,
	);
	let HostContactsPickResponse::V1(response) =
		pick(&host).expect("an app product may open the picker");
	std::assert_matches!(response.outcome, v01::ContactPickOutcome::Picked { .. });
}

#[test]
fn two_products_receive_different_handles_for_one_contact() {
	// Products cannot join their users' contacts on the handle.
	let platform = stub_platform();
	let account = [10u8; 32];

	let handle_for = |product_id: &str| {
		let host = contacts_host(
			product_id,
			platform.clone(),
			Some(StubContactsPlatform::picking(account)),
			true,
		);
		let HostContactsPickResponse::V1(response) = pick(&host).expect("the picker opens");
		let v01::ContactPickOutcome::Picked { handle } = response.outcome else {
			panic!("the user picked someone");
		};
		handle
	};

	assert_ne!(handle_for("voting.dot"), handle_for("games.dot"));
}

/// Records which `ChatPlatform` methods the runtime actually reached.
#[derive(Default)]
struct RecordingChatPlatform {
	registered_bots: Mutex<Vec<String>>,
	created_rooms: Mutex<Vec<String>>,
	posted_rooms: Mutex<Vec<String>>,
	posted_payloads: Mutex<Vec<v01::ChatMessageContent>>,
	posted_alts: Mutex<Vec<Option<String>>>,
	room_footers: Mutex<Vec<(String, truapi::latest::ChatRoomFooter)>>,
	bot_rooms: Vec<String>,
}

#[async_trait::async_trait]
impl crate::platform::ChatPlatform for RecordingChatPlatform {
	async fn create_chat_room(
		&self,
		_product: &ProductContext,
		room_id: String,
		_request: truapi::latest::HostChatCreateRoomRequest,
	) -> Result<truapi::latest::ChatRoomRegistrationStatus, truapi::latest::HostChatCreateRoomError>
	{
		self.created_rooms.lock().expect("created rooms mutex poisoned").push(room_id);
		Ok(truapi::latest::ChatRoomRegistrationStatus::New)
	}

	async fn register_chat_bot(
		&self,
		_product: &ProductContext,
		request: truapi::latest::HostChatRegisterBotRequest,
	) -> Result<truapi::latest::HostChatRegisterBotResponse, truapi::latest::HostChatRegisterBotError>
	{
		self.registered_bots
			.lock()
			.expect("registered bots mutex poisoned")
			.push(request.bot_id);
		Ok(truapi::latest::HostChatRegisterBotResponse {
			status: v01::ChatBotRegistrationStatus::New,
		})
	}

	async fn post_chat_message(
		&self,
		_product: &ProductContext,
		request: truapi::latest::HostChatPostMessageRequest,
	) -> Result<truapi::latest::HostChatPostMessageResponse, truapi::latest::HostChatPostMessageError>
	{
		self.posted_rooms
			.lock()
			.expect("posted rooms mutex poisoned")
			.push(request.room_id);
		self.posted_payloads
			.lock()
			.expect("posted payloads mutex poisoned")
			.push(request.payload);
		self.posted_alts.lock().expect("posted alts mutex poisoned").push(request.alt);
		Ok(truapi::latest::HostChatPostMessageResponse { message_id: "message-id".to_string() })
	}

	async fn set_chat_room_footer(
		&self,
		_product: &ProductContext,
		request: truapi::latest::HostChatSetRoomFooterRequest,
	) -> Result<(), truapi::latest::GenericError> {
		self.room_footers
			.lock()
			.expect("room footers mutex poisoned")
			.push((request.room_id, request.footer));
		Ok(())
	}

	fn subscribe_chat_rooms(
		&self,
		_product: &ProductContext,
	) -> futures::stream::BoxStream<
		'static,
		Result<truapi::latest::HostChatListSubscribeItem, truapi::latest::GenericError>,
	> {
		let bot_rooms = self.bot_rooms.iter().map(|room_id| v01::ChatRoom {
			room_id: room_id.clone(),
			participating_as: v01::ChatRoomParticipation::Bot,
		});
		let rooms = self
			.created_rooms
			.lock()
			.expect("created rooms mutex poisoned")
			.iter()
			.map(|room_id| v01::ChatRoom {
				room_id: room_id.clone(),
				participating_as: v01::ChatRoomParticipation::RoomHost,
			})
			.chain(bot_rooms)
			.collect();
		Box::pin(futures::stream::iter([Ok(truapi::latest::HostChatListSubscribeItem { rooms })]))
	}

	async fn chat_room(
		&self,
		_product: &ProductContext,
		room_id: String,
	) -> Result<crate::platform::ChatRoomState, truapi::latest::GenericError> {
		let created = self
			.created_rooms
			.lock()
			.expect("created rooms mutex poisoned")
			.contains(&room_id);
		Ok(if created {
			crate::platform::ChatRoomState::Hosted {
				config: truapi::latest::ChatRoomConfig::default(),
			}
		} else if self.bot_rooms.contains(&room_id) {
			crate::platform::ChatRoomState::Bot
		} else {
			crate::platform::ChatRoomState::Unknown
		})
	}
}

/// A request whose statement never went out is not on the channel, so a
/// `Cancel` for it would replace whatever older request is there instead.
#[test]
fn a_request_withdrawn_before_it_is_submitted_sends_no_cancel() {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		sign_raw_confirmed: true,
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "own-sub-unsent"),
			subscribe_ack_frame("truapi:2", "peer-sub-unsent"),
		],
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session);
	let cancel = truapi::CancellationToken::default();
	cancel.cancel();
	let cx = CallContext::with_parts("sign-raw-unsent".to_string(), cancel);
	let request = HostSignRawRequest::V1(v01::HostSignRawRequest {
		account: account_id("myapp.dot", 0),
		payload: raw_payload(),
	});

	futures::executor::block_on(host.sign_raw(&cx, request)).unwrap_err();
	// Long enough for a spawned `Cancel` to have been submitted.
	std::thread::sleep(std::time::Duration::from_millis(200));

	assert_eq!(recorded_rpc_method_count(&platform.sent_rpc, SUBMIT_STATEMENT_METHOD), 0);
}

/// A call that ignores a withdrawal is dropped after a two-second grace.
/// People's connection can take half a minute to open, while the host redials
/// or the genesis check waits out a halted chain, so the wait for it watches
/// the withdrawal and the product is answered at once. The call is polled by
/// hand, so it has to end in the poll after the withdrawal, before any grace
/// could pass: the error alone reads the same either way.
#[test]
fn a_request_withdrawn_while_people_connects_is_answered_at_once() {
	let platform = Arc::new(StubPlatform {
		sign_raw_confirmed: true,
		chain_connect_pending: true,
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("sign-raw-connecting".to_string(), cancel.clone());
	let request = HostSignRawRequest::V1(v01::HostSignRawRequest {
		account: account_id("myapp.dot", 0),
		payload: raw_payload(),
	});
	let mut call = Box::pin(host.sign_raw(&cx, request));
	let dialled = || {
		assert!(call.as_mut().now_or_never().is_none(), "the call waits for People");
		!platform.chain_connects.lock().unwrap().is_empty()
	};
	wait_until(dialled, "People is dialled");

	cancel.cancel();
	let answer = call.as_mut().now_or_never();

	let Some(Err(CallError::Domain(HostSignRawError::V1(v01::HostSignPayloadError::Unknown {
		reason,
	})))) = answer
	else {
		panic!("expected the call to end on the withdrawal at once, got {answer:?}");
	};
	assert!(
		reason.contains("cancelled") && reason.contains("sign-raw-connecting"),
		"expected the withdrawal of this call, got {reason}"
	);
	assert_eq!(
		platform.chain_connects.lock().unwrap().clone(),
		vec![dot_test_stack().chains().people],
		"the call was waiting on People"
	);
}

/// `message_id`s every `Cancel` this host has published names, oldest first.
pub fn withdrawn_requests(platform: &Arc<StubPlatform>, session: &SessionInfo) -> Vec<String> {
	submitted_remote_messages(platform, session)
		.into_iter()
		.filter_map(|message| match message.data {
			RemoteMessageData::V1(v1::RemoteMessage::Cancel(withdrawal)) => {
				Some(withdrawal.message_id)
			},
			_ => None,
		})
		.collect()
}

#[test]
fn chat_post_message_screens_content_before_it_reaches_a_host() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());

	let post = |payload: v01::ChatMessageContent| {
		futures::executor::block_on(Chat::post_message(
			&host,
			&CallContext::default(),
			HostChatPostMessageRequest::V1(v01::HostChatPostMessageRequest {
				room_id: "support".to_string(),
				payload,
			}),
		))
	};

	// The screen runs at this entrypoint, not only in the helper: a host
	// must never be handed a scheme it would fetch or open.
	let rejected = post(v01::ChatMessageContent::File(v01::ChatFile {
		url: "javascript:alert(document.cookie)".to_string(),
		file_name: "f".to_string(),
		mime_type: "text/plain".to_string(),
		size_bytes: 1,
		text: None,
	}))
	.expect_err("a javascript: file url must not reach the host");
	std::assert_matches!(
		rejected,
		CallError::Domain(HostChatPostMessageError::V1(
			v01::HostChatPostMessageError::Unknown { .. }
		))
	);

	// A body over budget reports the size variant the protocol declares.
	let too_large = post(v01::ChatMessageContent::Text {
		text: "x".repeat(crate::platform::CHAT_BODY_MAX_BYTES + 1),
	})
	.expect_err("an over-budget body must not reach the host");
	std::assert_matches!(
		too_large,
		CallError::Domain(HostChatPostMessageError::V1(
			v01::HostChatPostMessageError::MessageTooLarge
		))
	);

	// The payload arm of the size variant, which the body arm does not cover.
	let big_payload = post(v01::ChatMessageContent::Custom(v01::ChatCustomMessage {
		message_type: "vote".to_string(),
		payload: vec![0; crate::platform::CHAT_CUSTOM_PAYLOAD_MAX_BYTES + 1],
	}))
	.expect_err("an over-budget custom payload must not reach the host");
	std::assert_matches!(
		big_payload,
		CallError::Domain(HostChatPostMessageError::V1(
			v01::HostChatPostMessageError::MessageTooLarge
		))
	);

	// An over-long room id is not an over-large message.
	let long_room = futures::executor::block_on(Chat::post_message(
		&host,
		&CallContext::default(),
		HostChatPostMessageRequest::V1(v01::HostChatPostMessageRequest {
			room_id: "r".repeat(crate::platform::CHAT_FIELD_MAX_BYTES + 1),
			payload: v01::ChatMessageContent::Text { text: "hi".to_string() },
		}),
	))
	.expect_err("an over-long room id must be rejected");
	std::assert_matches!(
		long_room,
		CallError::Domain(HostChatPostMessageError::V1(
			v01::HostChatPostMessageError::Unknown { .. }
		))
	);

	assert!(
		chat_platform
			.posted_rooms
			.lock()
			.expect("posted rooms mutex poisoned")
			.is_empty(),
		"nothing rejected may reach the host"
	);

	// The validated value is what the host receives, not the arriving one:
	// running the screen and discarding its result would pass every
	// rejection assertion above.
	post(v01::ChatMessageContent::Reaction(v01::ChatReaction {
		message_id: "  cafe\u{301}  ".to_string(),
		emoji: "\u{1f3b2}".to_string(),
	}))
	.expect("a normalizable reaction is accepted");
	post(v01::ChatMessageContent::File(v01::ChatFile {
		url: "https://example.invalid".to_string(),
		file_name: "f".to_string(),
		mime_type: "text/plain".to_string(),
		size_bytes: 1,
		text: None,
	}))
	.expect("a resolvable file url is accepted");
	assert_eq!(
		chat_platform
			.posted_payloads
			.lock()
			.expect("posted payloads mutex poisoned")
			.as_slice(),
		&[
			v01::ChatMessageContent::Reaction(v01::ChatReaction {
				message_id: "caf\u{e9}".to_string(),
				emoji: "\u{1f3b2}".to_string(),
			}),
			v01::ChatMessageContent::File(v01::ChatFile {
				url: "https://example.invalid/".to_string(),
				file_name: "f".to_string(),
				mime_type: "text/plain".to_string(),
				size_bytes: 1,
				text: None,
			}),
		]
	);
}

#[test]
fn a_room_footer_reaches_the_host_for_the_room_the_product_created() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform {
		bot_rooms: vec!["guest".to_string()],
		..Default::default()
	});
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());

	let created = futures::executor::block_on(Chat::create_room(
		&host,
		&CallContext::default(),
		HostChatCreateRoomRequest::V2(v02::HostChatCreateRoomRequest {
			room_id_source: "cafe".to_string(),
			name: "Cafe".to_string(),
			icon: None,
			config: Default::default(),
		}),
	))
	.expect("create_room accepts the room");
	let HostChatCreateRoomResponse::V2(created) = created else {
		panic!("a V2 request gets a V2 answer, got {created:?}");
	};

	// The host stored the room under the id of the answer, so the footer must
	// reach the host under that id.
	futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V1(v01::HostChatSetRoomFooterRequest {
			room_id: created.room_id.clone(),
			footer: v01::ChatRoomFooter::Empty,
		}),
	))
	.expect("set_room_footer accepts the id that create_room returned");

	// The source is the product's own name for the room, not its id.
	let by_source = futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V1(v01::HostChatSetRoomFooterRequest {
			room_id: "cafe".to_string(),
			footer: v01::ChatRoomFooter::Empty,
		}),
	));
	assert_eq!(
		by_source,
		Err(CallError::Domain(HostChatSetRoomFooterError::V1(
			v01::HostChatSetRoomFooterError::UnknownRoom
		)))
	);

	let rejected = futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V1(v01::HostChatSetRoomFooterRequest {
			room_id: "room\u{202e}".to_string(),
			footer: v01::ChatRoomFooter::Empty,
		}),
	));

	std::assert_matches!(
		rejected,
		Err(CallError::Domain(_)),
		"a bidi room id must be a domain error, got {rejected:?}"
	);

	// A product that never created the room gets a reason it can act on, and
	// the host is never asked to style a room it does not have.
	let unknown = futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V1(v01::HostChatSetRoomFooterRequest {
			room_id: "elsewhere".to_string(),
			footer: v01::ChatRoomFooter::Empty,
		}),
	));
	assert_eq!(
		unknown,
		Err(CallError::Domain(HostChatSetRoomFooterError::V1(
			v01::HostChatSetRoomFooterError::UnknownRoom
		)))
	);

	// The product only takes part in this room as a bot, so the footer is not
	// for it to set.
	let joined = futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V1(v01::HostChatSetRoomFooterRequest {
			room_id: "guest".to_string(),
			footer: v01::ChatRoomFooter::Empty,
		}),
	));
	assert_eq!(
		joined,
		Err(CallError::Domain(HostChatSetRoomFooterError::V1(
			v01::HostChatSetRoomFooterError::UnknownRoom
		)))
	);
	assert_eq!(
		*chat_platform.room_footers.lock().expect("room footers mutex poisoned"),
		[(created.room_id, truapi::latest::ChatRoomFooter::Empty)]
	);
}

#[test]
fn a_card_docks_in_the_footer_of_the_room_the_product_created() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());
	let card = v02::ChatRoomFooter::Card(v01::ChatCustomMessage {
		message_type: "register".to_string(),
		payload: vec![1],
	});

	let created = futures::executor::block_on(Chat::create_room(
		&host,
		&CallContext::default(),
		HostChatCreateRoomRequest::V2(v02::HostChatCreateRoomRequest {
			room_id_source: "room".to_string(),
			name: "Room".to_string(),
			icon: None,
			config: Default::default(),
		}),
	))
	.expect("create_room accepts the room");
	let HostChatCreateRoomResponse::V2(created) = created else {
		panic!("a V2 request gets a V2 answer, got {created:?}");
	};

	futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V2(v02::HostChatSetRoomFooterRequest {
			room_id: created.room_id.clone(),
			footer: card.clone(),
		}),
	))
	.expect("set_room_footer docks the card");

	let unknown = futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V2(v02::HostChatSetRoomFooterRequest {
			room_id: "elsewhere".to_string(),
			footer: card.clone(),
		}),
	));
	assert_eq!(
		unknown,
		Err(CallError::Domain(HostChatSetRoomFooterError::V2(
			v01::HostChatSetRoomFooterError::UnknownRoom
		)))
	);
	assert_eq!(
		*chat_platform.room_footers.lock().expect("room footers mutex poisoned"),
		[(created.room_id, card)]
	);
}

#[test]
fn chat_post_message_screens_the_alt_before_it_reaches_a_host() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());

	let card = || {
		v01::ChatMessageContent::Custom(v01::ChatCustomMessage {
			message_type: "results".to_string(),
			payload: vec![1],
		})
	};
	let post = |payload: v01::ChatMessageContent, alt: Option<String>| {
		futures::executor::block_on(Chat::post_message(
			&host,
			&CallContext::default(),
			HostChatPostMessageRequest::V2(truapi::latest::HostChatPostMessageRequest {
				room_id: "support".to_string(),
				payload,
				alt,
			}),
		))
	};

	// A host lists the alt as it arrives, so it gets the trimmed value, and a
	// blank one is no description at all rather than an empty preview.
	post(card(), Some("  Week 12 results  ".to_string())).expect("a short alt is accepted");
	post(card(), Some("   ".to_string())).expect("a blank alt is accepted");
	post(card(), None).expect("a message without an alt is accepted");
	// Only a custom message needs a description, so a host never sees an alt
	// for any other kind.
	post(v01::ChatMessageContent::Text { text: "hello".to_string() }, Some("Greeting".to_string()))
		.expect("a text message with an alt is accepted");
	post(
		v01::ChatMessageContent::Actions(v01::ChatActions {
			text: None,
			actions: Vec::new(),
			layout: v01::ChatActionLayout::Column,
		}),
		Some("Pick one".to_string()),
	)
	.expect("an action set with an alt is accepted");

	let too_long = post(card(), Some("x".repeat(crate::platform::CHAT_FIELD_MAX_BYTES + 1)))
		.expect_err("an over-long alt must be rejected");
	std::assert_matches!(
		too_long,
		CallError::Domain(HostChatPostMessageError::V2(
			v01::HostChatPostMessageError::Unknown { .. }
		))
	);

	assert_eq!(
		chat_platform.posted_alts.lock().expect("posted alts mutex poisoned").as_slice(),
		&[Some("Week 12 results".to_string()), None, None, None, None]
	);
}

#[test]
fn a_room_source_names_one_room() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());

	// A v0.2 room source is refused rather than rewritten: the decomposed
	// spelling of the precomposed one gets no room of its own, and no answer
	// names a source the product did not write.
	let create = |room_id_source: &str| {
		futures::executor::block_on(Chat::create_room(
			&host,
			&CallContext::default(),
			HostChatCreateRoomRequest::V2(v02::HostChatCreateRoomRequest {
				room_id_source: room_id_source.to_string(),
				name: "Cafe".to_string(),
				icon: None,
				config: Default::default(),
			}),
		))
	};
	let created = create("caf\u{e9}").expect("create_room accepts a source in NFC");
	let HostChatCreateRoomResponse::V2(created) = created else {
		panic!("a V2 request gets a V2 answer, got {created:?}");
	};
	let room_id = ProductId::for_test("chat.dot").chat_room_id("caf\u{e9}");
	assert_eq!(created.room_id, room_id);
	assert_eq!(
		create("cafe\u{301}"),
		Err(CallError::Domain(HostChatCreateRoomError::V2(
			v02::HostChatCreateRoomError::Unknown {
				reason: crate::platform::ChatFieldError::NotCanonical { field: "roomIdSource" }
					.to_string(),
			}
		)))
	);

	// A v0.1 product names its room itself, and keeps the screen it was built
	// against: both spellings resolve one room.
	for room_id in ["caf\u{e9}", "cafe\u{301}"] {
		futures::executor::block_on(Chat::create_room(
			&host,
			&CallContext::default(),
			HostChatCreateRoomRequest::V1(v01::HostChatCreateRoomRequest {
				room_id: room_id.to_string(),
				name: "Cafe".to_string(),
				icon: String::new(),
			}),
		))
		.expect("a v0.1 create_room rewrites its id to NFC");
	}

	futures::executor::block_on(Chat::post_message(
		&host,
		&CallContext::default(),
		HostChatPostMessageRequest::V2(v02::HostChatPostMessageRequest {
			room_id: room_id.clone(),
			payload: v01::ChatMessageContent::Text { text: "hello".to_string() },
			alt: None,
		}),
	))
	.expect("post_message accepts the id that create_room returned");

	let created = chat_platform
		.created_rooms
		.lock()
		.expect("created rooms mutex poisoned")
		.clone();
	let posted = chat_platform.posted_rooms.lock().expect("posted rooms mutex poisoned").clone();
	assert_eq!(created, [room_id.clone(), "caf\u{e9}".to_string(), "caf\u{e9}".to_string()]);
	assert_eq!(posted, [room_id]);

	// create_room screens the same fields register_bot does.
	for (room_id, icon) in [("", ""), ("room\u{202e}", ""), ("room", "javascript:x")] {
		let rejected = futures::executor::block_on(Chat::create_room(
			&host,
			&CallContext::default(),
			HostChatCreateRoomRequest::V1(v01::HostChatCreateRoomRequest {
				room_id: room_id.to_string(),
				name: "Room".to_string(),
				icon: icon.to_string(),
			}),
		));
		std::assert_matches!(
			rejected,
			Err(CallError::Domain(HostChatCreateRoomError::V1(
				v01::HostChatCreateRoomError::Unknown { .. }
			))),
			"{room_id:?}/{icon:?} must be a domain error, got {rejected:?}"
		);
	}
}

#[test]
fn a_room_of_the_earlier_client_keeps_the_id_the_product_gives() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());

	// A product built against the earlier client, as Jollity is: its answer
	// names no room, so its later calls can only name the room by its own id.
	let created = futures::executor::block_on(Chat::create_room(
		&host,
		&CallContext::default(),
		HostChatCreateRoomRequest::V1(v01::HostChatCreateRoomRequest {
			room_id: "jollity".to_string(),
			name: "Jollity".to_string(),
			icon: String::new(),
		}),
	))
	.expect("create_room accepts the room");
	assert_eq!(
		created,
		HostChatCreateRoomResponse::V1(v01::HostChatCreateRoomResponse {
			status: v01::ChatRoomRegistrationStatus::New,
		})
	);

	futures::executor::block_on(Chat::post_message(
		&host,
		&CallContext::default(),
		HostChatPostMessageRequest::V1(v01::HostChatPostMessageRequest {
			room_id: "jollity".to_string(),
			payload: v01::ChatMessageContent::Text { text: "hello".to_string() },
		}),
	))
	.expect("post_message accepts the id the product gave");
	futures::executor::block_on(Chat::set_room_footer(
		&host,
		&CallContext::default(),
		HostChatSetRoomFooterRequest::V1(v01::HostChatSetRoomFooterRequest {
			room_id: "jollity".to_string(),
			footer: v01::ChatRoomFooter::Empty,
		}),
	))
	.expect("set_room_footer finds the room under the id the product gave");

	// The same name as a source makes another room, under the derived id.
	let sourced = futures::executor::block_on(Chat::create_room(
		&host,
		&CallContext::default(),
		HostChatCreateRoomRequest::V2(v02::HostChatCreateRoomRequest {
			room_id_source: "jollity".to_string(),
			name: "Jollity".to_string(),
			icon: None,
			config: Default::default(),
		}),
	))
	.expect("create_room accepts the source");
	let derived = ProductId::for_test("chat.dot").chat_room_id("jollity");
	assert_eq!(
		sourced,
		HostChatCreateRoomResponse::V2(v02::HostChatCreateRoomResponse {
			status: v02::ChatRoomRegistrationStatus::New,
			room_id: derived.clone(),
		})
	);

	assert_eq!(
		*chat_platform.created_rooms.lock().expect("created rooms mutex poisoned"),
		["jollity".to_string(), derived]
	);
	assert_eq!(
		*chat_platform.posted_rooms.lock().expect("posted rooms mutex poisoned"),
		["jollity".to_string()]
	);
	assert_eq!(
		*chat_platform.room_footers.lock().expect("room footers mutex poisoned"),
		[("jollity".to_string(), truapi::latest::ChatRoomFooter::Empty)]
	);
}

#[test]
fn chat_register_bot_rejects_unsafe_product_fields() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product.clone(),
	);
	install_pairing_session(&host, session_info());

	let register = |bot_id: &str, name: &str, icon: &str| {
		futures::executor::block_on(Chat::register_bot(
			&host,
			&CallContext::default(),
			HostChatRegisterBotRequest::V1(v01::HostChatRegisterBotRequest {
				bot_id: bot_id.to_string(),
				name: name.to_string(),
				icon: icon.to_string(),
			}),
		))
	};

	// A rejected field is a domain error naming the field, not the
	// transport-level `Unsupported` that means "this host has no Chat".
	for (bot_id, name, icon, expected_field) in [
		("", "Flipper", "", "botId"),
		("   ", "Flipper", "", "botId"),
		("flip\u{202e}per", "Flipper", "", "botId"),
		("flipper", "Flip\u{202e}per", "", "name"),
		("flipper", "Flipper", "javascript:alert(1)", "icon"),
		("flipper", "Flipper", "data: text/html,<script>", "icon"),
		("flipper", "Flipper", "data:image/svg+xml,<svg>", "icon"),
		("flipper", "Flipper", "file:///etc/passwd", "icon"),
		("flipper", "Flipper", "//evil.example/x.png", "icon"),
	] {
		match register(bot_id, name, icon) {
			Err(CallError::Domain(HostChatRegisterBotError::V1(
				v01::HostChatRegisterBotError::Unknown { reason },
			))) => {
				assert!(
					reason.contains(expected_field),
					"{bot_id:?}/{name:?}/{icon:?} must name {expected_field}, got {reason:?}"
				)
			},
			other => panic!("{bot_id:?}/{name:?}/{icon:?} must be a domain error: {other:?}"),
		}
	}
	assert!(
		chat_platform
			.registered_bots
			.lock()
			.expect("registered bots mutex poisoned")
			.is_empty(),
		"no rejected field may reach the host"
	);

	// NFD and NFC spellings normalize to one id, so they cannot become two
	// bots that render identically.
	register("cafe\u{301}", "Cafe", "").expect("normalized id is accepted");
	register("caf\u{e9}", "Cafe", "").expect("normalized id is accepted");
	let bots = chat_platform.registered_bots.lock().expect("registered bots mutex poisoned");
	assert_eq!(bots.len(), 2);
	assert_eq!(bots[0], bots[1]);
}

/// Guards the failure mode that hid `register_bot`: a `Chat` trait method
/// with no `impl` silently falls back to the trait default and answers
/// `unavailable`, while codegen, the wire table and the TS types all still
/// advertise it.
#[test]
fn chat_register_bot_reaches_the_installed_adapter() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services.clone(),
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product.clone(),
	);
	install_pairing_session(&host, session_info());

	let response = futures::executor::block_on(Chat::register_bot(
		&host,
		&CallContext::default(),
		HostChatRegisterBotRequest::V1(v01::HostChatRegisterBotRequest {
			bot_id: "flipper".to_string(),
			name: "Flipper".to_string(),
			icon: String::new(),
		}),
	));

	let HostChatRegisterBotResponse::V1(response) =
		response.expect("register_bot must reach the adapter, not fall back to unavailable");
	assert_eq!(response.status, v01::ChatBotRegistrationStatus::New);
	assert_eq!(
		chat_platform
			.registered_bots
			.lock()
			.expect("registered bots mutex poisoned")
			.as_slice(),
		&["flipper"]
	);
}

/// Records what reaches the host's Pocket adapter and answers from a fixed
/// card set.
struct RecordingPocketPlatform {
	cards: Vec<v01::PocketCard>,
	removed: Mutex<Vec<String>>,
}

impl RecordingPocketPlatform {
	fn with_cards(cards: Vec<(&str, bool)>) -> Self {
		Self {
			cards: cards
				.into_iter()
				.map(|(card_id, privileged)| v01::PocketCard {
					card_id: card_id.to_string(),
					privileged,
				})
				.collect(),
			removed: Mutex::new(Vec::new()),
		}
	}
}

#[async_trait::async_trait]
impl crate::platform::PocketPlatform for RecordingPocketPlatform {
	fn subscribe_pocket_cards(
		&self,
		_product: &ProductContext,
	) -> futures::stream::BoxStream<
		'static,
		Result<truapi::latest::HostPocketListSubscribeItem, truapi::latest::GenericError>,
	> {
		let cards = self.cards.clone();
		Box::pin(futures::stream::iter([
			Ok(truapi::latest::HostPocketListSubscribeItem { cards }),
			Err(truapi::latest::GenericError { reason: "host list failed".to_string() }),
		]))
	}

	async fn remove_pocket_card(
		&self,
		_product: &ProductContext,
		request: truapi::latest::HostPocketRemoveCardRequest,
	) -> Result<(), truapi::latest::HostPocketRemoveCardError> {
		if self.cards.iter().any(|card| card.card_id == request.card_id && card.privileged) {
			return Err(truapi::latest::HostPocketRemoveCardError::Privileged);
		}
		self.removed.lock().expect("removed mutex poisoned").push(request.card_id);
		Ok(())
	}
}

fn pocket_dot_host(
	kind: crate::platform::ExecutableKind,
	configure: impl FnOnce(&mut crate::host_core::ConnectionAdapters),
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, _) = runtime_config("pocket.dot");
	let product = ProductContext::new_with_execution(ProductId::for_test("pocket.dot"), kind);
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	configure(&mut adapters);
	ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	)
}

fn pocket_host(
	kind: crate::platform::ExecutableKind,
	pocket: Option<Arc<RecordingPocketPlatform>>,
	with_session: bool,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let host = pocket_dot_host(kind, |adapters| {
		adapters.pocket_platform =
			pocket.map(|pocket| pocket as Arc<dyn crate::platform::PocketPlatform>);
	});
	if with_session {
		install_pairing_session(&host, session_info());
	}
	host
}

fn remove_card(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	card_id: &str,
) -> Result<HostPocketRemoveCardResponse, CallError<HostPocketRemoveCardError>> {
	futures::executor::block_on(Pocket::remove_card(
		host,
		&CallContext::default(),
		HostPocketRemoveCardRequest::V1(v01::HostPocketRemoveCardRequest {
			card_id: card_id.to_string(),
		}),
	))
}

/// First thing a Pocket subscription yields: an item, or the interrupt that
/// ended it before any item arrived.
fn first_pocket_item(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Option<
	Result<
		HostPocketListSubscribeItem,
		CallError<truapi::versioned::pocket::HostPocketListSubscribeError>,
	>,
> {
	futures::executor::block_on(
		futures::executor::block_on(Pocket::list_subscribe(
			host,
			&CallContext::default(),
			truapi::versioned::pocket::HostPocketListSubscribeRequest::V1,
		))
		.next(),
	)
}

#[test]
fn pocket_list_subscribe_forwards_the_host_list_and_interrupts_on_stream_errors() {
	let pocket =
		Arc::new(RecordingPocketPlatform::with_cards(vec![("loyalty", false), ("humanity", true)]));
	let host = pocket_host(crate::platform::ExecutableKind::Worker, Some(pocket), true);

	let mut items = futures::executor::block_on(Pocket::list_subscribe(
		&host,
		&CallContext::default(),
		truapi::versioned::pocket::HostPocketListSubscribeRequest::V1,
	));
	let HostPocketListSubscribeItem::V1(first) = futures::executor::block_on(items.next())
		.expect("the host list is forwarded")
		.expect("the host list arrives as an item, not an interrupt");
	assert_eq!(first.cards.len(), 2);
	assert!(first.cards.iter().any(|card| card.card_id == "humanity" && card.privileged));
	// A failing platform stream ends the subscription with an interrupt the
	// product can act on. Dropping it would freeze the product's card list on
	// its last value with nothing to say the host stopped reporting.
	std::assert_matches!(
		futures::executor::block_on(items.next()),
		Some(Err(CallError::HostFailure { .. }))
	);
	assert!(futures::executor::block_on(items.next()).is_none());
}

/// Records the covering and card sides the host is asked for and answers both
/// with a configured result.
struct RecordingExpandedCardHost {
	cover_answer: Result<crate::platform::ExpandedCardCoverOutcome, truapi::latest::GenericError>,
	turn_answer: Result<crate::platform::ExpandedCardTurnOutcome, truapi::latest::GenericError>,
	covered: Mutex<Vec<bool>>,
	turned: Mutex<Vec<PocketCardSide>>,
}

impl RecordingExpandedCardHost {
	fn answering(
		cover_answer: Result<
			crate::platform::ExpandedCardCoverOutcome,
			truapi::latest::GenericError,
		>,
		turn_answer: Result<crate::platform::ExpandedCardTurnOutcome, truapi::latest::GenericError>,
	) -> Arc<Self> {
		Arc::new(Self {
			cover_answer,
			turn_answer,
			covered: Mutex::new(Vec::new()),
			turned: Mutex::new(Vec::new()),
		})
	}

	fn applying() -> Arc<Self> {
		Self::answering(
			Ok(crate::platform::ExpandedCardCoverOutcome::Applied),
			Ok(crate::platform::ExpandedCardTurnOutcome::Applied),
		)
	}

	fn covered(&self) -> Vec<bool> {
		self.covered.lock().expect("covered mutex poisoned").clone()
	}

	fn turned(&self) -> Vec<PocketCardSide> {
		self.turned.lock().expect("turned mutex poisoned").clone()
	}
}

#[async_trait::async_trait]
impl crate::platform::ExpandedCardHost for RecordingExpandedCardHost {
	async fn set_expanded_card_covered(
		&self,
		covered: bool,
	) -> Result<crate::platform::ExpandedCardCoverOutcome, truapi::latest::GenericError> {
		self.covered.lock().expect("covered mutex poisoned").push(covered);
		self.cover_answer.clone()
	}

	async fn turn_expanded_card(
		&self,
		side: PocketCardSide,
	) -> Result<crate::platform::ExpandedCardTurnOutcome, truapi::latest::GenericError> {
		self.turned.lock().expect("turned mutex poisoned").push(side);
		self.turn_answer.clone()
	}
}

fn expanded_card_host(
	kind: crate::platform::ExecutableKind,
	expanded_card: Option<Arc<RecordingExpandedCardHost>>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	pocket_dot_host(kind, |adapters| {
		adapters.expanded_card =
			expanded_card.map(|card| card as Arc<dyn crate::platform::ExpandedCardHost>);
	})
}

fn set_card_covered(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	covered: bool,
) -> Result<HostExpandedCardSetCardCoveredResponse, CallError<HostExpandedCardSetCardCoveredError>>
{
	futures::executor::block_on(ExpandedCard::set_card_covered(
		host,
		&CallContext::default(),
		HostExpandedCardSetCardCoveredRequest::V1(
			truapi::latest::HostExpandedCardSetCardCoveredRequest { covered },
		),
	))
}

fn turn_card(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	side: PocketCardSide,
) -> Result<HostExpandedCardTurnCardResponse, CallError<HostExpandedCardTurnCardError>> {
	futures::executor::block_on(ExpandedCard::turn_card(
		host,
		&CallContext::default(),
		HostExpandedCardTurnCardRequest::V1(truapi::latest::HostExpandedCardTurnCardRequest {
			side,
		}),
	))
}

/// The host must see exactly what the Widget asked for, in order, so a cover
/// followed by an uncover, or a turn and a turn back, never collapses into one
/// state change.
#[test]
fn expanded_card_widget_requests_reach_the_host_in_order() {
	let card = RecordingExpandedCardHost::applying();
	let host = expanded_card_host(crate::platform::ExecutableKind::Widget, Some(card.clone()));

	for covered in [true, false, true] {
		std::assert_matches!(
			set_card_covered(&host, covered),
			Ok(HostExpandedCardSetCardCoveredResponse::V1)
		);
	}

	for side in [PocketCardSide::Back, PocketCardSide::Front] {
		std::assert_matches!(turn_card(&host, side), Ok(HostExpandedCardTurnCardResponse::V1));
	}

	assert_eq!(
		(card.covered(), card.turned()),
		(vec![true, false, true], vec![PocketCardSide::Back, PocketCardSide::Front])
	);
}

/// Admin connections call the trait without the dispatcher's execution-kind
/// filter, so only a Widget may cover or turn a card, and nothing else
/// reaches the host.
#[test]
fn expanded_card_is_denied_to_non_widgets_without_reaching_the_host() {
	for kind in [crate::platform::ExecutableKind::App, crate::platform::ExecutableKind::Worker] {
		let card = RecordingExpandedCardHost::applying();
		let host = expanded_card_host(kind, Some(card.clone()));

		std::assert_matches!(set_card_covered(&host, true), Err(CallError::Denied));
		std::assert_matches!(turn_card(&host, PocketCardSide::Back), Err(CallError::Denied));
		assert!(card.covered().is_empty() && card.turned().is_empty());
	}
}

/// A host with no adapter, like the browser, must read as "not supported", the
/// answer a product uses to detect that no expanded cards exist; a
/// `HostFailure` would read as a real failure.
#[test]
fn expanded_card_without_an_adapter_is_unsupported() {
	let host = expanded_card_host(crate::platform::ExecutableKind::Widget, None);

	std::assert_matches!(set_card_covered(&host, true), Err(CallError::Unsupported));
	std::assert_matches!(turn_card(&host, PocketCardSide::Back), Err(CallError::Unsupported));
}

/// Each host outcome must reach the product as the answer it branches on;
/// `Unsupported` in particular has to stay distinguishable from a failure.
#[test]
fn expanded_card_host_outcomes_map_to_wire_answers() {
	use crate::platform::ExpandedCardCoverOutcome;

	let answer = |outcome| {
		let card = RecordingExpandedCardHost::answering(
			outcome,
			Ok(crate::platform::ExpandedCardTurnOutcome::Applied),
		);
		let host = expanded_card_host(crate::platform::ExecutableKind::Widget, Some(card));
		set_card_covered(&host, true)
	};

	std::assert_matches!(
		answer(Ok(ExpandedCardCoverOutcome::Unsupported)),
		Err(CallError::Unsupported)
	);
	std::assert_matches!(
		answer(Ok(ExpandedCardCoverOutcome::NotPresented)),
		Err(CallError::Domain(HostExpandedCardSetCardCoveredError::V1(
			truapi::latest::HostExpandedCardSetCardCoveredError::NotPresented
		)))
	);
	std::assert_matches!(
		answer(Ok(ExpandedCardCoverOutcome::UserMoving)),
		Err(CallError::Domain(HostExpandedCardSetCardCoveredError::V1(
			truapi::latest::HostExpandedCardSetCardCoveredError::UserMoving
		)))
	);
	let Err(CallError::Domain(HostExpandedCardSetCardCoveredError::V1(
		truapi::latest::HostExpandedCardSetCardCoveredError::Unknown { reason },
	))) = answer(Err(truapi::latest::GenericError { reason: "drawer crashed".to_string() }))
	else {
		panic!("a host failure is reported as an unknown domain error");
	};
	assert_eq!(reason, "drawer crashed");
}

/// A turn answers what the host did, so a Widget can tell a card without a
/// back from one the user is holding, and retry only the latter.
#[test]
fn expanded_card_back_outcomes_map_to_wire_answers() {
	use crate::platform::ExpandedCardTurnOutcome;
	use truapi::latest::HostExpandedCardTurnCardError as Answer;

	let answer = |outcome| {
		let card = RecordingExpandedCardHost::answering(
			Ok(crate::platform::ExpandedCardCoverOutcome::Applied),
			outcome,
		);
		let host = expanded_card_host(crate::platform::ExecutableKind::Widget, Some(card));
		turn_card(&host, PocketCardSide::Back)
	};
	let domain = |outcome| match answer(Ok(outcome)) {
		Err(CallError::Domain(HostExpandedCardTurnCardError::V1(error))) => Some(error),
		_ => None,
	};

	assert_eq!(
		[
			domain(ExpandedCardTurnOutcome::NotPresented),
			domain(ExpandedCardTurnOutcome::UserMoving),
			domain(ExpandedCardTurnOutcome::NoBack),
		],
		[Some(Answer::NotPresented), Some(Answer::UserMoving), Some(Answer::NoBack)]
	);
	std::assert_matches!(
		answer(Ok(ExpandedCardTurnOutcome::Unsupported)),
		Err(CallError::Unsupported)
	);
	std::assert_matches!(
		answer(Err(truapi::latest::GenericError { reason: "drawer crashed".to_string() })),
		Err(CallError::Domain(HostExpandedCardTurnCardError::V1(Answer::Unknown { reason })))
			if reason == "drawer crashed"
	);
}

#[test]
fn pocket_remove_card_normalizes_the_id_and_maps_domain_errors() {
	let pocket =
		Arc::new(RecordingPocketPlatform::with_cards(vec![("loyalty", false), ("humanity", true)]));
	let host = pocket_host(crate::platform::ExecutableKind::Worker, Some(pocket.clone()), true);

	// Trimmed and NFC-normalized before the host sees it, so the host stores
	// one spelling of a card id however the product spells it.
	assert_eq!(
		remove_card(&host, "  loyalty  ").expect("removal succeeds"),
		HostPocketRemoveCardResponse::V1
	);
	assert_eq!(pocket.removed.lock().expect("removed mutex poisoned").as_slice(), ["loyalty"]);

	std::assert_matches!(
		remove_card(&host, "humanity"),
		Err(CallError::Domain(HostPocketRemoveCardError::V1(
			v01::HostPocketRemoveCardError::Privileged
		)))
	);
	std::assert_matches!(
		remove_card(&host, ""),
		Err(CallError::Domain(HostPocketRemoveCardError::V1(
			v01::HostPocketRemoveCardError::Unknown { .. }
		)))
	);
	assert_eq!(
		pocket.removed.lock().expect("removed mutex poisoned").len(),
		1,
		"a rejected card id never reaches the host"
	);
}

#[test]
fn pocket_is_denied_to_apps_and_sessionless_workers_and_unsupported_without_an_adapter() {
	let pocket = Arc::new(RecordingPocketPlatform::with_cards(vec![]));
	let app = pocket_host(crate::platform::ExecutableKind::App, Some(pocket.clone()), true);
	std::assert_matches!(remove_card(&app, "loyalty"), Err(CallError::Denied));
	std::assert_matches!(first_pocket_item(&app), Some(Err(CallError::Denied)));

	let no_session = pocket_host(crate::platform::ExecutableKind::Worker, Some(pocket), false);
	std::assert_matches!(remove_card(&no_session, "loyalty"), Err(CallError::Denied));

	let no_adapter = pocket_host(crate::platform::ExecutableKind::Worker, None, true);
	std::assert_matches!(remove_card(&no_adapter, "loyalty"), Err(CallError::Unsupported));
	std::assert_matches!(first_pocket_item(&no_adapter), Some(Err(CallError::Unsupported)));
}

/// Records every profile presentation that reaches the host.
#[derive(Default)]
struct RecordingProfilePlatform {
	presented: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl crate::platform::ProfilePlatform for RecordingProfilePlatform {
	async fn present_profile(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostProfilePresentRequest,
	) -> Result<(), truapi::latest::HostProfilePresentError> {
		self.presented
			.lock()
			.expect("presented mutex poisoned")
			.push((product.product_id.to_string(), request.reference));
		Ok(())
	}
}

/// Records contact presentations separately from product-referenced ones, as a
/// host that names who shared a profile does.
#[derive(Default)]
struct RecordingContactProfilePlatform {
	presented: Mutex<Vec<String>>,
	contacts: Mutex<Vec<(String, crate::platform::PresentedContactProfile)>>,
}

#[async_trait::async_trait]
impl crate::platform::ProfilePlatform for RecordingContactProfilePlatform {
	async fn present_profile(
		&self,
		_product: &ProductContext,
		request: truapi::latest::HostProfilePresentRequest,
	) -> Result<(), truapi::latest::HostProfilePresentError> {
		self.presented.lock().expect("presented mutex poisoned").push(request.reference);
		Ok(())
	}

	async fn present_contact_profile(
		&self,
		product: &ProductContext,
		presented: crate::platform::PresentedContactProfile,
	) -> Result<(), truapi::latest::HostProfilePresentError> {
		self.contacts
			.lock()
			.expect("contacts mutex poisoned")
			.push((product.product_id.to_string(), presented));
		Ok(())
	}
}

/// A game start far enough ahead that no test run reaches it.
const FUTURE_START: u64 = u64::MAX / 2;

/// The product the Game API serves.
const GAME_PRODUCT: &str = "dim2.dot";

/// The reply of a host that rang the alarm and added the calendar event
/// without consulting notifications.
const ALARM_AND_CALENDAR: truapi::latest::HostRemindNextGameResponse =
	truapi::latest::HostRemindNextGameResponse {
		alarm: truapi::latest::GameReminderPermission::Granted,
		notifications: truapi::latest::GameReminderPermission::NotAsked,
		calendar: truapi::latest::GameReminderPermission::Granted,
	};

/// Records every reminder call, answers every schedule with `reply` (or
/// [`ALARM_AND_CALENDAR`]), and fails every schedule and cancel with
/// `failure` when it is set.
#[derive(Default)]
struct RecordingGamePlatform {
	scheduled: Mutex<Vec<(String, u64)>>,
	cancelled: Mutex<Vec<String>>,
	failure: Option<&'static str>,
	reply: Option<truapi::latest::HostRemindNextGameResponse>,
}

impl RecordingGamePlatform {
	fn check_failure(&self) -> Result<(), truapi::latest::GenericError> {
		match self.failure {
			Some(reason) => Err(truapi::latest::GenericError { reason: reason.to_string() }),
			None => Ok(()),
		}
	}
}

#[async_trait::async_trait]
impl crate::platform::GamePlatform for RecordingGamePlatform {
	async fn schedule_game_reminder(
		&self,
		product: &ProductContext,
		starts_at: u64,
	) -> Result<truapi::latest::HostRemindNextGameResponse, truapi::latest::GenericError> {
		self.check_failure()?;
		self.scheduled
			.lock()
			.expect("scheduled mutex poisoned")
			.push((product.product_id.to_string(), starts_at));
		Ok(self.reply.unwrap_or(ALARM_AND_CALENDAR))
	}

	async fn cancel_game_reminder(
		&self,
		product: &ProductContext,
	) -> Result<(), truapi::latest::GenericError> {
		self.check_failure()?;
		self.cancelled
			.lock()
			.expect("cancelled mutex poisoned")
			.push(product.product_id.to_string());
		Ok(())
	}
}

fn profile_host(
	profile: Option<Arc<RecordingProfilePlatform>>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, product) = runtime_config("egui-chat.dot");
	let services = RuntimeServices::new(
		stub_platform(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		crate::Spawner::for_test(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.profile_platform =
		profile.map(|profile| profile as Arc<dyn crate::platform::ProfilePlatform>);
	ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	)
}

fn present_profile(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	reference: &str,
) -> Result<HostProfilePresentResponse, CallError<HostProfilePresentError>> {
	futures::executor::block_on(Profile::present(
		host,
		&CallContext::default(),
		HostProfilePresentRequest::V1(v01::HostProfilePresentRequest {
			reference: reference.to_string(),
		}),
	))
}

#[test]
fn profile_present_forwards_screened_references_and_is_unsupported_without_an_adapter() {
	let profile = Arc::new(RecordingProfilePlatform::default());
	let host = profile_host(Some(profile.clone()));
	let reference = format!("bafkreitest#{}", "ab".repeat(44));
	let longest = "a".repeat(2048);

	assert_eq!(
		present_profile(&host, &reference).expect("a screened reference is presented"),
		HostProfilePresentResponse::V1
	);
	assert_eq!(
		present_profile(&host, &longest).expect("the bound is inclusive"),
		HostProfilePresentResponse::V1
	);
	// Anything that could render deceptively or carry a payload into host UI
	// is refused in the core, whatever the host would have done with it.
	for rejected in [
		String::new(),
		"a".repeat(2049),
		"bafk ref#00".to_string(),
		"bafk\u{202e}ref".to_string(),
		"bafk\nref".to_string(),
	] {
		assert!(matches!(
			present_profile(&host, &rejected),
			Err(CallError::Domain(HostProfilePresentError::V1(
				v01::HostProfilePresentError::InvalidReference
			)))
		));
	}
	assert_eq!(
		profile.presented.lock().expect("presented mutex poisoned").as_slice(),
		[("egui-chat.dot".to_string(), reference), ("egui-chat.dot".to_string(), longest),],
		"only screened references reach the host, attributed to the caller"
	);

	assert!(matches!(
		present_profile(&profile_host(None), "bafkreitest#00"),
		Err(CallError::Unsupported)
	));
}

/// A product runtime on a shared platform, so several products see one core
/// storage the way they do on a real host.
fn profile_host_on(
	platform: Arc<crate::test_support::StubPlatform>,
	product: ProductContext,
	profile: Option<Arc<dyn crate::platform::ProfilePlatform>>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, _) = runtime_config(product.product_id.as_str());
	let services = RuntimeServices::new(
		platform,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		crate::Spawner::for_test(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.profile_platform = profile;
	ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	)
}

fn disclose(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	reference: &str,
) -> Result<HostProfileDiscloseResponse, CallError<HostProfileDiscloseError>> {
	futures::executor::block_on(Profile::disclose(
		host,
		&CallContext::default(),
		HostProfileDiscloseRequest::V1(v01::HostProfileDiscloseRequest {
			reference: reference.to_string(),
		}),
	))
}

fn retract(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<HostProfileRetractResponse, CallError<HostProfileRetractError>> {
	futures::executor::block_on(Profile::retract(
		host,
		&CallContext::default(),
		HostProfileRetractRequest::V1,
	))
}

fn present_contact(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	peer_identity: [u8; 32],
) -> Result<HostProfilePresentContactResponse, CallError<HostProfilePresentContactError>> {
	futures::executor::block_on(Profile::present_contact(
		host,
		&CallContext::default(),
		HostProfilePresentContactRequest::V1(v01::HostProfilePresentContactRequest {
			peer_identity,
		}),
	))
}

fn own_profile_status(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<HostProfileOwnStatusResponse, CallError<HostProfileOwnStatusError>> {
	futures::executor::block_on(Profile::own_status(
		host,
		&CallContext::default(),
		HostProfileOwnStatusRequest::V1,
	))
}

fn present_own_profile(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<HostProfilePresentOwnResponse, CallError<HostProfilePresentOwnError>> {
	futures::executor::block_on(Profile::present_own(
		host,
		&CallContext::default(),
		HostProfilePresentOwnRequest::V1,
	))
}

#[test]
fn own_profile_status_and_presentation_resolve_the_host_owned_disclosure() {
	let platform = stub_platform();
	let presented = Arc::new(RecordingProfilePlatform::default());
	let chat =
		signed_in(profile_host_on(platform.clone(), egui_chat(), Some(presented.clone())), WALLET);
	let owner = owner_of(&chat);
	assert_eq!(
		own_profile_status(&chat).expect("status is available"),
		HostProfileOwnStatusResponse::V1(v01::HostProfileOwnStatusResponse { configured: false })
	);
	assert!(matches!(
		present_own_profile(&chat),
		Err(CallError::Domain(HostProfilePresentOwnError::V1(
			v01::HostProfilePresentOwnError::NotConfigured
		)))
	));

	futures::executor::block_on(profile::write_disclosure(
		platform.as_ref(),
		owner,
		&profile::Disclosure {
			product_id: "seity.dot".to_string(),
			reference: CONTACTS_REFERENCE.to_string(),
			revision: 1,
			all_chat_apps: true,
			app_products: Vec::new(),
			contacts: Vec::new(),
		},
	))
	.expect("own disclosure stored");
	assert_eq!(
		own_profile_status(&chat).expect("status is available"),
		HostProfileOwnStatusResponse::V1(v01::HostProfileOwnStatusResponse { configured: true })
	);
	assert_eq!(
		present_own_profile(&chat).expect("own profile is presented"),
		HostProfilePresentOwnResponse::V1
	);
	assert_eq!(
		presented.presented.lock().expect("presented mutex poisoned").as_slice(),
		[("egui-chat.dot".to_string(), CONTACTS_REFERENCE.to_string())]
	);
}

#[test]
fn own_profile_reads_do_not_cross_a_wallet_switch() {
	for present in [false, true] {
		let platform = consenting_platform();
		let presenter = Arc::new(RecordingProfilePlatform::default());
		let host = signed_in(
			profile_host_on(platform.clone(), egui_chat(), Some(presenter.clone())),
			WALLET,
		);
		disclose(&host, CONTACTS_REFERENCE).unwrap();
		let (release, gate) = futures::channel::oneshot::channel();
		*platform.core_storage_read_gate.lock() = Some((
			crate::test_support::core_storage_test_key(owner_of(&host).disclosure_key()),
			gate,
		));
		futures::executor::block_on(async {
			let context = CallContext::default();
			let operation = async {
				if present {
					assert!(matches!(
						Profile::present_own(&host, &context, HostProfilePresentOwnRequest::V1)
							.await,
						Err(CallError::Domain(HostProfilePresentOwnError::V1(
							v01::HostProfilePresentOwnError::NotConnected
						)))
					));
				} else {
					assert!(matches!(
						Profile::own_status(&host, &context, HostProfileOwnStatusRequest::V1).await,
						Err(CallError::Domain(HostProfileOwnStatusError::V1(
							v01::HostProfileOwnStatusError::NotConnected
						)))
					));
				}
			};
			futures::pin_mut!(operation);
			assert!(futures::poll!(operation.as_mut()).is_pending());
			host.test_session_state()
				.set_session(SessionInfo { public_key: [0x99; 32], ..session_info() });
			release.send(()).unwrap();
			operation.await;
		});
		assert!(presenter.presented.lock().unwrap().is_empty());
	}
}

const CONTACTS_REFERENCE: &str = "seity-contacts:v1:5c9584ba6e565351723d57394780b31b4c2156123e1269c4724ae5f01258bb535c9584ba6e565351723d57394780b31b4c2156123e1269c4724ae5f01258bb53";

const WALLET: [u8; 32] = [0x57; 32];

/// Sign `host` in as the wallet with root key `root_public_key`.
fn signed_in(
	host: ProductRuntimeHost<RemoteAccountHolder>,
	root_public_key: [u8; 32],
) -> ProductRuntimeHost<RemoteAccountHolder> {
	host.test_session_state().set_session(crate::host_logic::session::SessionInfo {
		public_key: root_public_key,
		..session_info()
	});
	host
}

fn app_host(
	platform: &Arc<StubPlatform>,
	product_id: &str,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	signed_in(
		profile_host_on(
			platform.clone(),
			ProductContext::new(ProductId::for_test(product_id)),
			None,
		),
		WALLET,
	)
}

fn owner_of(host: &ProductRuntimeHost<RemoteAccountHolder>) -> profile::ProfileOwner {
	host.profile_owner().expect("signed in")
}

fn consenting_platform() -> Arc<StubPlatform> {
	Arc::new(StubPlatform { profile_disclosure_confirmed: true, ..Default::default() })
}

#[test]
fn profile_disclose_stores_the_reference_and_only_its_discloser_may_retract_it() {
	let platform = consenting_platform();
	let seity = app_host(&platform, "seity.dot");
	let other = app_host(&platform, "other.dot");
	let owner = owner_of(&seity);

	assert_eq!(
		disclose(&seity, CONTACTS_REFERENCE).expect("an App discloses a screened reference"),
		HostProfileDiscloseResponse::V1
	);
	let stored = futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner))
		.expect("readable")
		.expect("stored");
	assert_eq!(stored.product_id, "seity.dot");
	assert_eq!(stored.reference, CONTACTS_REFERENCE);

	// Disclosing the same reference again (its record changed) is a new
	// revision, so contacts are sent it again.
	disclose(&seity, CONTACTS_REFERENCE).expect("re-disclosing is allowed");
	let again = futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner))
		.expect("readable")
		.expect("stored");
	assert_eq!(again.reference, CONTACTS_REFERENCE);
	assert!(again.revision > stored.revision);

	assert!(matches!(
		retract(&other),
		Err(CallError::Domain(HostProfileRetractError::V1(
			v01::HostProfileRetractError::NotDiscloser
		)))
	));
	assert_eq!(retract(&seity).expect("the discloser retracts"), HostProfileRetractResponse::V1);
	assert_eq!(
		futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner))
			.expect("readable"),
		None
	);
	assert_eq!(
		retract(&seity).expect("retracting nothing is not an error"),
		HostProfileRetractResponse::V1
	);
}

#[test]
fn a_disclosure_stored_before_revisions_still_reads() {
	use crate::platform::CoreStorage;
	use parity_scale_codec::Encode;
	let platform = consenting_platform();
	let seity = app_host(&platform, "seity.dot");
	let owner = owner_of(&seity);
	futures::executor::block_on(platform.write_core_storage(
		owner.disclosure_key(),
		("seity.dot".to_string(), CONTACTS_REFERENCE.to_string()).encode(),
	))
	.unwrap();
	let stored = futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner))
		.expect("the old layout decodes")
		.expect("stored");
	assert_eq!(
		stored,
		profile::Disclosure {
			product_id: "seity.dot".into(),
			reference: CONTACTS_REFERENCE.into(),
			revision: 0,
			all_chat_apps: true,
			app_products: Vec::new(),
			contacts: Vec::new(),
		}
	);
}

fn picked_handle(host: &ProductRuntimeHost<RemoteAccountHolder>) -> truapi::latest::ContactHandle {
	let HostContactsPickResponse::V1(response) = pick(host).expect("picker succeeds");
	let v01::ContactPickOutcome::Picked { handle } = response.outcome else {
		panic!("fixture picks a contact");
	};
	handle
}

fn disclose_audiences(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	audiences: Vec<truapi::latest::ProfileAudience>,
) -> Result<HostProfileDiscloseResponse, CallError<HostProfileDiscloseError>> {
	futures::executor::block_on(Profile::disclose(
		host,
		&CallContext::default(),
		HostProfileDiscloseRequest::V2(truapi::latest::HostProfileDiscloseRequest {
			reference: CONTACTS_REFERENCE.to_string(),
			audiences,
		}),
	))
}

#[test]
fn profile_audiences_are_independent_and_invalid_handles_leave_the_disclosure_unchanged() {
	use truapi::latest::{ContactHandle, ProfileAudience};
	let platform = consenting_platform();
	let account = [0xa1; 32];
	let host = contacts_host(
		"seity.dot",
		platform.clone(),
		Some(StubContactsPlatform::picking(account)),
		true,
	);
	let handle = picked_handle(&host);
	let owner = owner_of(&host);
	let read = || {
		futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner))
			.unwrap()
			.unwrap()
	};
	disclose_audiences(
		&host,
		vec![
			ProfileAudience::App { product_id: "egui-chat.dot".into() },
			ProfileAudience::Contacts { handles: vec![handle, handle] },
			ProfileAudience::App { product_id: "egui-chat.dot".into() },
		],
	)
	.expect("independent audiences accepted");
	let original = read();
	assert_eq!(
		(original.all_chat_apps, &original.app_products, &original.contacts),
		(false, &vec!["egui-chat.dot".to_string()], &vec![account]),
	);
	for audiences in [
		vec![ProfileAudience::Contacts {
			handles: vec![handle, ContactHandle { bytes: [0xee; 32] }],
		}],
		vec![ProfileAudience::App { product_id: "invalid product".into() }],
		vec![ProfileAudience::Contacts { handles: vec![handle; 4097] }],
		vec![ProfileAudience::ChatApps; 65],
	] {
		assert!(matches!(
			disclose_audiences(&host, audiences),
			Err(CallError::Domain(HostProfileDiscloseError::V2(
				v01::HostProfileDiscloseError::Unknown { .. }
			)))
		));
		assert_eq!(read(), original, "a rejected audience cannot partially change grants");
	}
	disclose_audiences(&host, Vec::new()).expect("retaining own profile without grants");
	let retained = read();
	assert_eq!(
		(
			retained.reference.as_str(),
			retained.all_chat_apps,
			retained.app_products,
			retained.contacts
		),
		(CONTACTS_REFERENCE, false, Vec::new(), Vec::new()),
	);
	assert_eq!(
		own_profile_status(&host).unwrap(),
		HostProfileOwnStatusResponse::V1(v01::HostProfileOwnStatusResponse { configured: true })
	);
	disclose(&host, CONTACTS_REFERENCE).unwrap();
	let legacy = read();
	assert_eq!(
		(legacy.all_chat_apps, legacy.app_products, legacy.contacts),
		(true, Vec::new(), Vec::new())
	);
}

fn present_selected_contact(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	contact: truapi::latest::ProfileContact,
) -> Result<HostProfilePresentContactResponse, CallError<HostProfilePresentContactError>> {
	futures::executor::block_on(Profile::present_contact(
		host,
		&CallContext::default(),
		HostProfilePresentContactRequest::V2(truapi::latest::HostProfilePresentContactRequest {
			contact,
		}),
	))
}

#[test]
fn profile_handle_presentation_hides_absence_and_removed_contacts_in_an_unrelated_app() {
	use truapi::latest::{ContactHandle, ProfileContact};
	let platform = stub_platform();
	let account = [0xa1; 32];
	let contacts = StubContactsPlatform::picking(account);
	let presented = Arc::new(RecordingContactProfilePlatform::default());
	let host = contacts_host_with(
		"notes.dot",
		platform.clone(),
		Some(contacts.clone()),
		true,
		|adapters, _| adapters.profile_platform = Some(presented.clone()),
	);
	let handle = picked_handle(&host);
	let selected = ProfileContact::Handle { handle };
	let success = Ok(HostProfilePresentContactResponse::V2);
	assert_eq!(present_selected_contact(&host, selected), success);
	let not_shared = Err(CallError::Domain(HostProfilePresentContactError::V1(
		v01::HostProfilePresentContactError::NotShared,
	)));
	assert_eq!(present_contact(&host, account), not_shared);
	futures::executor::block_on(profile::record_personal_received_reference(
		platform.as_ref(),
		owner_of(&host),
		account,
		"seity.dot".into(),
		1,
		1,
		Some(CONTACTS_REFERENCE.into()),
	))
	.unwrap();
	assert_eq!(
		present_contact(&host, account),
		not_shared,
		"legacy raw-peer requests must not reveal that a personal profile became available"
	);
	assert_eq!(present_selected_contact(&host, selected), success);
	futures::executor::block_on(profile::record_personal_received_reference(
		platform.as_ref(),
		owner_of(&host),
		account,
		"seity.dot".into(),
		2,
		2,
		None,
	))
	.unwrap();
	assert_eq!(present_selected_contact(&host, selected), success);
	assert_eq!(
		present_selected_contact(
			&host,
			ProfileContact::Handle { handle: ContactHandle { bytes: [0xee; 32] } }
		),
		success
	);
	contacts.listed.lock().expect("listed mutex poisoned").clear();
	host.connection.services.contact_handle_cache.clear();
	assert_eq!(present_selected_contact(&host, selected), success);
	assert_eq!(
		presented.contacts.lock().expect("contacts mutex poisoned").as_slice(),
		[
			(
				"notes.dot".to_string(),
				crate::platform::PresentedContactProfile {
					shared: None,
					peer_identity: account,
					username: None,
				}
			),
			(
				"notes.dot".to_string(),
				crate::platform::PresentedContactProfile {
					shared: Some(crate::platform::SharedContactProfile {
						reference: CONTACTS_REFERENCE.to_string(),
						shared_at: 1,
					}),
					peer_identity: account,
					username: None,
				}
			),
			(
				"notes.dot".to_string(),
				crate::platform::PresentedContactProfile {
					shared: None,
					peer_identity: account,
					username: None,
				}
			),
		],
		"absence and retraction reach only host UI; invalid or removed handles do not",
	);
}

#[test]
fn profile_v2_read_failures_and_invalid_references_are_not_presented_as_absence() {
	for invalid_reference in [false, true] {
		let platform = Arc::new(StubPlatform {
			local_storage_error: (!invalid_reference).then_some("storage unavailable"),
			..Default::default()
		});
		let presenter = Arc::new(RecordingContactProfilePlatform::default());
		let host = signed_in(
			profile_host_on(platform.clone(), egui_chat(), Some(presenter.clone())),
			WALLET,
		);
		let account = [0xa1; 32];
		if invalid_reference {
			futures::executor::block_on(profile::record_received_reference(
				platform.as_ref(),
				owner_of(&host),
				"egui-chat.dot",
				account,
				"seity.dot".into(),
				1,
				Some("invalid stored reference".into()),
			))
			.unwrap();
		}
		assert_eq!(
			present_selected_contact(
				&host,
				truapi::latest::ProfileContact::Peer { peer_identity: account },
			),
			Ok(HostProfilePresentContactResponse::V2),
		);
		assert!(presenter.contacts.lock().unwrap().is_empty());
	}
}

#[test]
fn profile_v2_empty_presentation_is_discarded_after_a_wallet_switch_during_lookup() {
	struct DelayedContacts {
		release: parking_lot::Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
		account: [u8; 32],
	}
	#[async_trait::async_trait]
	impl crate::platform::ContactsPlatform for DelayedContacts {
		async fn contacts(
			&self,
			_lookup: &crate::platform::HostContactLookup,
		) -> Result<crate::platform::HostContactMatches, truapi::latest::GenericError> {
			let release = self.release.lock().take().unwrap();
			release.await.unwrap();
			Ok(crate::platform::HostContactMatches { accounts: vec![Some(self.account)] })
		}
	}
	let (release, wait) = futures::channel::oneshot::channel();
	let contacts = Arc::new(DelayedContacts {
		release: parking_lot::Mutex::new(Some(wait)),
		account: [0xa1; 32],
	});
	let presenter = Arc::new(RecordingContactProfilePlatform::default());
	let host =
		contacts_host_with("notes.dot", stub_platform(), Some(contacts), true, |adapters, _| {
			adapters.profile_platform = Some(presenter.clone())
		});
	let (_, handles) = host.contacts_picker().unwrap();
	let handle = truapi::latest::ContactHandle { bytes: handles.mint(&[0xa1; 32]) };
	futures::executor::block_on(async {
		let context = CallContext::default();
		let presentation = Profile::present_contact(
			&host,
			&context,
			HostProfilePresentContactRequest::V2(
				truapi::latest::HostProfilePresentContactRequest {
					contact: truapi::latest::ProfileContact::Handle { handle },
				},
			),
		);
		futures::pin_mut!(presentation);
		assert!(futures::poll!(presentation.as_mut()).is_pending());
		host.test_session_state()
			.set_session(SessionInfo { public_key: [0x99; 32], ..session_info() });
		release.send(()).unwrap();
		assert_eq!(presentation.await, Ok(HostProfilePresentContactResponse::V2));
	});
	assert!(presenter.contacts.lock().unwrap().is_empty());
}

#[test]
fn profile_v2_presentation_does_not_expose_host_parse_failures() {
	struct RejectingProfile;
	#[async_trait::async_trait]
	impl crate::platform::ProfilePlatform for RejectingProfile {
		async fn present_profile(
			&self,
			_product: &ProductContext,
			_request: truapi::latest::HostProfilePresentRequest,
		) -> Result<(), truapi::latest::HostProfilePresentError> {
			Err(v01::HostProfilePresentError::InvalidReference)
		}
	}
	let platform = stub_platform();
	let host = signed_in(
		profile_host_on(platform.clone(), egui_chat(), Some(Arc::new(RejectingProfile))),
		WALLET,
	);
	let account = [0xa1; 32];
	assert_eq!(
		present_selected_contact(
			&host,
			truapi::latest::ProfileContact::Peer { peer_identity: account },
		),
		Ok(HostProfilePresentContactResponse::V2),
		"an adapter without empty-profile feedback must not expose absence",
	);
	futures::executor::block_on(profile::record_received_reference(
		platform.as_ref(),
		owner_of(&host),
		"egui-chat.dot",
		account,
		"seity.dot".into(),
		1,
		Some(CONTACTS_REFERENCE.into()),
	))
	.unwrap();
	assert_eq!(
		present_selected_contact(
			&host,
			truapi::latest::ProfileContact::Peer { peer_identity: account }
		),
		Ok(HostProfilePresentContactResponse::V2),
	);
	assert_eq!(
		present_contact(&host, account),
		Err(CallError::Domain(HostProfilePresentContactError::V1(
			v01::HostProfilePresentContactError::InvalidReference,
		))),
	);
}

#[test]
fn a_contact_removed_during_lookup_never_receives_a_profile_grant() {
	struct RemovingContacts {
		services: std::sync::Weak<RuntimeServices>,
		account: [u8; 32],
	}
	#[async_trait::async_trait]
	impl crate::platform::ContactsPlatform for RemovingContacts {
		async fn contacts(
			&self,
			lookup: &crate::platform::HostContactLookup,
		) -> Result<crate::platform::HostContactMatches, truapi::latest::GenericError> {
			self.services.upgrade().unwrap().contact_handle_cache.clear();
			Ok(crate::platform::HostContactMatches {
				accounts: vec![Some(self.account); lookup.handles.len()],
			})
		}
	}
	let platform = consenting_platform();
	let host = contacts_host("seity.dot", platform.clone(), None, true);
	let account = [0xa1; 32];
	host.connection.services.install_contacts_platform(Arc::new(RemovingContacts {
		services: Arc::downgrade(&host.connection.services),
		account,
	}));
	let (_, handles) = host.contacts_picker().unwrap();
	let handle = truapi::latest::ContactHandle { bytes: handles.mint(&account) };
	assert!(
		disclose_audiences(
			&host,
			vec![truapi::latest::ProfileAudience::Contacts { handles: vec![handle] }]
		)
		.is_err()
	);
	assert_eq!(
		futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner_of(&host)))
			.unwrap(),
		None,
	);
}

#[test]
fn an_unrenderable_profile_permission_review_does_not_store_a_denial() {
	let platform = Arc::new(StubPlatform {
		profile_disclosure_error: Some("profile disclosure review is unsupported"),
		..Default::default()
	});
	let host = app_host(&platform, "seity.dot");
	for _ in 0..2 {
		assert!(matches!(
			disclose(&host, CONTACTS_REFERENCE),
			Err(CallError::Domain(HostProfileDiscloseError::V1(
				v01::HostProfileDiscloseError::PermissionDenied
			)))
		));
		assert_eq!(
			futures::executor::block_on(host.connection.permission_authorization_status(
				PermissionAuthorizationRequest::ProfileDisclosure,
			))
			.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
		);
	}
	assert_eq!(platform.profile_disclosure_reviews.lock().expect("profile reviews").len(), 2);
}

#[test]
fn profile_disclose_asks_once_per_product_and_a_refusal_stores_nothing() {
	let platform = Arc::new(StubPlatform::default());
	// The first product is refused, the second allowed, each asked once.
	platform
		.permission_confirmation_decisions
		.lock()
		.expect("permission confirmation mutex poisoned")
		.extend([
			crate::platform::PermissionDecision::Deny,
			crate::platform::PermissionDecision::AllowAlways,
		]);
	let refused = app_host(&platform, "refused.dot");
	let allowed = app_host(&platform, "seity.dot");
	let owner = owner_of(&refused);
	let denied =
		|result: Result<HostProfileDiscloseResponse, CallError<HostProfileDiscloseError>>| {
			matches!(
				result,
				Err(CallError::Domain(HostProfileDiscloseError::V1(
					v01::HostProfileDiscloseError::PermissionDenied
				)))
			)
		};

	assert!(denied(disclose(&refused, CONTACTS_REFERENCE)));
	assert!(denied(disclose(&refused, CONTACTS_REFERENCE)), "the refusal is remembered");
	assert_eq!(
		futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner))
			.expect("readable"),
		None,
		"a refused product discloses nothing"
	);

	disclose(&allowed, CONTACTS_REFERENCE).expect("the user allowed it");
	disclose(&allowed, CONTACTS_REFERENCE).expect("and is not asked again");
	assert_eq!(
		platform
			.profile_disclosure_reviews
			.lock()
			.expect("profile disclosure review list mutex poisoned")
			.iter()
			.map(|review| review.product_id.as_str())
			.collect::<Vec<_>>(),
		["refused.dot", "seity.dot"],
		"one prompt per product, naming it"
	);
}

#[test]
fn profile_disclose_is_for_apps_and_screened_references_only() {
	let platform = consenting_platform();
	let worker = signed_in(
		profile_host_on(
			platform.clone(),
			ProductContext::new_with_execution(
				ProductId::for_test("seity.dot"),
				crate::platform::ExecutableKind::Worker,
			),
			None,
		),
		WALLET,
	);
	assert!(matches!(disclose(&worker, CONTACTS_REFERENCE), Err(CallError::Denied)));
	assert!(matches!(retract(&worker), Err(CallError::Denied)));

	let app = app_host(&platform, "seity.dot");
	for rejected in [String::new(), "a".repeat(2049), "seity contacts".to_string()] {
		assert!(matches!(
			disclose(&app, &rejected),
			Err(CallError::Domain(HostProfileDiscloseError::V1(
				v01::HostProfileDiscloseError::InvalidReference
			)))
		));
	}
	assert_eq!(
		futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner_of(&app)))
			.expect("readable"),
		None,
		"nothing unscreened is stored"
	);
	assert!(
		platform
			.profile_disclosure_reviews
			.lock()
			.expect("profile disclosure review list mutex poisoned")
			.is_empty(),
		"nor is the user asked about it"
	);

	let signed_out = profile_host_on(
		platform.clone(),
		ProductContext::new(ProductId::for_test("seity.dot")),
		None,
	);
	assert!(matches!(
		disclose(&signed_out, CONTACTS_REFERENCE),
		Err(CallError::Domain(HostProfileDiscloseError::V1(
			v01::HostProfileDiscloseError::NotConnected
		)))
	));
	assert!(matches!(
		retract(&signed_out),
		Err(CallError::Domain(HostProfileRetractError::V1(
			v01::HostProfileRetractError::NotConnected
		)))
	));
}

#[test]
fn profile_state_belongs_to_the_signed_in_wallet() {
	let platform = consenting_platform();
	let presented = Arc::new(RecordingProfilePlatform::default());
	let first = app_host(&platform, "seity.dot");
	let second = signed_in(
		profile_host_on(
			platform.clone(),
			ProductContext::new(ProductId::for_test("seity.dot")),
			Some(presented.clone()),
		),
		[0x58; 32],
	);
	disclose(&first, CONTACTS_REFERENCE).expect("disclosed");
	assert_eq!(
		futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner_of(&second)))
			.expect("readable"),
		None,
		"another wallet has disclosed nothing"
	);
	assert_eq!(retract(&second).expect("nothing to retract"), HostProfileRetractResponse::V1);
	assert!(
		futures::executor::block_on(profile::read_disclosure(platform.as_ref(), owner_of(&first)))
			.expect("readable")
			.is_some(),
		"and cannot withdraw the first wallet's"
	);

	// What one wallet's contact sent is not another wallet's.
	futures::executor::block_on(profile::record_received_reference(
		platform.as_ref(),
		owner_of(&first),
		"seity.dot",
		[0xa1; 32],
		"seity.dot".to_string(),
		1,
		Some(CONTACTS_REFERENCE.to_string()),
	))
	.expect("recorded");
	assert!(matches!(
		present_contact(&second, [0xa1; 32]),
		Err(CallError::Domain(HostProfilePresentContactError::V1(
			v01::HostProfilePresentContactError::NotShared
		)))
	));
}

#[test]
fn profile_present_contact_substitutes_the_reference_the_contact_sent() {
	let platform = stub_platform();
	let presented = Arc::new(RecordingProfilePlatform::default());
	let chat = signed_in(
		profile_host_on(
			platform.clone(),
			ProductContext::new(ProductId::for_test("egui-chat.dot")),
			Some(presented.clone()),
		),
		WALLET,
	);
	let owner = owner_of(&chat);
	let alice = [0xa1; 32];
	let bob = [0xb0; 32];
	let record = |timestamp, reference: Option<&str>| {
		// What the relay does when Alice's host sends her a frame.
		futures::executor::block_on(profile::record_received_reference(
			platform.as_ref(),
			owner,
			"egui-chat.dot",
			alice,
			"seity.dot".to_string(),
			timestamp,
			reference.map(str::to_string),
		))
		.expect("recorded");
	};
	record(1, Some(CONTACTS_REFERENCE));

	assert_eq!(
		present_contact(&chat, alice).expect("a contact who shared is presented"),
		HostProfilePresentContactResponse::V1
	);
	assert_eq!(
		presented.presented.lock().expect("presented mutex poisoned").as_slice(),
		[("egui-chat.dot".to_string(), CONTACTS_REFERENCE.to_string())],
		"a host without contact attribution presents the stored reference by default"
	);
	assert!(matches!(
		present_contact(&chat, bob),
		Err(CallError::Domain(HostProfilePresentContactError::V1(
			v01::HostProfilePresentContactError::NotShared
		)))
	));

	// Another product's contacts are not this product's.
	let other = signed_in(
		profile_host_on(
			platform.clone(),
			ProductContext::new(ProductId::for_test("other-chat.dot")),
			Some(presented.clone()),
		),
		WALLET,
	);
	assert!(matches!(
		present_contact(&other, alice),
		Err(CallError::Domain(HostProfilePresentContactError::V1(
			v01::HostProfilePresentContactError::NotShared
		)))
	));

	// A retraction from Alice's host withdraws what this host holds.
	record(2, None);
	assert!(matches!(
		present_contact(&chat, alice),
		Err(CallError::Domain(HostProfilePresentContactError::V1(
			v01::HostProfilePresentContactError::NotShared
		)))
	));

	assert!(matches!(
		present_contact(
			&profile_host_on(
				platform.clone(),
				ProductContext::new(ProductId::for_test("egui-chat.dot")),
				Some(presented),
			),
			alice,
		),
		Err(CallError::Domain(HostProfilePresentContactError::V1(
			v01::HostProfilePresentContactError::NotConnected
		)))
	));
	assert!(matches!(
		present_contact(
			&signed_in(
				profile_host_on(
					platform,
					ProductContext::new(ProductId::for_test("egui-chat.dot")),
					None,
				),
				WALLET,
			),
			alice,
		),
		Err(CallError::Unsupported)
	));
}

#[test]
fn profile_present_contact_names_the_contact_who_shared_it() {
	let platform = stub_platform();
	let presenter = Arc::new(RecordingContactProfilePlatform::default());
	let chat = signed_in(
		profile_host_on(
			platform.clone(),
			ProductContext::new(ProductId::for_test("egui-chat.dot")),
			Some(presenter.clone()),
		),
		WALLET,
	);
	let alice = [0xa1; 32];
	let record = |timestamp| {
		futures::executor::block_on(profile::record_received_reference(
			platform.as_ref(),
			owner_of(&chat),
			"egui-chat.dot",
			alice,
			"seity.dot".to_string(),
			timestamp,
			Some(CONTACTS_REFERENCE.to_string()),
		))
		.expect("recorded");
	};
	record(1_700_000_000_000);
	// Alice re-shares after changing the record behind the same reference.
	record(1_700_000_000_500);

	present_contact(&chat, alice).expect("presented");
	assert_eq!(
		presenter.contacts.lock().expect("contacts mutex poisoned").as_slice(),
		[(
			"egui-chat.dot".to_string(),
			crate::platform::PresentedContactProfile {
				shared: Some(crate::platform::SharedContactProfile {
					reference: CONTACTS_REFERENCE.to_string(),
					shared_at: 1_700_000_000_500,
				}),
				peer_identity: alice,
				// A paired host's Chat roster lives on the signing host.
				username: None,
			}
		)],
		"the host learns who sent the reference and when their newest share was, and no name \
         it does not know"
	);
	assert!(
		presenter.presented.lock().expect("presented mutex poisoned").is_empty(),
		"a contact presentation is not reported as a product-referenced one"
	);
}

/// A connection from `product` on `platform`, with `avatars` as the host's
/// profile adapter.
fn avatar_host(
	platform: &Arc<StubPlatform>,
	product: ProductContext,
	avatars: &Arc<RecordingAvatarHost>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, _) = runtime_config(product.product_id.as_str());
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		crate::Spawner::for_test(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.profile_platform = Some(avatars.clone() as Arc<dyn crate::platform::ProfilePlatform>);
	ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	)
}

fn egui_chat() -> ProductContext {
	ProductContext::new(ProductId::for_test("egui-chat.dot"))
}

fn avatar_rect(x: i32, y: i32, side: u32) -> v01::AvatarRect {
	v01::AvatarRect { x, y, width: side, height: side }
}

const AVATAR_CLIP: v01::AvatarRect = v01::AvatarRect { x: 0, y: 64, width: 360, height: 576 };

/// A 360 by 640 placement of one 44-unit avatar per `(slot, peer)`, one row
/// apart.
fn avatar_placement(slots: &[(u32, [u8; 32])]) -> v01::HostProfilePlaceContactAvatarsRequest {
	v01::HostProfilePlaceContactAvatarsRequest {
		surface_width: 360,
		surface_height: 640,
		slots: slots
			.iter()
			.map(|&(slot, peer_identity)| v01::ContactAvatarSlot {
				slot,
				peer_identity,
				rect: avatar_rect(16, 80 + 56 * slot as i32, 44),
				clip: AVATAR_CLIP,
			})
			.collect(),
	}
}

/// What the host is handed for `slot` of [`avatar_placement`], shared by a
/// frame sent at time 1.
fn placed_avatar(slot: u32, reference: &str) -> crate::platform::PlacedAvatar {
	crate::platform::PlacedAvatar {
		slot,
		rect: avatar_rect(16, 80 + 56 * slot as i32, 44),
		clip: AVATAR_CLIP,
		shared_at: 1,
		reference: reference.to_string(),
	}
}

fn placed_avatars(avatars: Vec<crate::platform::PlacedAvatar>) -> crate::platform::PlacedAvatars {
	crate::platform::PlacedAvatars { surface_width: 360, surface_height: 640, avatars }
}

/// Place as a v0.1 caller, answered as the dispatcher answers one.
fn place_avatars(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	request: v01::HostProfilePlaceContactAvatarsRequest,
) -> Result<HostProfilePlaceContactAvatarsResponse, CallError<HostProfilePlaceContactAvatarsError>>
{
	use truapi::versioned::{FromLatest, IntoLatest};
	futures::executor::block_on(Profile::place_contact_avatars(
		host,
		&CallContext::default(),
		HostProfilePlaceContactAvatarsRequest::V1(request),
	))
	.map(|response| {
		let () = response.into_latest();
		HostProfilePlaceContactAvatarsResponse::from_latest((), 1)
	})
	.map_err(|error| truapi::frame::downgrade_call_error(error, 1))
}

/// Place as a v0.2 caller, which may add the user's own avatar.
fn place_profile_avatars(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	request: v02::HostProfilePlaceContactAvatarsRequest,
) -> Result<HostProfilePlaceContactAvatarsResponse, CallError<HostProfilePlaceContactAvatarsError>>
{
	futures::executor::block_on(Profile::place_contact_avatars(
		host,
		&CallContext::default(),
		HostProfilePlaceContactAvatarsRequest::V2(request),
	))
}

#[test]
fn handle_avatars_render_personal_profiles_without_reviving_removed_contacts_on_redraw() {
	use truapi::latest::{ContactAvatarSlot, ContactHandle, ProfileContact};
	let platform = stub_platform();
	let account = [0xa1; 32];
	let contacts = StubContactsPlatform::picking(account);
	let avatars = Arc::new(RecordingAvatarHost::default());
	let host = contacts_host_with(
		"notes.dot",
		platform.clone(),
		Some(contacts.clone()),
		true,
		|adapters, _| adapters.profile_platform = Some(avatars.clone()),
	);
	let handle = picked_handle(&host);
	let owner = owner_of(&host);
	futures::executor::block_on(profile::record_personal_received_reference(
		platform.as_ref(),
		owner,
		account,
		"seity.dot".into(),
		1,
		1,
		Some(CONTACTS_REFERENCE.into()),
	))
	.unwrap();
	let request = truapi::latest::HostProfilePlaceContactAvatarsRequest {
		surface_width: 360,
		surface_height: 640,
		own: None,
		slots: [handle, ContactHandle { bytes: [0xee; 32] }]
			.into_iter()
			.enumerate()
			.map(|(index, handle)| ContactAvatarSlot {
				slot: index as u32,
				contact: ProfileContact::Handle { handle },
				rect: avatar_rect(16, 80 + 56 * index as i32, 44),
				clip: AVATAR_CLIP,
			})
			.collect(),
	};
	assert_eq!(
		futures::executor::block_on(Profile::place_contact_avatars(
			&host,
			&CallContext::default(),
			HostProfilePlaceContactAvatarsRequest::V3(request),
		)),
		Ok(HostProfilePlaceContactAvatarsResponse::V3),
	);
	assert_eq!(
		avatars.placements(),
		vec![("notes.dot".to_string(), placed_avatars(vec![placed_avatar(0, CONTACTS_REFERENCE)]))],
	);
	contacts.listed.lock().expect("listed mutex poisoned").clear();
	host.connection.services.contact_handle_cache.clear();
	host.connection
		.services
		.contact_avatars
		.contacts_changed(&host.connection.services.spawner);
	let empty = ("notes.dot".to_string(), placed_avatars(Vec::new()));
	assert_eq!(avatars.wait_for(3)[1..], [empty.clone(), empty.clone()]);
	host.connection
		.services
		.contact_avatars
		.redraw_owner(owner, &host.connection.services.spawner);
	assert_eq!(
		avatars.wait_for(4)[3],
		empty,
		"a later profile update cannot reuse the removed handle's account"
	);
}

#[test]
fn peer_and_own_avatars_are_discarded_after_a_wallet_switch_during_storage_read() {
	for own in [false, true] {
		let platform = consenting_platform();
		let avatars = Arc::new(RecordingAvatarHost::default());
		let host = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
		let owner = owner_of(&host);
		disclose(&host, CONTACTS_REFERENCE).unwrap();
		futures::executor::block_on(profile::record_received_reference(
			platform.as_ref(),
			owner,
			"egui-chat.dot",
			[0xa1; 32],
			"seity.dot".into(),
			1,
			Some(CONTACTS_REFERENCE.into()),
		))
		.unwrap();
		let mut request = truapi::versioned::IntoLatest::into_latest(
			HostProfilePlaceContactAvatarsRequest::V1(avatar_placement(&[(0, [0xa1; 32])])),
		);
		if own {
			request.own = Some(truapi::latest::OwnAvatarSlot {
				slot: 1,
				rect: avatar_rect(16, 16, 44),
				clip: AVATAR_CLIP,
			});
		}
		let key = if own {
			owner.disclosure_key()
		} else {
			CoreStorageKey::ProfileReferencesReceived {
				root_public_key: owner.root_public_key,
				genesis_hash: owner.genesis_hash,
				product_id: "egui-chat.dot".into(),
			}
		};
		let (release, gate) = futures::channel::oneshot::channel();
		*platform.core_storage_read_gate.lock() =
			Some((crate::test_support::core_storage_test_key(key), gate));
		futures::executor::block_on(async {
			let context = CallContext::default();
			let operation = Profile::place_contact_avatars(
				&host,
				&context,
				HostProfilePlaceContactAvatarsRequest::V3(request),
			);
			futures::pin_mut!(operation);
			assert!(futures::poll!(operation.as_mut()).is_pending());
			host.test_session_state()
				.set_session(SessionInfo { public_key: [0x99; 32], ..session_info() });
			release.send(()).unwrap();
			assert_eq!(operation.await, Ok(HostProfilePlaceContactAvatarsResponse::V3));
		});
		assert_eq!(
			avatars.placements(),
			vec![("egui-chat.dot".into(), placed_avatars(Vec::new()),)]
		);
	}
}

#[test]
fn profile_session_change_clears_and_forgets_a_stationary_peer_avatar() {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let host = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let owner = owner_of(&host);
	futures::executor::block_on(profile::record_received_reference(
		platform.as_ref(),
		owner,
		"egui-chat.dot",
		[0xa1; 32],
		"seity.dot".into(),
		1,
		Some(CONTACTS_REFERENCE.into()),
	))
	.unwrap();
	place_avatars(&host, avatar_placement(&[(0, [0xa1; 32])])).unwrap();
	host.test_session_state().clear_session();
	host.connection.services.contacts_session_changed();
	assert_eq!(avatars.wait_for(2)[1], ("egui-chat.dot".into(), placed_avatars(Vec::new()),));
	host.test_session_state()
		.set_session(SessionInfo { public_key: WALLET, ..session_info() });
	let spawner = crate::Spawner::with_test_scheduler(futures::executor::block_on);
	host.connection.services.contact_avatars.redraw_owner(owner, &spawner);
	assert_eq!(avatars.placements().len(), 2);
}

#[test]
fn failed_avatar_replacement_still_clears_the_previous_layer_on_teardown() {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let host = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let owner = owner_of(&host);
	futures::executor::block_on(profile::record_received_reference(
		platform.as_ref(),
		owner,
		"egui-chat.dot",
		[0xa1; 32],
		"seity.dot".into(),
		1,
		Some(CONTACTS_REFERENCE.into()),
	))
	.unwrap();
	place_avatars(&host, avatar_placement(&[(0, [0xa1; 32])])).unwrap();
	platform
		.core_read_failures
		.lock()
		.insert(crate::test_support::core_storage_test_key(
			CoreStorageKey::ProfileReferencesReceived {
				root_public_key: owner.root_public_key,
				genesis_hash: owner.genesis_hash,
				product_id: "egui-chat.dot".into(),
			},
		));
	assert!(place_avatars(&host, avatar_placement(&[(1, [0xa1; 32])])).is_err());
	drop(host);
	assert_eq!(avatars.wait_for(2)[1], ("egui-chat.dot".into(), placed_avatars(Vec::new()),));
}

#[test]
fn handle_avatar_redraw_does_not_resolve_under_a_signed_out_wallet() {
	let platform = stub_platform();
	let account = [0xa1; 32];
	let contacts = StubContactsPlatform::picking(account);
	let avatars = Arc::new(RecordingAvatarHost::default());
	let host =
		contacts_host_with("notes.dot", platform.clone(), Some(contacts), true, |adapters, _| {
			adapters.profile_platform = Some(avatars.clone())
		});
	let handle = picked_handle(&host);
	let owner = owner_of(&host);
	futures::executor::block_on(profile::record_personal_received_reference(
		platform.as_ref(),
		owner,
		account,
		"seity.dot".into(),
		1,
		1,
		Some(CONTACTS_REFERENCE.into()),
	))
	.unwrap();
	let request = truapi::latest::HostProfilePlaceContactAvatarsRequest {
		surface_width: 360,
		surface_height: 640,
		own: None,
		slots: vec![truapi::latest::ContactAvatarSlot {
			slot: 0,
			contact: truapi::latest::ProfileContact::Handle { handle },
			rect: avatar_rect(16, 80, 44),
			clip: AVATAR_CLIP,
		}],
	};
	futures::executor::block_on(Profile::place_contact_avatars(
		&host,
		&CallContext::default(),
		HostProfilePlaceContactAvatarsRequest::V3(request),
	))
	.unwrap();
	host.test_session_state().clear_session();
	host.connection
		.services
		.contact_avatars
		.redraw_owner(owner, &host.connection.services.spawner);
	assert_eq!(
		avatars.wait_for(2),
		vec![
			("notes.dot".to_string(), placed_avatars(vec![placed_avatar(0, CONTACTS_REFERENCE)])),
			("notes.dot".to_string(), placed_avatars(Vec::new())),
		]
	);
}

#[test]
fn own_avatar_placement_draws_the_disclosed_profile_without_returning_its_reference() {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let chat = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let owner = owner_of(&chat);
	futures::executor::block_on(profile::write_disclosure(
		platform.as_ref(),
		owner,
		&profile::Disclosure {
			product_id: "seity.dot".to_string(),
			reference: CONTACTS_REFERENCE.to_string(),
			revision: 7,
			all_chat_apps: true,
			app_products: Vec::new(),
			contacts: Vec::new(),
		},
	))
	.expect("own disclosure stored");

	assert_eq!(
		place_profile_avatars(
			&chat,
			v02::HostProfilePlaceContactAvatarsRequest {
				surface_width: 360,
				surface_height: 640,
				own: Some(v02::OwnAvatarSlot {
					slot: 0,
					rect: avatar_rect(16, 80, 44),
					clip: AVATAR_CLIP,
				}),
				slots: Vec::new(),
			},
		)
		.expect("own placement accepted"),
		HostProfilePlaceContactAvatarsResponse::V2
	);
	assert_eq!(
		avatars.placements(),
		[(
			"egui-chat.dot".to_string(),
			placed_avatars(vec![crate::platform::PlacedAvatar {
				shared_at: 7,
				..placed_avatar(0, CONTACTS_REFERENCE)
			}])
		)]
	);
}

#[test]
fn own_and_contact_slots_share_one_slot_namespace() {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let chat = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let mut request = truapi::versioned::IntoLatest::into_latest(
		HostProfilePlaceContactAvatarsRequest::V1(avatar_placement(&[(0, [0xa1; 32])])),
	);
	request.own =
		Some(v02::OwnAvatarSlot { slot: 0, rect: avatar_rect(16, 16, 44), clip: AVATAR_CLIP });
	assert!(matches!(
		futures::executor::block_on(Profile::place_contact_avatars(
			&chat,
			&CallContext::default(),
			HostProfilePlaceContactAvatarsRequest::V3(request),
		)),
		Err(CallError::Domain(HostProfilePlaceContactAvatarsError::V3(
			v01::HostProfilePlaceContactAvatarsError::Unknown { .. }
		)))
	));
	assert!(avatars.placements().is_empty());
}

#[test]
fn contact_avatars_are_drawn_only_for_contacts_sharing_with_this_product_and_the_answer_hides_which()
 {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let chat = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let owner = owner_of(&chat);
	let (alice, bob, carol, dave) = ([0xa1; 32], [0xb0; 32], [0xca; 32], [0xda; 32]);
	let alice_reference = format!("{CONTACTS_REFERENCE}a1");
	let record = |product_id: &str, peer, timestamp, reference: Option<&str>| {
		futures::executor::block_on(profile::record_received_reference(
			platform.as_ref(),
			owner,
			product_id,
			peer,
			"seity.dot".to_string(),
			timestamp,
			reference.map(str::to_string),
		))
		.expect("recorded");
	};
	record("egui-chat.dot", alice, 1, Some(&alice_reference));
	record("egui-chat.dot", bob, 1, Some(CONTACTS_REFERENCE));
	record("egui-chat.dot", bob, 2, None);
	// Shared with the user through another chat product only.
	record("other-chat.dot", dave, 1, Some(CONTACTS_REFERENCE));

	// Alice appears twice, as a list row and in the conversation header.
	assert_eq!(
		place_avatars(
			&chat,
			avatar_placement(&[(0, alice), (1, bob), (2, carol), (3, dave), (4, alice)]),
		)
		.expect("a well-formed placement is accepted"),
		HostProfilePlaceContactAvatarsResponse::V1
	);
	// Nobody on screen shares a profile: the product is answered the same.
	assert_eq!(
		place_avatars(&chat, avatar_placement(&[(2, carol), (3, dave)]))
			.expect("the answer does not depend on who shared"),
		HostProfilePlaceContactAvatarsResponse::V1
	);
	assert_eq!(
		place_avatars(&chat, avatar_placement(&[])).expect("an empty placement clears"),
		HostProfilePlaceContactAvatarsResponse::V1
	);
	assert_eq!(
		avatars.placements(),
		vec![
			(
				"egui-chat.dot".to_string(),
				placed_avatars(vec![
					placed_avatar(0, &alice_reference),
					placed_avatar(4, &alice_reference),
				]),
			),
			("egui-chat.dot".to_string(), placed_avatars(Vec::new())),
			("egui-chat.dot".to_string(), placed_avatars(Vec::new())),
		],
		"only a current reference shared with this product is drawn, and a withdrawn one is not"
	);
}

#[test]
fn contact_avatars_surface_only_the_hosts_own_unsupported() {
	let platform = stub_platform();
	let alice = [0xa1; 32];
	let owner = owner_of(&app_host(&platform, "egui-chat.dot"));
	futures::executor::block_on(profile::record_received_reference(
		platform.as_ref(),
		owner,
		"egui-chat.dot",
		alice,
		"seity.dot".to_string(),
		1,
		Some(CONTACTS_REFERENCE.to_string()),
	))
	.expect("recorded");
	let answered = |answer| {
		let avatars = Arc::new(RecordingAvatarHost { answer: Some(answer), ..Default::default() });
		place_avatars(
			&signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET),
			avatar_placement(&[(0, alice)]),
		)
	};

	// A drawing failure could depend on which avatars the host was handed,
	// so it does not reach the product.
	assert_eq!(
		answered(v01::HostProfilePlaceContactAvatarsError::Unknown {
			reason: "avatar image failed to load".to_string(),
		})
		.expect("a host failure is not reported"),
		HostProfilePlaceContactAvatarsResponse::V1
	);
	assert!(matches!(
		answered(v01::HostProfilePlaceContactAvatarsError::Unsupported),
		Err(CallError::Domain(HostProfilePlaceContactAvatarsError::V1(
			v01::HostProfilePlaceContactAvatarsError::Unsupported
		)))
	));
}

#[test]
fn malformed_contact_avatar_placements_are_refused_before_the_host_sees_them() {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let chat = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let peer = [0xa1; 32];
	let with_rect = |rect| {
		let mut request = avatar_placement(&[(0, peer)]);
		request.slots[0].rect = rect;
		request
	};
	let with_surface = |surface_width, surface_height| v01::HostProfilePlaceContactAvatarsRequest {
		surface_width,
		surface_height,
		..avatar_placement(&[(0, peer)])
	};
	let slots =
		|count: u32| avatar_placement(&(0..count).map(|slot| (slot, peer)).collect::<Vec<_>>());

	let accepted = [
		slots(64),
		with_surface(1, 1),
		with_surface(16384, 16384),
		with_rect(avatar_rect(-20, -20, 1)),
		with_rect(avatar_rect(0, 0, 1024)),
	];
	let refused = [
		slots(65),
		with_surface(0, 640),
		with_surface(360, 0),
		with_surface(16385, 640),
		with_surface(360, 16385),
		with_rect(v01::AvatarRect { x: 0, y: 0, width: 44, height: 45 }),
		with_rect(avatar_rect(0, 0, 0)),
		with_rect(avatar_rect(0, 0, 1025)),
		avatar_placement(&[(3, peer), (3, [0xb0; 32])]),
	];
	for request in accepted.clone() {
		assert_eq!(
			place_avatars(&chat, request).expect("the bounds are inclusive"),
			HostProfilePlaceContactAvatarsResponse::V1
		);
	}
	for request in refused {
		assert!(matches!(
			place_avatars(&chat, request),
			Err(CallError::Domain(HostProfilePlaceContactAvatarsError::V1(
				v01::HostProfilePlaceContactAvatarsError::Unknown { .. }
			)))
		));
	}
	assert_eq!(
		avatars.placements().len(),
		accepted.len(),
		"a refused placement never reaches the host"
	);
}

#[test]
fn contact_avatars_need_an_app_a_host_that_draws_them_and_a_signed_in_user() {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let worker = signed_in(
		avatar_host(
			&platform,
			ProductContext::new_with_execution(
				ProductId::for_test("egui-chat.dot"),
				crate::platform::ExecutableKind::Worker,
			),
			&avatars,
		),
		WALLET,
	);
	assert!(matches!(place_avatars(&worker, avatar_placement(&[])), Err(CallError::Denied)));
	assert!(matches!(
		place_avatars(&app_host(&platform, "egui-chat.dot"), avatar_placement(&[])),
		Err(CallError::Unsupported)
	));

	let chat = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let alice = [0xa1; 32];
	futures::executor::block_on(profile::record_received_reference(
		platform.as_ref(),
		owner_of(&chat),
		"egui-chat.dot",
		alice,
		"seity.dot".to_string(),
		1,
		Some(CONTACTS_REFERENCE.to_string()),
	))
	.expect("recorded");
	place_avatars(&chat, avatar_placement(&[(0, alice)])).expect("placed");
	chat.test_session_state().clear_session();
	assert!(matches!(
		place_avatars(&chat, avatar_placement(&[(0, alice)])),
		Err(CallError::Domain(HostProfilePlaceContactAvatarsError::V1(
			v01::HostProfilePlaceContactAvatarsError::NotConnected
		)))
	));
	assert_eq!(
		avatars.placements(),
		vec![
			(
				"egui-chat.dot".to_string(),
				placed_avatars(vec![placed_avatar(0, CONTACTS_REFERENCE)]),
			),
			("egui-chat.dot".to_string(), placed_avatars(Vec::new())),
		],
		"avatars drawn for a wallet that signed out are cleared"
	);
}

/// The game product's runtime over `platform`, with `game` installed when
/// given and no session.
fn game_host(
	kind: crate::platform::ExecutableKind,
	platform: Arc<StubPlatform>,
	game: Option<Arc<RecordingGamePlatform>>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	game_host_for(GAME_PRODUCT, kind, platform, game)
}

/// [`game_host`] for an arbitrary `product_id`.
fn game_host_for(
	product_id: &str,
	kind: crate::platform::ExecutableKind,
	platform: Arc<StubPlatform>,
	game: Option<Arc<RecordingGamePlatform>>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, _) = runtime_config(product_id);
	let product = ProductContext::new_with_execution(ProductId::for_test(product_id), kind);
	let platform: Arc<dyn Platform> = platform;
	let services = RuntimeServices::new(
		platform,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.game_platform = game.map(|game| game as Arc<dyn crate::platform::GamePlatform>);
	ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	)
}

fn remind(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	starts_at: u64,
) -> Result<HostRemindNextGameResponse, CallError<HostRemindNextGameError>> {
	remind_with(host, &CallContext::default(), starts_at)
}

fn remind_with(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	cx: &CallContext,
	starts_at: u64,
) -> Result<HostRemindNextGameResponse, CallError<HostRemindNextGameError>> {
	futures::executor::block_on(Game::remind_next_game(
		host,
		cx,
		HostRemindNextGameRequest::V1(v01::HostRemindNextGameRequest { starts_at }),
	))
}

fn remind_v2(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	starts_at: u64,
) -> Result<HostRemindNextGameResponse, CallError<HostRemindNextGameError>> {
	futures::executor::block_on(Game::remind_next_game(
		host,
		&CallContext::default(),
		HostRemindNextGameRequest::V2(v01::HostRemindNextGameRequest { starts_at }),
	))
}

fn cancel(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<HostCancelNextGameResponse, CallError<HostCancelNextGameError>> {
	futures::executor::block_on(Game::cancel_next_game(
		host,
		&CallContext::default(),
		HostCancelNextGameRequest::V1(v01::HostCancelNextGameRequest {}),
	))
}

fn scheduled(game: &RecordingGamePlatform) -> Vec<(String, u64)> {
	game.scheduled.lock().expect("scheduled mutex poisoned").clone()
}

fn prompts(platform: &StubPlatform) -> Vec<v01::HostDevicePermissionRequest> {
	platform
		.device_permission_requests
		.lock()
		.expect("device permission list mutex poisoned")
		.clone()
}

#[test]
fn game_is_unsupported_without_an_adapter_and_open_to_apps_and_workers_without_a_session() {
	let no_adapter = game_host(crate::platform::ExecutableKind::App, stub_platform(), None);
	std::assert_matches!(remind(&no_adapter, FUTURE_START), Err(CallError::Unsupported));
	std::assert_matches!(cancel(&no_adapter), Err(CallError::Unsupported));

	for kind in [crate::platform::ExecutableKind::App, crate::platform::ExecutableKind::Worker] {
		let game = Arc::new(RecordingGamePlatform::default());
		let host = game_host(kind, stub_platform(), Some(game.clone()));
		assert_eq!(remind(&host, FUTURE_START), Ok(HostRemindNextGameResponse::V1), "{kind:?}");
		assert_eq!(cancel(&host), Ok(HostCancelNextGameResponse::V1), "{kind:?}");
		assert_eq!(scheduled(&game), vec![(GAME_PRODUCT.to_string(), FUTURE_START)], "{kind:?}");
	}
}

/// The game product needs no per-product consent: a remembered denial of any
/// device capability still lets the reminder reach the host, unprompted.
#[test]
fn remind_next_game_asks_for_no_permission() {
	let platform = Arc::new(StubPlatform {
		device_permission_decisions: Mutex::new(
			[crate::platform::PermissionDecision::Deny, crate::platform::PermissionDecision::Deny]
				.into(),
		),
		..Default::default()
	});
	let game = Arc::new(RecordingGamePlatform::default());
	let host =
		game_host(crate::platform::ExecutableKind::Worker, platform.clone(), Some(game.clone()));

	assert_eq!(
		(remind(&host, FUTURE_START), scheduled(&game), prompts(&platform)),
		(
			Ok(HostRemindNextGameResponse::V1),
			vec![(GAME_PRODUCT.to_string(), FUTURE_START)],
			vec![],
		)
	);
}

#[test]
fn contact_avatars_are_redrawn_for_their_wallet_and_cleared_when_the_connection_goes() {
	let platform = stub_platform();
	let avatars = Arc::new(RecordingAvatarHost::default());
	let chat = signed_in(avatar_host(&platform, egui_chat(), &avatars), WALLET);
	let services = chat.connection.services().clone();
	let owner = owner_of(&chat);
	let alice = [0xa1; 32];
	place_avatars(&chat, avatar_placement(&[(0, alice)])).expect("placed");

	futures::executor::block_on(profile::record_received_reference(
		platform.as_ref(),
		owner,
		"egui-chat.dot",
		alice,
		"seity.dot".to_string(),
		1,
		Some(CONTACTS_REFERENCE.to_string()),
	))
	.expect("recorded");
	// What another wallet's contacts share, or another product's, is not
	// this placement's business.
	let other_wallet = profile::ProfileOwner { root_public_key: [0x99; 32], ..owner };
	services
		.contact_avatars
		.redraw(other_wallet, "egui-chat.dot", &services.spawner);
	services.contact_avatars.redraw(owner, "other-chat.dot", &services.spawner);
	services.contact_avatars.redraw(owner, "egui-chat.dot", &services.spawner);
	assert_eq!(
		avatars.wait_for(2),
		vec![
			("egui-chat.dot".to_string(), placed_avatars(Vec::new())),
			(
				"egui-chat.dot".to_string(),
				placed_avatars(vec![placed_avatar(0, CONTACTS_REFERENCE)]),
			),
		]
	);

	drop(chat);
	assert_eq!(
		avatars.wait_for(3)[2],
		("egui-chat.dot".to_string(), placed_avatars(Vec::new())),
		"a connection that goes away takes its avatars with it"
	);
	services.contact_avatars.redraw(owner, "egui-chat.dot", &services.spawner);
	assert_eq!(avatars.placements().len(), 3, "nothing is redrawn for a connection that is gone");
}

#[test]
fn remind_next_game_rejects_a_past_start_without_calling_the_host() {
	let game = Arc::new(RecordingGamePlatform::default());
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));

	assert_eq!(
		(remind(&host, 0), scheduled(&game)),
		(
			Err(CallError::Domain(HostRemindNextGameError::V1(
				v01::HostRemindNextGameError::StartsInPast
			))),
			vec![],
		)
	);
}

/// A version 2 caller decodes its domain error under the version 2 tag, so a
/// past start must not come back tagged as version 1.
#[test]
fn remind_next_game_refuses_a_version_2_past_start_under_the_version_2_tag() {
	let game = Arc::new(RecordingGamePlatform::default());
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));

	assert_eq!(
		(remind_v2(&host, 0), scheduled(&game)),
		(
			Err(CallError::Domain(HostRemindNextGameError::V2(
				v01::HostRemindNextGameError::StartsInPast
			))),
			vec![],
		)
	);
}

#[test]
fn remind_next_game_schedules_nothing_for_a_withdrawn_call() {
	let game = Arc::new(RecordingGamePlatform::default());
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));
	let cx = CallContext::default();
	cx.cancel().cancel();

	assert_eq!(
		(remind_with(&host, &cx, FUTURE_START), scheduled(&game)),
		(Err(CallError::Cancelled), vec![])
	);
}

#[test]
fn cancel_next_game_delegates() {
	let game = Arc::new(RecordingGamePlatform::default());
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));

	assert_eq!(
		(cancel(&host), game.cancelled.lock().expect("cancelled mutex poisoned").clone(),),
		(Ok(HostCancelNextGameResponse::V1), vec![GAME_PRODUCT.to_string()],)
	);
}

#[test]
fn game_host_failures_reach_the_product_with_their_reason() {
	let game = Arc::new(RecordingGamePlatform {
		failure: Some("alarm store unavailable"),
		..Default::default()
	});
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));

	assert_eq!(
		(remind(&host, FUTURE_START), cancel(&host), scheduled(&game)),
		(
			Err(CallError::HostFailure { reason: "alarm store unavailable".to_string() }),
			Err(CallError::Domain(HostCancelNextGameError::V1(truapi::latest::GenericError {
				reason: "alarm store unavailable".to_string(),
			}))),
			vec![],
		)
	);
}

/// A version 2 caller learns which prompts the host consulted for the
/// reminder it now holds, exactly as the host reported them.
#[test]
fn a_version_2_reminder_returns_what_the_host_asked() {
	let reply = truapi::latest::HostRemindNextGameResponse {
		alarm: truapi::latest::GameReminderPermission::NotAsked,
		notifications: truapi::latest::GameReminderPermission::Granted,
		calendar: truapi::latest::GameReminderPermission::Granted,
	};
	let game = Arc::new(RecordingGamePlatform { reply: Some(reply), ..Default::default() });
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));

	assert_eq!(
		(remind_v2(&host, FUTURE_START), scheduled(&game)),
		(Ok(HostRemindNextGameResponse::V2(reply)), vec![(GAME_PRODUCT.to_string(), FUTURE_START)],)
	);
}

/// The deployed version 1 worker decodes only an empty success, so it keeps
/// getting one whatever the host reported.
#[test]
fn a_version_1_reminder_still_returns_an_empty_success() {
	let game = Arc::new(RecordingGamePlatform::default());
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));

	assert_eq!(
		(remind(&host, FUTURE_START), remind_v2(&host, FUTURE_START)),
		(
			Ok(HostRemindNextGameResponse::V1),
			Ok(HostRemindNextGameResponse::V2(ALARM_AND_CALENDAR))
		)
	);
}

/// A refused permission stays a host failure with its reason in both versions,
/// so the version 1 worker is refused as well.
#[test]
fn a_refused_reminder_reaches_both_versions_as_a_host_failure() {
	let game = Arc::new(RecordingGamePlatform {
		failure: Some("calendar access is turned off"),
		..Default::default()
	});
	let host =
		game_host(crate::platform::ExecutableKind::Worker, stub_platform(), Some(game.clone()));
	let refused = || CallError::HostFailure { reason: "calendar access is turned off".to_string() };

	assert_eq!(
		(remind(&host, FUTURE_START), remind_v2(&host, FUTURE_START), scheduled(&game)),
		(Err(refused()), Err(refused()), vec![])
	);
}

/// The Game API serves Jollity alone: a subname of the game product is a
/// different publisher, and so is every other product.
#[test]
fn game_is_unsupported_for_every_product_but_the_game() {
	for product_id in ["game.dot", "app.dim2.dot", "dim2x.paseo"] {
		let game = Arc::new(RecordingGamePlatform::default());
		let host = game_host_for(
			product_id,
			crate::platform::ExecutableKind::App,
			stub_platform(),
			Some(game.clone()),
		);

		std::assert_matches!(
			remind(&host, FUTURE_START),
			Err(CallError::Unsupported),
			"{product_id}"
		);
		std::assert_matches!(cancel(&host), Err(CallError::Unsupported), "{product_id}");
		assert_eq!(scheduled(&game), vec![], "{product_id}");
	}

	for product_id in ["dim2.dot", "dim2.paseo", "dim2.testnet"] {
		let game = Arc::new(RecordingGamePlatform::default());
		let host = game_host_for(
			product_id,
			crate::platform::ExecutableKind::App,
			stub_platform(),
			Some(game),
		);
		assert_eq!(remind(&host, FUTURE_START), Ok(HostRemindNextGameResponse::V1), "{product_id}");
	}
}

struct RecordingFundingPlatform {
	outcome: crate::platform::FundingPresentOutcome,
	presented: Mutex<Vec<(Option<ProductId>, crate::platform::FundingPresentation)>>,
	announced: Mutex<Vec<String>>,
	framed: Mutex<Vec<truapi::latest::FundingFrameTarget>>,
	closed: Mutex<Vec<String>>,
	/// The sessions whose provider asked to show a screen, in order.
	requested: Mutex<Vec<String>>,
	/// The services whose waiting frames this host opens as soon as they are
	/// asked for, as a host does while the user looks at the session.
	opens: std::sync::OnceLock<std::sync::Weak<RuntimeServices>>,
	country: Option<String>,
	in_progress: Mutex<Vec<bool>>,
	quote_lists: Mutex<Vec<(String, crate::platform::FundingQuoteList)>>,
	withdrawn: Mutex<Vec<String>>,
}

impl RecordingFundingPlatform {
	fn answering(outcome: crate::platform::FundingPresentOutcome) -> Arc<Self> {
		Arc::new(Self {
			outcome,
			presented: Mutex::new(Vec::new()),
			announced: Mutex::new(Vec::new()),
			framed: Mutex::new(Vec::new()),
			closed: Mutex::new(Vec::new()),
			requested: Mutex::new(Vec::new()),
			opens: std::sync::OnceLock::new(),
			country: None,
			in_progress: Mutex::new(Vec::new()),
			quote_lists: Mutex::new(Vec::new()),
			withdrawn: Mutex::new(Vec::new()),
		})
	}

	/// The quote lists session `intent`'s host was shown, in order.
	fn quote_lists(&self, intent: &str) -> Vec<crate::platform::FundingQuoteList> {
		self.quote_lists
			.lock()
			.expect("quote lists mutex poisoned")
			.iter()
			.filter(|(shown_for, _)| shown_for == intent)
			.map(|(_, list)| list.clone())
			.collect()
	}

	/// Open every provider frame `services` hold as soon as it is asked for.
	fn open_frames_of(&self, services: &Arc<RuntimeServices>) {
		assert!(self.opens.set(Arc::downgrade(services)).is_ok(), "opens set once");
	}

	fn in_country(country: &str) -> Arc<Self> {
		Arc::new(Self {
			country: Some(country.to_string()),
			..Arc::into_inner(Self::answering(crate::platform::FundingPresentOutcome::Started))
				.expect("only reference")
		})
	}
}

#[async_trait::async_trait]
impl crate::platform::FundingPlatform for RecordingFundingPlatform {
	async fn present_funding(
		&self,
		product: Option<&ProductContext>,
		session: crate::platform::FundingPresentation,
	) -> Result<crate::platform::FundingPresentOutcome, truapi::latest::GenericError> {
		self.presented
			.lock()
			.expect("presented mutex poisoned")
			.push((product.map(|product| product.product_id.clone()), session));
		Ok(self.outcome)
	}

	async fn present_provider_frame(
		&self,
		_provider: &ProductContext,
		_intent: String,
		target: truapi::latest::FundingFrameTarget,
	) -> Result<truapi::latest::FundingFrameOutcome, truapi::latest::GenericError> {
		self.framed.lock().expect("framed mutex poisoned").push(target);
		Ok(truapi::latest::FundingFrameOutcome::Closed)
	}

	fn close_provider_frame(&self, _provider: &ProductContext, intent: String) {
		self.closed.lock().expect("closed mutex poisoned").push(intent);
	}

	fn provider_frame_requested(&self, _provider: &ProductContext, intent: String) {
		self.requested.lock().expect("requested mutex poisoned").push(intent.clone());
		if let Some(services) = self.opens.get().and_then(std::sync::Weak::upgrade) {
			services.funding().open_frame(&intent);
		}
	}

	async fn detected_country(&self) -> Option<String> {
		self.country.clone()
	}

	fn funding_session_changed(
		&self,
		intent: String,
		_status: truapi::latest::HostFundingStatusSubscribeItem,
	) {
		self.announced.lock().expect("announced mutex poisoned").push(intent);
	}

	fn funding_quotes_changed(
		&self,
		intent: String,
		quotes: Option<crate::platform::FundingQuoteList>,
	) {
		match quotes {
			Some(quotes) => self
				.quote_lists
				.lock()
				.expect("quote lists mutex poisoned")
				.push((intent, quotes)),
			None => self.withdrawn.lock().expect("withdrawn mutex poisoned").push(intent),
		}
	}
}

impl crate::runtime::FundingFeed for RecordingFundingPlatform {
	fn funding_session_changed(&self, _intent: String) {}

	fn funding_in_progress_changed(&self, in_progress: bool) {
		self.in_progress.lock().expect("in-progress mutex poisoned").push(in_progress);
	}

	fn funding_options_changed(&self, _intent: String) {}
}

fn funding_services() -> Arc<RuntimeServices> {
	funding_services_on(&crate::store::open_memory_core_db(), Spawner::for_test())
}

/// Services over `db`, which keeps their funding sessions across a restart.
fn funding_services_on(db: &crate::store::Db, spawner: Spawner) -> Arc<RuntimeServices> {
	funding_services_with(stub_platform(), db, spawner)
}

/// Services over `platform`, which keeps what they cache across a restart,
/// with a core database of their own.
fn funding_services_over(platform: Arc<dyn Platform>) -> Arc<RuntimeServices> {
	funding_services_with(platform, &crate::store::open_memory_core_db(), Spawner::for_test())
}

fn funding_services_with(
	platform: Arc<dyn Platform>,
	db: &crate::store::Db,
	spawner: Spawner,
) -> Arc<RuntimeServices> {
	let (host_config, _) = runtime_config("funding.dot");
	let services = RuntimeServices::new(
		platform,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner,
	);
	assert!(services.install_core_db(db.clone()).is_some());
	services
}

/// Spawner that holds every task until the test runs it, so the test knows
/// when spawned work has finished.
#[derive(Clone, Default)]
struct HeldTasks(Arc<Mutex<Vec<futures::future::BoxFuture<'static, ()>>>>);

impl HeldTasks {
	fn spawner(&self) -> Spawner {
		let tasks = self.0.clone();
		Spawner::with_test_scheduler(move |task| {
			tasks.lock().expect("tasks mutex poisoned").push(task)
		})
	}

	fn take(&self) -> Vec<futures::future::BoxFuture<'static, ()>> {
		core::mem::take(&mut *self.0.lock().expect("tasks mutex poisoned"))
	}

	/// Run the tasks held so far, each until it finishes or sits idle for a
	/// moment, as the reconciler does while it waits on a session's deadline.
	async fn run(&self) {
		for task in self.take() {
			let idle = futures_timer::Delay::new(Duration::from_millis(200));
			futures::future::select(task, idle).await;
		}
	}
}

// A host remembers whether a provider still works on a session so its next
// launch starts funding at once. It reads that when a session is announced,
// so a session in flight is announced on resume, once it is loaded.
#[test]
fn funding_resumes_by_announcing_sessions_a_provider_still_works_on() {
	let db = crate::store::open_memory_core_db();
	let start = |db: &crate::store::Db| {
		let services = funding_services_on(db, Spawner::for_test());
		let platform =
			RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
		assert!(services.funding().install_platform(platform.clone()));
		services.resume_funding();
		(services, platform)
	};
	let (before, _) = start(&db);
	offer_provider(&before, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(before.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(before.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&before, &intent, "ramp.dot")
		))
		.expect("selected")
	);

	let (after, platform) = start(&db);
	let announced = || platform.announced.lock().expect("announced mutex poisoned").clone();
	for _ in 0..200 {
		if !announced().is_empty() {
			break;
		}
		std::thread::sleep(core::time::Duration::from_millis(5));
	}

	assert_eq!((announced(), after.funding().is_in_progress()), (vec![intent], true));
}

// A host's history writes one row per outcome, so an ended session it has
// not recorded is announced again each time funding resumes, until the host
// acknowledges it.
#[test]
fn funding_resumes_by_announcing_what_the_host_has_not_recorded() {
	let tasks = HeldTasks::default();
	let services = funding_services_on(&crate::store::open_memory_core_db(), tasks.spawner());
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	let intent = ended_session(&services, &tasks);
	let announced_on_resume = || {
		platform.announced.lock().expect("announced mutex poisoned").clear();
		services.resume_funding();
		futures::executor::block_on(tasks.run());
		platform.announced.lock().expect("announced mutex poisoned").clone()
	};

	let before = announced_on_resume();
	let acknowledged = futures::executor::block_on(services.acknowledge_funding_session(&intent))
		.expect("acknowledged");
	let after = announced_on_resume();

	assert_eq!((before, acknowledged, after), (vec![intent], true, Vec::new()));
}

/// Opens a funding session and ends it as declined, returning its intent.
/// The session is left ended but not acknowledged by the host, which is what
/// a resume announces.
///
/// Opening also schedules an expiry task that sleeps until the session's
/// deadline. It is discarded, so a test running the held tasks never waits on it.
fn ended_session(services: &Arc<RuntimeServices>, tasks: &HeldTasks) -> String {
	let intent = opened_session(services, tasks);
	let declined = crate::host_logic::funding::FundingStage::Failed {
		reason: v01::FundingFailure::Declined,
		settled_at_ms: crate::current_unix_millis(),
	};
	assert!(
		futures::executor::block_on(services.settle_funding_for_test(&intent, declined))
			.expect("ended")
	);
	intent
}

/// Opens a funding session the host owns, returning its intent.
fn opened_session(services: &Arc<RuntimeServices>, tasks: &HeldTasks) -> String {
	let opening =
		services.open_funding(None, "fs_resume".to_string(), v01::FundingDirection::Out, None);
	// The overlay runs on a task of its own, which these held tasks run.
	std::thread::scope(|scope| {
		let opened = scope.spawn(|| futures::executor::block_on(opening));
		while !opened.is_finished() {
			futures::executor::block_on(tasks.run());
			std::thread::sleep(Duration::from_millis(5));
		}
		opened.join().expect("opening thread")
	})
	.expect("opened")
	.intent
}

// A cancel that moved nothing has nothing to tell the user, so the core
// acknowledges it as it ends and history leaves it out.
#[test]
fn a_cancel_that_moved_nothing_is_acknowledged_and_left_out_of_history() {
	let tasks = HeldTasks::default();
	let services = funding_services_on(&crate::store::open_memory_core_db(), tasks.spawner());
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	let intent = opened_session(&services, &tasks);
	assert_eq!(
		futures::executor::block_on(services.cancel_funding(&intent)).expect("cancelled"),
		CancelOutcome::Cancelled
	);

	let owed = futures::executor::block_on(services.acknowledge_funding_session(&intent))
		.expect("acknowledged");
	assert_eq!((owed, services.funding().history()), (false, Vec::new()));
}

// The host's session views read what the core has loaded, so a resume that
// cannot store the sessions keeps trying, and the host hears of them once
// storage recovers.
#[test]
fn funding_resume_is_retried_until_storage_recovers() {
	let tasks = HeldTasks::default();
	let db = crate::store::open_memory_core_db();
	let services = funding_services_on(&db, tasks.spawner());
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	let intent = ended_session(&services, &tasks);
	let announced = || platform.announced.lock().expect("announced mutex poisoned").clone();
	let reopened = funding_services_on(&db, tasks.spawner());
	assert!(reopened.funding().install_platform(platform.clone()));
	platform.announced.lock().expect("announced mutex poisoned").clear();
	futures::executor::block_on(super::funding::fail_writes(&db, true));
	reopened.resume_funding();
	let mut resume = tasks.take().pop().expect("resume task");

	let (waiting, while_failing, after_recovery) = futures::executor::block_on(async {
		let waiting = futures::poll!(&mut resume).is_pending();
		let while_failing = announced();
		super::funding::fail_writes(&db, false).await;
		resume.await;
		(waiting, while_failing, announced())
	});

	assert_eq!((waiting, while_failing, after_recovery), (true, Vec::new(), vec![intent]));
}

// Retrying cannot read sessions a newer app stored, so resume gives up at once.
#[test]
fn funding_resume_stops_at_sessions_of_a_newer_format() {
	let tasks = HeldTasks::default();
	let db = crate::store::open_memory_core_db();
	futures::executor::block_on(super::funding::put_session_row(
		&db,
		"fs_new",
		(u16::MAX, "anything").encode(),
	));
	let services = funding_services_on(&db, tasks.spawner());
	services.resume_funding();
	let resume = tasks.take().pop().expect("resume task");
	let (done, finished) = std::sync::mpsc::channel();
	std::thread::spawn(move || {
		futures::executor::block_on(resume);
		let _ = done.send(());
	});

	assert_eq!(
		(finished.recv_timeout(Duration::from_secs(5)).is_ok(), tasks.take().len()),
		(true, 0)
	);
}

/// A funding overlay that, while it is up, records how many sessions the
/// core has stored.
struct ObservingFundingPlatform {
	db: crate::store::Db,
	stored_while_shown: Mutex<Option<usize>>,
}

#[async_trait::async_trait]
impl crate::platform::FundingPlatform for ObservingFundingPlatform {
	async fn present_funding(
		&self,
		_product: Option<&ProductContext>,
		_session: crate::platform::FundingPresentation,
	) -> Result<crate::platform::FundingPresentOutcome, truapi::latest::GenericError> {
		let stored = super::funding::stored_sessions(&self.db).await.len();
		*self.stored_while_shown.lock().expect("stored mutex poisoned") = Some(stored);
		Ok(crate::platform::FundingPresentOutcome::Started)
	}
	async fn present_provider_frame(
		&self,
		_provider: &ProductContext,
		_intent: String,
		_target: truapi::latest::FundingFrameTarget,
	) -> Result<truapi::latest::FundingFrameOutcome, truapi::latest::GenericError> {
		Ok(truapi::latest::FundingFrameOutcome::Closed)
	}

	fn close_provider_frame(&self, _provider: &ProductContext, _intent: String) {}

	fn provider_frame_requested(&self, _provider: &ProductContext, _intent: String) {}
}

// An app killed while the overlay is up must not come back to a session the
// user never started, so nothing is stored until the user starts it.
#[test]
fn a_session_is_stored_only_once_the_user_starts_it() {
	let db = crate::store::open_memory_core_db();
	let services = funding_services_on(&db, Spawner::for_test());
	let platform =
		Arc::new(ObservingFundingPlatform { db: db.clone(), stored_while_shown: Mutex::new(None) });
	assert!(services.funding().install_platform(platform.clone()));

	futures::executor::block_on(services.open_funding(
		None,
		"fs_observed".to_string(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened");
	let stored_after = futures::executor::block_on(super::funding::stored_sessions(&db)).len();

	assert_eq!(
		(*platform.stored_while_shown.lock().expect("stored mutex poisoned"), stored_after),
		(Some(0), 1)
	);
}

/// A funding overlay whose storage starts failing writes while it is up.
struct StorageFailingFundingPlatform {
	db: crate::store::Db,
	outcome: crate::platform::FundingPresentOutcome,
}

#[async_trait::async_trait]
impl crate::platform::FundingPlatform for StorageFailingFundingPlatform {
	async fn present_funding(
		&self,
		_product: Option<&ProductContext>,
		_session: crate::platform::FundingPresentation,
	) -> Result<crate::platform::FundingPresentOutcome, truapi::latest::GenericError> {
		super::funding::fail_writes(&self.db, true).await;
		Ok(self.outcome)
	}

	async fn present_provider_frame(
		&self,
		_provider: &ProductContext,
		_intent: String,
		_target: truapi::latest::FundingFrameTarget,
	) -> Result<truapi::latest::FundingFrameOutcome, truapi::latest::GenericError> {
		Ok(truapi::latest::FundingFrameOutcome::Closed)
	}

	fn close_provider_frame(&self, _provider: &ProductContext, _intent: String) {}

	fn provider_frame_requested(&self, _provider: &ProductContext, _intent: String) {}
}

// A session the user left the overlay without, or that could not be stored
// once started, must not linger in memory where the host's views and the
// next save would pick it up.
#[test]
fn a_session_that_does_not_start_is_gone_even_when_storage_fails() {
	for outcome in [
		crate::platform::FundingPresentOutcome::Started,
		crate::platform::FundingPresentOutcome::Dismissed,
	] {
		let db = crate::store::open_memory_core_db();
		let services = funding_services_on(&db, Spawner::for_test());
		assert!(
			services.funding().install_platform(Arc::new(StorageFailingFundingPlatform {
				db: db.clone(),
				outcome,
			}))
		);

		let opened = futures::executor::block_on(services.open_funding(
			None,
			"fs_failing".to_string(),
			v01::FundingDirection::In,
			None,
		));

		assert!(opened.is_err(), "{outcome:?} opened a session");
		assert_eq!(services.funding().get("fs_failing"), None, "{outcome:?} left a session");
	}
}

// The host writes one history row per announcement, so a session an edit
// names and the same commit expires is announced once.
#[test]
fn a_session_is_announced_once_per_commit() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	let now = crate::unix_time::current_unix_millis();
	let overdue = crate::host_logic::funding::FundingSession {
		deadline_ms: now - 1,
		..crate::host_logic::funding::FundingSession::new(
			"fs_overdue".to_string(),
			None,
			v01::FundingDirection::In,
			None,
			now - 2,
		)
	};

	futures::executor::block_on(services.funding().commit(now, move |draft| {
		draft.sessions.insert(overdue.intent.clone(), overdue);
		((), vec!["fs_overdue".to_string()])
	}))
	.expect("committed");

	assert_eq!(
		platform.announced.lock().expect("announced mutex poisoned").clone(),
		vec!["fs_overdue".to_string()]
	);
}

fn funding_host(
	services: &Arc<RuntimeServices>,
	product_id: &str,
	with_session: bool,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, product) = runtime_config(product_id);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let host = ProductRuntimeHost::from_services(
		services.clone(),
		crate::host_core::ConnectionAdapters::from_services(services),
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	if with_session {
		install_pairing_session(&host, session_info());
	}
	host
}

/// A fresh intent for a session the test opens itself.
fn new_intent() -> String {
	format!("fs_{}", nanoid::nanoid!(10))
}

fn funding_request() -> truapi::versioned::funding::HostFundingRequest {
	truapi::versioned::funding::HostFundingRequest::V1(v01::HostFundingRequest {
		direction: v01::FundingDirection::In,
		amount: Some(1_000),
	})
}

/// Request funding and take the intent it answers.
fn request_funding(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<String, CallError<truapi::versioned::funding::HostFundingError>> {
	futures::executor::block_on(truapi::api::Funding::request(
		host,
		&CallContext::default(),
		funding_request(),
	))
	.map(|truapi::versioned::funding::HostFundingResponse::V1(response)| response.intent)
}

fn watch_funding(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	intent: &str,
) -> Subscription<
	truapi::versioned::funding::HostFundingStatusSubscribeItem,
	CallError<truapi::versioned::funding::HostFundingStatusSubscribeError>,
> {
	futures::executor::block_on(truapi::api::Funding::status_subscribe(
		host,
		&CallContext::default(),
		truapi::versioned::funding::HostFundingStatusSubscribeRequest::V1(
			v01::HostFundingStatusSubscribeRequest { intent: intent.to_string() },
		),
	))
}

fn first_funding_status(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	intent: &str,
) -> Option<
	Result<
		truapi::versioned::funding::HostFundingStatusSubscribeItem,
		CallError<truapi::versioned::funding::HostFundingStatusSubscribeError>,
	>,
> {
	futures::executor::block_on(watch_funding(host, intent).next())
}

fn funding_not_found() -> CallError<truapi::versioned::funding::HostFundingStatusSubscribeError> {
	CallError::Domain(truapi::versioned::funding::HostFundingStatusSubscribeError::V1(
		v01::HostFundingStatusSubscribeError::NotFound,
	))
}

fn in_progress(
	status: &Option<
		Result<
			truapi::versioned::funding::HostFundingStatusSubscribeItem,
			CallError<truapi::versioned::funding::HostFundingStatusSubscribeError>,
		>,
	>,
) -> bool {
	matches!(
		status,
		Some(Ok(truapi::versioned::funding::HostFundingStatusSubscribeItem::V1(
			v01::HostFundingStatusSubscribeItem::InProgress { .. }
		)))
	)
}

#[test]
fn a_funding_request_opens_the_overlay_and_only_its_product_can_watch_it() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	let owner = funding_host(&services, "wallet.dot", true);

	let intent = request_funding(&owner).expect("request accepted");

	wait_until(
		|| !platform.presented.lock().expect("presented mutex poisoned").is_empty(),
		"overlay shown",
	);
	let presented = platform.presented.lock().expect("presented mutex poisoned").clone();
	assert_eq!(
		presented,
		[(
			Some(ProductId::for_test("wallet.dot")),
			crate::platform::FundingPresentation {
				intent: intent.clone(),
				direction: v01::FundingDirection::In,
				amount: Some(1_000),
			},
		)]
	);
	let status = first_funding_status(&owner, &intent);
	assert!(in_progress(&status), "{status:?}");
	// Another product's session reads exactly like one that does not exist.
	assert_eq!(
		first_funding_status(&funding_host(&services, "other.dot", true), &intent),
		Some(Err(funding_not_found()))
	);
}

#[test]
fn each_funding_request_opens_its_own_session() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let host = funding_host(&services, "wallet.dot", true);

	let first = request_funding(&host).expect("request accepted");
	let second = request_funding(&host).expect("request accepted");

	assert_ne!(first, second);
}

// Watching a session, like paying, needs a connected account.
#[test]
fn watching_a_funding_session_needs_a_session() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));

	assert_eq!(
		first_funding_status(&funding_host(&services, "wallet.dot", false), "fs_unknown"),
		Some(Err(CallError::Denied))
	);
}

/// A funding overlay that stays up until the test answers for the user.
struct GatedFundingPlatform {
	answer:
		Mutex<Option<futures::channel::oneshot::Receiver<crate::platform::FundingPresentOutcome>>>,
	/// Whether the host was told of a session, which it is once started.
	told: AtomicBool,
	/// Whether the overlay showed.
	shown: AtomicBool,
	/// The options read back on each notice, as a host reads them.
	options: Mutex<Vec<(String, crate::host_logic::funding_providers::FundingOptions)>>,
	services: std::sync::Weak<RuntimeServices>,
}

impl GatedFundingPlatform {
	/// An overlay over `services` that shows until `answer` says how it ended.
	fn new(
		services: &Arc<RuntimeServices>,
		answer: Option<futures::channel::oneshot::Receiver<crate::platform::FundingPresentOutcome>>,
	) -> Arc<Self> {
		Arc::new(Self {
			answer: Mutex::new(answer),
			told: AtomicBool::new(false),
			shown: AtomicBool::new(false),
			options: Mutex::new(Vec::new()),
			services: Arc::downgrade(services),
		})
	}
}

#[async_trait::async_trait]
impl crate::platform::FundingPlatform for GatedFundingPlatform {
	async fn present_funding(
		&self,
		_product: Option<&ProductContext>,
		_session: crate::platform::FundingPresentation,
	) -> Result<crate::platform::FundingPresentOutcome, truapi::latest::GenericError> {
		let answer = self.answer.lock().expect("answer mutex poisoned").take();
		self.shown.store(true, Ordering::Release);
		Ok(answer.expect("overlay shown once").await.expect("answered"))
	}
	async fn present_provider_frame(
		&self,
		_provider: &ProductContext,
		_intent: String,
		_target: truapi::latest::FundingFrameTarget,
	) -> Result<truapi::latest::FundingFrameOutcome, truapi::latest::GenericError> {
		Ok(truapi::latest::FundingFrameOutcome::Closed)
	}

	fn close_provider_frame(&self, _provider: &ProductContext, _intent: String) {}

	fn provider_frame_requested(&self, _provider: &ProductContext, _intent: String) {}

	fn funding_session_changed(
		&self,
		_intent: String,
		_status: truapi::latest::HostFundingStatusSubscribeItem,
	) {
		self.told.store(true, Ordering::Release);
	}
}

impl crate::runtime::FundingFeed for GatedFundingPlatform {
	fn funding_session_changed(&self, _intent: String) {}

	fn funding_in_progress_changed(&self, _in_progress: bool) {}

	fn funding_options_changed(&self, intent: String) {
		let Some(options) =
			self.services.upgrade().and_then(|services| services.funding_options(&intent))
		else {
			return;
		};
		self.options.lock().expect("options mutex poisoned").push((intent, options));
	}
}

// Every provider's worker starts as the overlay opens, before any quote is
// asked of it, and is let go once the user leaves without picking one.
#[test]
fn provider_workers_run_while_the_overlay_is_up() {
	use WorkerTransition::{Start, Stop};
	let services = funding_services();
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let workers = Arc::new(DemandRecorder::default());
	assert!(
		services.workers().install_engine(workers.clone()),
		"a host installs its worker engine once"
	);
	let (answer, answered) = futures::channel::oneshot::channel();
	let platform = GatedFundingPlatform::new(&services, Some(answered));
	assert!(services.funding().install_feed(platform.clone()));
	assert!(services.funding().install_platform(platform.clone()));
	let opening = std::thread::spawn({
		let services = services.clone();
		move || {
			futures::executor::block_on(services.open_funding(
				None,
				new_intent(),
				v01::FundingDirection::In,
				None,
			))
		}
	});
	wait_until(
		|| !platform.options.lock().expect("options mutex poisoned").is_empty(),
		"overlay shown",
	);
	let while_up = workers.seen();
	answer
		.send(crate::platform::FundingPresentOutcome::Dismissed)
		.expect("overlay waiting");
	assert!(opening.join().expect("opening thread").is_err(), "dismissed");

	assert_eq!(
		(while_up, workers.seen()),
		(
			vec![("ramp.dot".to_string(), Start)],
			vec![("ramp.dot".to_string(), Start), ("ramp.dot".to_string(), Stop)]
		)
	);
}

// A provider the host lists under a TLD the stack does not serve can never
// open a worker, and until its manifest read has run it is offered from the
// manifest the host shipped. The overlay must not have the host start a
// worker that would be refused each time it connects.
#[test]
fn the_overlay_starts_no_worker_for_a_provider_the_stack_does_not_serve() {
	use WorkerTransition::{Start, Stop};
	let tasks = HeldTasks::default();
	let services = funding_services_on(&crate::store::open_memory_core_db(), tasks.spawner());
	let entry = |provider_id: &str| crate::host_logic::funding_providers::FundingProviderEntry {
		product_id: ProductId::for_test(provider_id),
		worker_manifest: Some(RAMP_MANIFEST.to_string()),
	};
	services.set_funding_providers(vec![entry("ramp.dot"), entry("ramp.elsewhere")]);
	// The manifest reads never run, so both providers stay offered as shipped.
	drop(tasks.take());
	let offered = services.funding_providers().quote_targets();
	let workers = Arc::new(DemandRecorder::default());
	assert!(
		services.workers().install_engine(workers.clone()),
		"a host installs its worker engine once"
	);
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Dismissed,
	)));

	let shown = futures::executor::block_on(services.show_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	));
	futures::executor::block_on(tasks.run());

	assert!(shown.is_ok(), "the overlay opened");
	assert_eq!(
		(offered, workers.seen()),
		(
			vec![ProductId::for_test("ramp.dot"), ProductId::for_test("ramp.elsewhere")],
			vec![("ramp.dot".to_string(), Start), ("ramp.dot".to_string(), Stop)]
		)
	);
}

// A quote asked of such a provider before its manifest read has run has no
// worker to start either. Its row times out like that of any provider that
// stays silent.
#[test]
fn a_quote_starts_no_worker_for_a_provider_the_stack_does_not_serve() {
	let tasks = HeldTasks::default();
	let services = funding_services_on(&crate::store::open_memory_core_db(), tasks.spawner());
	offer_provider(&services, "ramp.elsewhere", RAMP_MANIFEST);
	let workers = Arc::new(DemandRecorder::default());
	assert!(
		services.workers().install_engine(workers.clone()),
		"a host installs its worker engine once"
	);
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = new_intent();
	// The manifest read never runs, so the provider stays offered as shipped.
	drop(tasks.take());
	let shown = futures::executor::block_on(services.show_funding(
		None,
		intent.clone(),
		v01::FundingDirection::In,
		Some(1_000),
	));
	futures::executor::block_on(tasks.run());
	drop(tasks.take());

	services.request_funding_quotes_within(
		&intent,
		card_ask(None),
		Duration::from_millis(20),
		Duration::from_mins(10),
	);
	futures::executor::block_on(tasks.run());

	assert!(shown.is_ok(), "the overlay opened");
	let rows = services
		.funding_quotes()
		.shown(&intent)
		.map(|rows| rows.into_iter().map(|row| row.state).collect::<Vec<_>>());
	assert_eq!(
		(rows, workers.seen()),
		(
			Some(vec![crate::platform::FundingQuoteState::Unavailable {
				reason: crate::platform::FundingQuoteUnavailable::Timeout,
			}]),
			vec![]
		)
	);
}

// A session stored while the stack served its provider is restored on a
// stack that does not, as after a host's stack moved to another TLD. The
// provider's worker can never open there, so the session takes no hold and
// the host is not asked to start it, while a provider still served is held.
#[test]
fn a_restored_session_starts_no_worker_for_a_provider_the_stack_does_not_serve() {
	use WorkerTransition::Start;
	let db = crate::store::open_memory_core_db();
	let (host_config, _) = runtime_config("funding.dot");
	// Each session is stored by a host on its provider's TLD.
	let assigned_to = |provider_id: &str| {
		let provider = ProductId::for_test(provider_id);
		let tld = provider.network_suffix().expect("a provider has a TLD");
		let before = RuntimeServices::new(
			stub_platform(),
			host_config.host.host_info.clone(),
			crate::test_support::test_stack(tld, [0; 32], [0xbb; 32], [0xcc; 32]),
			Spawner::for_test(),
		);
		assert!(before.install_core_db(db.clone()).is_some());
		assert!(before.funding().install_platform(RecordingFundingPlatform::answering(
			crate::platform::FundingPresentOutcome::Started,
		)));
		before.set_funding_providers(vec![
			crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: provider.clone(),
				worker_manifest: Some(RAMP_MANIFEST.to_string()),
			},
		]);
		let intent = futures::executor::block_on(before.open_funding(
			None,
			new_intent(),
			v01::FundingDirection::In,
			Some(1_000),
		))
		.expect("opened")
		.intent;
		assert!(
			futures::executor::block_on(before.select_funding_provider(
				&intent,
				&provider,
				&offer_test_quote(&before, &intent, provider_id)
			))
			.expect("selected")
		);
		intent
	};
	assigned_to("ramp.dot");
	let unserved = assigned_to("ramp.testnet");

	let tasks = HeldTasks::default();
	let after = funding_services_on(&db, tasks.spawner());
	let workers = Arc::new(DemandRecorder::default());
	assert!(
		after.workers().install_engine(workers.clone()),
		"a host installs its worker engine once"
	);
	assert!(after.install_funding_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	// The resume loads the sessions, then the reconciler it wakes takes
	// their holds.
	futures::executor::block_on(tasks.run());
	futures::executor::block_on(tasks.run());

	assert_eq!(
		(after.funding().get(&unserved).and_then(|session| session.provider_id), workers.seen()),
		(Some(ProductId::for_test("ramp.testnet")), vec![("ramp.dot".to_string(), Start)])
	);
}

// The overlay is handed its options before it shows, and again for each
// selection the user makes while it is up; a selection after it closed
// changes nothing.
#[test]
fn the_overlay_gets_its_options_for_each_selection_while_it_is_up() {
	let services = funding_services();
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let (answer, answered) = futures::channel::oneshot::channel();
	let platform = GatedFundingPlatform::new(&services, Some(answered));
	assert!(services.funding().install_feed(platform.clone()));
	assert!(services.funding().install_platform(platform.clone()));
	let opening = std::thread::spawn({
		let services = services.clone();
		move || {
			futures::executor::block_on(services.open_funding(
				None,
				new_intent(),
				v01::FundingDirection::In,
				Some(20_000_000),
			))
		}
	});
	let pushes = || platform.options.lock().expect("options mutex poisoned").clone();
	wait_until(|| !pushes().is_empty(), "options before the overlay");
	let intent = pushes()[0].0.clone();
	let card = |asset: &str| crate::host_logic::funding_providers::FundingSelection {
		rail: v01::FundingRail::Card,
		asset: Some(asset.to_string()),
		network: None,
		country: None,
		currency: None,
	};
	services.select_funding_options(&intent, card("EUR"));
	answer
		.send(crate::platform::FundingPresentOutcome::Dismissed)
		.expect("overlay waiting");
	assert!(opening.join().expect("opening thread").is_err(), "dismissed");
	services.select_funding_options(&intent, card("USD"));

	let floor = crate::host_logic::funding_providers::FundingAmountLimits {
		min: Some(crate::host_logic::funding_providers::FUNDING_MIN_AMOUNT),
		max: None,
	};
	assert_eq!(
		pushes()
			.into_iter()
			.map(|(pushed, options)| {
				let providers: Vec<_> =
					options.candidates.into_iter().map(|candidate| candidate.provider_id).collect();
				(pushed, providers, options.limits)
			})
			.collect::<Vec<_>>(),
		vec![
			(intent.clone(), vec![ProductId::for_test("ramp.dot")], floor.clone()),
			(intent, vec![ProductId::for_test("ramp.dot")], floor),
		]
	);
}

// A card selection without an asset gets the countries of the fiat asset the
// core resolves for it, so the host need not send that asset back first.
#[test]
fn a_selection_without_an_asset_goes_by_the_resolved_one() {
	let services = funding_services();
	let germany_only =
		RAMP_MANIFEST.replace(r#""assets":["EUR"]}"#, r#""assets":["EUR"],"countries":["DE"]}"#);
	offer_provider(&services, "ramp.dot", &germany_only);
	let (answer, answered) = futures::channel::oneshot::channel();
	let platform = GatedFundingPlatform::new(&services, Some(answered));
	assert!(services.funding().install_feed(platform.clone()));
	assert!(services.funding().install_platform(platform.clone()));
	let opening = std::thread::spawn({
		let services = services.clone();
		move || {
			futures::executor::block_on(services.open_funding(
				None,
				new_intent(),
				v01::FundingDirection::In,
				Some(20_000_000),
			))
		}
	});
	let pushes = || platform.options.lock().expect("options mutex poisoned").clone();
	wait_until(|| !pushes().is_empty(), "options before the overlay");
	let intent = pushes()[0].0.clone();
	let options_for = |asset: Option<&str>| {
		services.select_funding_options(
			&intent,
			crate::host_logic::funding_providers::FundingSelection {
				rail: v01::FundingRail::Card,
				asset: asset.map(str::to_string),
				network: None,
				country: None,
				currency: None,
			},
		);
		pushes()
			.pop()
			.map(|(_, options)| (options.asset, options.countries, options.limits))
	};

	let resolved = options_for(None);
	let picked = options_for(Some("EUR"));
	answer
		.send(crate::platform::FundingPresentOutcome::Dismissed)
		.expect("overlay waiting");
	assert!(opening.join().expect("opening thread").is_err(), "dismissed");

	assert_eq!(resolved, picked);
	assert_eq!(
		resolved.map(|(asset, countries, _)| (
			asset,
			countries.into_iter().map(|country| country.country).collect::<Vec<_>>()
		)),
		Some((Some("EUR".to_string()), vec!["DE".to_string()]))
	);
}

/// Opens a host session on `services` whose overlay stays up until `answer`
/// says how it ended, and waits until it shows. Returns its intent and the
/// thread waiting on how the overlay ended.
fn showing_overlay(
	services: &Arc<RuntimeServices>,
	answer: futures::channel::oneshot::Receiver<crate::platform::FundingPresentOutcome>,
) -> (
	String,
	std::thread::JoinHandle<
		Result<crate::host_logic::funding::FundingSession, super::funding::OpenFundingError>,
	>,
) {
	let platform = GatedFundingPlatform::new(services, Some(answer));
	assert!(services.funding().install_platform(platform.clone()));
	let intent = new_intent();
	let opening = std::thread::spawn({
		let services = services.clone();
		let intent = intent.clone();
		move || {
			futures::executor::block_on(services.open_funding(
				None,
				intent,
				v01::FundingDirection::In,
				None,
			))
		}
	});
	wait_until(|| platform.shown.load(Ordering::Acquire), "overlay shown");
	(intent, opening)
}

// A session whose overlay is up never started, so a cancel closes the
// overlay as though the user dismissed it: the host's call is dropped, the
// session is gone, and there is nothing left to cancel.
#[test]
fn cancelling_while_the_overlay_is_up_closes_it_and_drops_the_session() {
	let services = funding_services();
	let (answer, answered) = futures::channel::oneshot::channel();
	let (intent, opening) = showing_overlay(&services, answered);

	let cancelled = futures::executor::block_on(services.cancel_funding(&intent));
	let opened = opening.join().expect("opening thread");
	let again = futures::executor::block_on(services.cancel_funding(&intent));

	assert_eq!(
		(
			cancelled,
			answer.is_canceled(),
			matches!(opened, Err(super::funding::OpenFundingError::Dismissed)),
			services.funding().get(&intent).is_none(),
			again,
		),
		(Ok(CancelOutcome::Cancelled), true, true, true, Ok(CancelOutcome::Refused))
	);
}

// A provider chosen in the overlay may already work on the session, so a
// cancel while the overlay is up starts it and asks the provider to stop,
// once, as it would a started session.
#[test]
fn cancelling_while_the_overlay_is_up_after_choosing_a_provider_asks_it_to_stop() {
	let services = funding_services();
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let (answer, answered) = futures::channel::oneshot::channel();
	let (intent, opening) = showing_overlay(&services, answered);
	let quote_id = offer_test_quote(&services, &intent, "ramp.dot");
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&quote_id,
		))
		.expect("selected")
	);

	let cancelled = futures::executor::block_on(services.cancel_funding(&intent));
	let opened = opening.join().expect("opening thread").ok().map(|session| session.intent);
	let kept = services.funding().get(&intent);
	let again = futures::executor::block_on(services.cancel_funding(&intent));

	assert_eq!(
		(
			cancelled,
			answer.is_canceled(),
			opened,
			kept.map(|session| (session.is_terminal(), session.cancel)),
			again,
			services.funding().get(&intent).map(|session| session.is_terminal()),
		),
		(
			Ok(CancelOutcome::Requested),
			true,
			Some(intent.clone()),
			Some((false, Some(FundingCancel::Requested))),
			Ok(CancelOutcome::Cancelled),
			Some(true),
		)
	);
}

// A host may cancel as soon as it can name the session, before the task
// that shows the overlay ran: the overlay is closed before the host is
// asked to show it, and the session is gone.
#[test]
fn cancelling_before_the_overlay_shows_never_shows_it() {
	let tasks = HeldTasks::default();
	let services = funding_services_on(&crate::store::open_memory_core_db(), tasks.spawner());
	let (_answer, answered) = futures::channel::oneshot::channel();
	let platform = GatedFundingPlatform::new(&services, Some(answered));
	assert!(services.funding().install_platform(platform.clone()));
	let intent = new_intent();
	let finished = futures::executor::block_on(services.show_funding(
		None,
		intent.clone(),
		v01::FundingDirection::In,
		None,
	))
	.expect("shown");

	let (cancelled, opened) = futures::executor::block_on(async {
		// The cancel waits on the overlay, whose task has not run yet.
		let mut cancelling = core::pin::pin!(services.cancel_funding(&intent));
		assert!(futures::poll!(&mut cancelling).is_pending());
		tasks.run().await;
		(cancelling.await, finished.await.expect("overlay finished"))
	});

	assert_eq!(
		(
			cancelled,
			platform.shown.load(Ordering::Acquire),
			matches!(opened, Err(super::funding::OpenFundingError::Dismissed)),
			services.funding().get(&intent).is_none(),
		),
		(Ok(CancelOutcome::Cancelled), false, true, true)
	);
}

// A session the user started is cancelled by what it went through: with no
// provider it ends, and once ended, or for a session the core does not
// hold, there is nothing to cancel.
#[test]
fn cancelling_a_started_session_ends_it_then_refuses() {
	let tasks = HeldTasks::default();
	let services = funding_services_on(&crate::store::open_memory_core_db(), tasks.spawner());
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform));
	let intent = opened_session(&services, &tasks);
	let cancel = |intent: &str| futures::executor::block_on(services.cancel_funding(intent));

	assert_eq!(
		(cancel(&intent), cancel(&intent), cancel("fs_unknown")),
		(Ok(CancelOutcome::Cancelled), Ok(CancelOutcome::Refused), Ok(CancelOutcome::Refused))
	);
}

// The request answers while the overlay is still up, and the product hears
// how the user left it on the session's stream: a dismissed session ends as
// cancelled and is not left presenting.
#[test]
fn a_funding_request_answers_before_the_overlay_closes() {
	for (outcome, ends) in [
		(crate::platform::FundingPresentOutcome::Dismissed, true),
		(crate::platform::FundingPresentOutcome::Started, false),
	] {
		let services = funding_services();
		let (answer, answered) = futures::channel::oneshot::channel();
		let platform = GatedFundingPlatform::new(&services, Some(answered));
		assert!(services.funding().install_platform(platform.clone()));
		let host = funding_host(&services, "wallet.dot", true);

		let intent = request_funding(&host).expect("request accepted");
		let mut watch = watch_funding(&host, &intent);
		let first = futures::executor::block_on(watch.next());
		answer.send(outcome).expect("overlay waiting");
		let last = if ends {
			futures::executor::block_on(watch.next())
		} else {
			wait_until(|| platform.told.load(Ordering::Acquire), "session started");
			None
		};

		assert!(in_progress(&first), "{outcome:?}: {first:?}");
		if ends {
			assert_eq!(
				(last, services.funding().get(&intent)),
				(
					Some(Ok(truapi::versioned::funding::HostFundingStatusSubscribeItem::V1(
						v01::HostFundingStatusSubscribeItem::Failed {
							reason: v01::FundingFailure::Cancelled,
						}
					))),
					None,
				)
			);
		}
	}
}

#[test]
fn a_dismissed_funding_overlay_leaves_no_session() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Dismissed,
	)));
	let host = funding_host(&services, "wallet.dot", true);

	let intent = request_funding(&host).expect("request accepted");

	wait_until(|| services.funding().get(&intent).is_none(), "session discarded");
	assert_eq!(first_funding_status(&host, &intent), Some(Err(funding_not_found())));
}

// The host's in-flight pill reads these announcements, so a session the user
// never started must not appear there.
#[test]
fn the_host_hears_of_started_sessions_only() {
	for (outcome, expected) in [
		(crate::platform::FundingPresentOutcome::Started, 1),
		(crate::platform::FundingPresentOutcome::Dismissed, 0),
	] {
		let services = funding_services();
		let platform = RecordingFundingPlatform::answering(outcome);
		assert!(services.funding().install_platform(platform.clone()));

		let intent = request_funding(&funding_host(&services, "wallet.dot", true))
			.expect("request accepted");
		let announced = || platform.announced.lock().expect("announced mutex poisoned").len();
		// The overlay closed once the session started or was discarded.
		wait_until(
			|| announced() > 0 || services.funding().get(&intent).is_none(),
			"overlay closed",
		);

		assert_eq!(announced(), expected);
	}
}

#[test]
fn a_host_opened_funding_session_belongs_to_no_product() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let session =
		futures::executor::block_on(services.open_host_funding(v01::FundingDirection::Out, None))
			.expect("opened")
			.expect("started");

	assert!(services.funding().get(&session).is_some());
	assert_eq!(
		first_funding_status(&funding_host(&services, "wallet.dot", true), &session),
		Some(Err(funding_not_found()))
	);
}

#[test]
fn a_funding_request_needs_a_host_overlay_then_a_session() {
	let services = funding_services();
	assert_eq!(
		request_funding(&funding_host(&services, "wallet.dot", false)),
		Err(CallError::Unsupported)
	);

	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert_eq!(
		request_funding(&funding_host(&services, "wallet.dot", false)),
		Err(CallError::Domain(truapi::versioned::funding::HostFundingError::V1(
			v01::HostFundingError::NotConnected
		)))
	);
}

// A test host settles a session as though its funds had moved, and the
// product sees that ending; a session already over, or unknown, is left as
// it is.
#[cfg(feature = "test-host")]
#[test]
fn a_test_host_settles_a_funding_session_once() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = futures::executor::block_on(services.open_funding(
		None,
		"fs_settled".to_string(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	let delivered = |credited| crate::host_logic::funding::FundingStage::Delivered {
		credited,
		settled_at_ms: 1,
	};
	let settle = |intent: &str, credited| {
		futures::executor::block_on(services.settle_funding_for_test(intent, delivered(credited)))
			.expect("saved")
	};

	assert_eq!(
		(
			settle(&intent, 900),
			settle(&intent, 1),
			settle("fs_unknown", 900),
			services.funding().ended(&intent),
		),
		(
			true,
			false,
			false,
			Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 900 }),
		)
	);
}

#[test]
fn chain_follow_ids_are_scoped_per_product_core() {
	let (host_config, product) = runtime_config("same.dot");
	let spawner = Spawner::for_test();
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner.clone(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let first = ProductRuntimeHost::from_services(
		services.clone(),
		crate::host_core::ConnectionAdapters::from_services(&services),
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product.clone(),
	);
	let second = ProductRuntimeHost::from_services(
		services.clone(),
		crate::host_core::ConnectionAdapters::from_services(&services),
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);

	assert_eq!(first.connection.follow_id("request-1"), "c1:request-1");
	assert_eq!(second.connection.follow_id("request-1"), "c2:request-1");
}

#[test]
fn bare_localhost_product_allows_dev_product_accounts() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("localhost"), Spawner::for_test());

	assert!(futures::executor::block_on(
		host.may_use_product_account(&ProductId::for_test("myapp.dot"), &CallContext::default())
	));
}

/// A product destination reaches the platform as a `polkadot://` URL, whatever
/// the product spelled it as. Asserting only that the call succeeded would not
/// notice it arriving as `https://`.
#[test]
fn navigate_to_hands_a_product_destination_over_as_a_polkadot_url() {
	for spelling in ["mytestapp.dot", "polkadot://mytestapp.dot", "https://mytestapp.dot"] {
		let platform = Arc::new(StubPlatform::default());
		let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
		let cx = CallContext::default();
		let request =
			HostNavigateToRequest::V1(v01::HostNavigateToRequest { url: spelling.to_string() });

		let response = futures::executor::block_on(host.navigate_to(&cx, request)).unwrap();

		assert_eq!(response, HostNavigateToResponse::V1);
		assert_eq!(
			platform.navigations.lock().unwrap().as_slice(),
			["polkadot://mytestapp.dot".to_string()],
			"for {spelling}"
		);
	}
}

/// A navigation the product withdrew must not move the person anywhere.
#[test]
fn navigate_to_withdrawn_before_the_handoff_goes_nowhere() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cancel = truapi::CancellationToken::default();
	cancel.cancel();
	let cx = CallContext::with_parts("navigate-withdrawn".to_string(), cancel);
	let request =
		HostNavigateToRequest::V1(v01::HostNavigateToRequest { url: "mytestapp.dot".to_string() });

	let result = futures::executor::block_on(host.navigate_to(&cx, request));

	assert_eq!(
		result,
		Err(CallError::Domain(HostNavigateToError::V1(v01::HostNavigateToError::Unknown {
			reason: "navigation cancelled".to_string(),
		})))
	);
	assert!(platform.navigations.lock().unwrap().is_empty());
}

/// A web address still arrives as `https://`, so the two stay distinguishable.
#[test]
fn navigate_to_hands_a_web_address_over_unchanged() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();
	let request = HostNavigateToRequest::V1(v01::HostNavigateToRequest {
		url: "https://example.com/path".to_string(),
	});

	futures::executor::block_on(host.navigate_to(&cx, request)).unwrap();

	assert_eq!(
		platform.navigations.lock().unwrap().as_slice(),
		["https://example.com/path".to_string()]
	);
}

#[test]
fn permission_prompts_name_the_requesting_product_and_execution_kind() {
	let (host_config, _) = runtime_config("camera.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("camera.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let spawner = Spawner::for_test();
	let platform = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		spawner,
	);
	let adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product.clone(),
	);
	let cx = CallContext::default();

	futures::executor::block_on(host.request_device_permission(
		&cx,
		HostDevicePermissionRequest::V1(v01::HostDevicePermissionRequest::Camera),
	))
	.expect("device prompt answers");
	futures::executor::block_on(host.request_remote_permission(
		&cx,
		truapi::versioned::permissions::RemotePermissionRequest::V1(v01::RemotePermissionRequest {
			permission: v01::RemotePermission::ChainSubmit,
		}),
	))
	.expect("remote prompt answers");

	assert_eq!(*platform.permission_prompt_products.lock().unwrap(), [product.clone(), product],);
}

fn jam_peers(genesis: [u8; 32]) -> v01::RemotePermissionRequest {
	v01::RemotePermissionRequest { permission: v01::RemotePermission::JamPeers { genesis } }
}

fn jam_peers_not_granted() -> CallError<HostJamPeerTransportDialError> {
	CallError::Domain(HostJamPeerTransportDialError::V1(
		v01::HostJamPeerTransportDialError::NotGranted,
	))
}

#[test]
fn jam_peer_dials_follow_the_stored_decision_without_prompting() {
	futures::executor::block_on(async {
		let platform = stub_platform();
		let host = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
		for (genesis, status) in [
			([0x11; 32], PermissionAuthorizationStatus::Authorized),
			([0x22; 32], PermissionAuthorizationStatus::Denied),
		] {
			host.connection
				.set_permission_authorization_status(
					PermissionAuthorizationRequest::Remote(jam_peers(genesis)),
					status,
				)
				.await
				.unwrap();
		}

		assert_eq!(
			(
				host.connection.require_jam_peers([0x11; 32]).await,
				host.connection.require_jam_peers([0x22; 32]).await,
				platform.remote_permission_requests.lock().unwrap().clone(),
			),
			(Ok(()), Err(jam_peers_not_granted()), vec![]),
		);
	});
}

#[test]
fn an_undetermined_genesis_prompts_once_per_execution() {
	futures::executor::block_on(async {
		let genesis = [0x35; 32];
		let platform = Arc::new(StubPlatform {
			remote_permission_decisions: Mutex::new(
				[PermissionDecision::AllowOnce, PermissionDecision::AllowAlways].into(),
			),
			..Default::default()
		});
		// A light client dialing six validators at once is asked once, and a
		// one-use answer covers the rest of the execution.
		let first = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
		let dials =
			futures::future::join_all((0..6).map(|_| first.connection.require_jam_peers(genesis)))
				.await;
		assert_eq!(dials, vec![Ok(()); 6]);
		assert_eq!(first.connection.require_jam_peers(genesis).await, Ok(()));

		// The next execution holds no one-use grant, so it asks again; a
		// lasting answer is persisted for the product and not asked again.
		let second = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
		assert_eq!(second.connection.require_jam_peers(genesis).await, Ok(()));
		let third = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
		assert_eq!(third.connection.require_jam_peers(genesis).await, Ok(()));

		assert_eq!(
			platform.remote_permission_requests.lock().unwrap().clone(),
			vec![jam_peers(genesis), jam_peers(genesis)],
		);
	});
}

#[test]
fn jam_peer_one_time_grant_is_revoked_by_canonical_permission_authority() {
	futures::executor::block_on(async {
		let genesis = [0x37; 32];
		let platform = Arc::new(StubPlatform {
			remote_permission_decisions: Mutex::new([PermissionDecision::AllowOnce].into()),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
		assert_eq!(host.connection.require_jam_peers(genesis).await, Ok(()));

		host.connection
			.set_permission_authorization_status(
				PermissionAuthorizationRequest::Remote(jam_peers(genesis)),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();

		assert_eq!(host.connection.require_jam_peers(genesis).await, Err(jam_peers_not_granted()));
		assert_eq!(
			platform.remote_permission_requests.lock().unwrap().clone(),
			vec![jam_peers(genesis)],
		);
	});
}

#[test]
fn each_genesis_is_a_separate_jam_peers_decision() {
	futures::executor::block_on(async {
		let (granted, refused) = ([0x35; 32], [0x36; 32]);
		let platform = Arc::new(StubPlatform {
			remote_permission_decisions: Mutex::new(
				[PermissionDecision::AllowAlways, PermissionDecision::Deny].into(),
			),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());

		assert_eq!(host.connection.require_jam_peers(granted).await, Ok(()));
		// A grant for one chain says nothing about another: it prompts, and
		// the refusal is persisted for that genesis alone.
		assert_eq!(host.connection.require_jam_peers(refused).await, Err(jam_peers_not_granted()));
		assert_eq!(host.connection.require_jam_peers(refused).await, Err(jam_peers_not_granted()));
		assert_eq!(host.connection.require_jam_peers(granted).await, Ok(()));

		let statuses = host
			.connection
			.permission_authorization_statuses(vec![
				PermissionAuthorizationRequest::Remote(jam_peers(granted)),
				PermissionAuthorizationRequest::Remote(jam_peers(refused)),
			])
			.await
			.unwrap();
		assert_eq!(
			(platform.remote_permission_requests.lock().unwrap().clone(), statuses,),
			(
				vec![jam_peers(granted), jam_peers(refused)],
				vec![
					PermissionAuthorizationStatus::Authorized,
					PermissionAuthorizationStatus::Denied,
				],
			),
		);
	});
}
#[test]
fn navigate_to_rejects_invalid_input_without_prompting_or_calling_platform() {
	let platform = stub_platform();
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();
	for url in [
		"",
		"javascript:alert(1)",
		"data:text/plain,test",
		"file:///etc/passwd",
		"vbscript:msgbox(1)",
	] {
		let request =
			HostNavigateToRequest::V1(v01::HostNavigateToRequest { url: url.to_string() });
		std::assert_matches!(
			futures::executor::block_on(host.navigate_to(&cx, request)),
			Err(CallError::Domain(HostNavigateToError::V1(
				v01::HostNavigateToError::Unknown { .. }
			)))
		);
	}
	assert_eq!(
		(
			platform.navigations.lock().unwrap().clone(),
			platform.device_permission_requests.lock().unwrap().clone(),
			platform.remote_permission_requests.lock().unwrap().clone(),
		),
		(vec![], vec![], vec![]),
	);
}

#[test]
fn navigate_to_external_denies_without_open_url_permission() {
	let platform = Arc::new(StubPlatform {
		device_permission_decisions: Mutex::new([crate::platform::PermissionDecision::Deny].into()),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();
	let urls = [
		"https://example.com/page",
		"http://other.example.com/page",
		"mailto:someone@example.com",
		"tel:+15551234567",
		"sms:+15551234567",
		"maps:?q=Berlin",
		"polkadotapp://pay?address=1xXvM8o8N7hGp4cCdHAFSC3g9N2rfQdbH8H6d9SjsUd2rck&amount=1000000&lockAmount=true",
	];
	let mut responses = Vec::new();
	for url in urls {
		responses.push(futures::executor::block_on(host.navigate_to(
			&cx,
			HostNavigateToRequest::V1(v01::HostNavigateToRequest { url: url.to_string() }),
		)));
	}
	assert_eq!(
		(
			responses,
			platform.navigations.lock().unwrap().clone(),
			platform.device_permission_requests.lock().unwrap().clone(),
			platform.remote_permission_requests.lock().unwrap().clone(),
		),
		(
			vec![
				Err(CallError::Domain(HostNavigateToError::V1(
					v01::HostNavigateToError::PermissionDenied
				)));
				urls.len()
			],
			vec![],
			vec![v01::HostDevicePermissionRequest::OpenUrl],
			vec![],
		),
	);
}

#[test]
fn navigate_to_external_reuses_open_url_grant_across_destinations() {
	let platform = Arc::new(StubPlatform { remote_permission_denied: true, ..Default::default() });
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();

	let urls = [
		"https://example.com/first",
		"https://other.example.com/second",
		"http://third.example.com/page",
	];
	for url in urls {
		let request =
			HostNavigateToRequest::V1(v01::HostNavigateToRequest { url: url.to_string() });
		assert_eq!(
			futures::executor::block_on(host.navigate_to(&cx, request)).unwrap(),
			HostNavigateToResponse::V1
		);
	}

	assert_eq!(
		(
			platform.navigations.lock().unwrap().clone(),
			platform.device_permission_requests.lock().unwrap().clone(),
			platform.remote_permission_requests.lock().unwrap().clone(),
		),
		(
			urls.map(str::to_string).to_vec(),
			vec![v01::HostDevicePermissionRequest::OpenUrl],
			vec![],
		),
	);
}

#[test]
fn navigate_to_internal_targets_do_not_consume_open_url_permission() {
	let platform = Arc::new(StubPlatform {
		remote_permission_denied: true,
		device_permission_decisions: Mutex::new([crate::platform::PermissionDecision::Deny].into()),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();

	for url in [
		"mytestapp.dot",
		"localhost:3000",
		"polkadotapp://pocket/open?product=mytestapp.dot&card=loyalty",
		"polkadotapp://pocket",
	] {
		let request =
			HostNavigateToRequest::V1(v01::HostNavigateToRequest { url: url.to_string() });
		assert_eq!(
			futures::executor::block_on(host.navigate_to(&cx, request)).unwrap(),
			HostNavigateToResponse::V1,
			"{url} stays within the host's product surface"
		);
	}
	assert_eq!(
		(
			platform.device_permission_requests.lock().unwrap().clone(),
			platform.remote_permission_requests.lock().unwrap().clone(),
		),
		(vec![], vec![]),
	);
}

#[test]
fn navigate_to_opens_notification_settings_without_an_open_url_grant() {
	let platform = Arc::new(StubPlatform {
		remote_permission_denied: true,
		device_permission_decisions: Mutex::new([crate::platform::PermissionDecision::Deny].into()),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();

	let response = futures::executor::block_on(host.navigate_to(
		&cx,
		HostNavigateToRequest::V1(v01::HostNavigateToRequest {
			url: "polkadotapp://settings/notifications".to_string(),
		}),
	));

	assert_eq!(
		(
			response,
			platform.navigations.lock().unwrap().clone(),
			platform.device_permission_requests.lock().unwrap().clone(),
		),
		(
			Ok(HostNavigateToResponse::V1),
			vec!["polkadotapp://settings/notifications".to_string()],
			vec![],
		),
	);
}

#[test]
fn navigate_to_consumes_open_url_allow_once_at_handoff() {
	futures::executor::block_on(async {
		for url in [
			"https://example.com/page",
			"http://other.example.com/page",
			"mailto:someone@example.com",
			"tel:+15551234567",
			"sms:+15551234567",
			"maps:?q=Berlin",
			"polkadotapp://pay?address=1xXvM8o8N7hGp4cCdHAFSC3g9N2rfQdbH8H6d9SjsUd2rck&amount=1000000&lockAmount=true",
		] {
			for request_upfront in [false, true] {
				let platform = Arc::new(StubPlatform {
					device_permission_decisions: Mutex::new(
						[
							crate::platform::PermissionDecision::AllowOnce,
							crate::platform::PermissionDecision::Deny,
						]
						.into(),
					),
					remote_permission_denied: true,
					..Default::default()
				});
				let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
				let cx = CallContext::default();
				if request_upfront {
					for _ in 0..2 {
						assert_eq!(
							host.request_device_permission(
								&cx,
								HostDevicePermissionRequest::V1(
									v01::HostDevicePermissionRequest::OpenUrl
								)
							)
							.await
							.unwrap(),
							HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
								granted: true
							}),
						);
					}
				}
				let request =
					HostNavigateToRequest::V1(v01::HostNavigateToRequest { url: url.to_string() });
				let first = host.navigate_to(&cx, request.clone()).await;
				let status = host
					.connection
					.permission_authorization_status(PermissionAuthorizationRequest::Device(
						v01::HostDevicePermissionRequest::OpenUrl,
					))
					.await
					.unwrap();
				let second = host.navigate_to(&cx, request).await;
				assert_eq!(
					(
						first,
						second,
						status,
						platform.navigations.lock().unwrap().clone(),
						platform.device_permission_requests.lock().unwrap().clone(),
						platform.remote_permission_requests.lock().unwrap().clone(),
					),
					(
						Ok(HostNavigateToResponse::V1),
						Err(CallError::Domain(HostNavigateToError::V1(
							v01::HostNavigateToError::PermissionDenied
						))),
						PermissionAuthorizationStatus::NotDetermined,
						vec![url.to_string()],
						vec![v01::HostDevicePermissionRequest::OpenUrl; 2],
						vec![],
					),
					"url={url}, request_upfront={request_upfront}",
				);
			}
		}
	});
}

#[test]
fn device_authorization_consumes_allow_once_for_each_capability() {
	futures::executor::block_on(async {
		for capability in
			[v01::HostDevicePermissionRequest::Camera, v01::HostDevicePermissionRequest::Microphone]
		{
			for request_upfront in [false, true] {
				let platform = Arc::new(StubPlatform {
					device_permission_decisions: Mutex::new(
						[PermissionDecision::AllowOnce, PermissionDecision::Deny].into(),
					),
					..Default::default()
				});
				let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
				let cx = CallContext::default();
				let request = HostDevicePermissionRequest::V1(capability);
				if request_upfront {
					for _ in 0..2 {
						assert_eq!(
							host.request_device_permission(&cx, request.clone()).await.unwrap(),
							HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
								granted: true
							}),
						);
					}
				}
				let first = host.authorize_device_permission(&cx, request.clone()).await;
				let status = host
					.connection
					.permission_authorization_status(PermissionAuthorizationRequest::Device(
						capability,
					))
					.await
					.unwrap();
				let second = host.authorize_device_permission(&cx, request).await;
				assert_eq!(
					(
						first,
						second,
						status,
						platform.device_permission_requests.lock().unwrap().clone()
					),
					(
						Ok(HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
							granted: true
						})),
						Ok(HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
							granted: false
						})),
						PermissionAuthorizationStatus::NotDetermined,
						vec![capability; 2],
					),
					"capability={capability}, request_upfront={request_upfront}",
				);
			}
		}
	});
}

#[test]
fn device_authorization_concurrent_calls_cannot_share_one_use_grants() {
	futures::executor::block_on(async {
		for capability in
			[v01::HostDevicePermissionRequest::Camera, v01::HostDevicePermissionRequest::Microphone]
		{
			let platform = Arc::new(StubPlatform {
				device_permission_decisions: Mutex::new(
					[PermissionDecision::AllowOnce, PermissionDecision::Deny].into(),
				),
				..Default::default()
			});
			let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
			let cx = CallContext::default();
			let request = HostDevicePermissionRequest::V1(capability);
			host.request_device_permission(&cx, request.clone()).await.unwrap();
			let (first, second) = futures::join!(
				host.authorize_device_permission(&cx, request.clone()),
				host.authorize_device_permission(&cx, request),
			);
			assert_eq!(
				(first, second, platform.device_permission_requests.lock().unwrap().clone()),
				(
					Ok(HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
						granted: true
					})),
					Ok(HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
						granted: false
					})),
					vec![capability; 2],
				),
				"capability={capability}",
			);
		}
	});
}

#[test]
fn answering_one_prompt_keeps_the_answer_to_another() {
	futures::executor::block_on(async {
		let platform = stub_platform();
		let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
		let cx = CallContext::default();
		let request = |capability| {
			host.request_device_permission(&cx, HostDevicePermissionRequest::V1(capability))
		};
		let granted = Ok(HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
			granted: true,
		}));
		assert_eq!(
			futures::join!(
				request(v01::HostDevicePermissionRequest::Camera),
				request(v01::HostDevicePermissionRequest::Microphone),
			),
			(granted.clone(), granted),
		);
	});
}

#[test]
fn one_answer_grants_every_request_that_waited_for_it() {
	futures::executor::block_on(async {
		let platform = Arc::new(StubPlatform {
			device_permission_decisions: Mutex::new([PermissionDecision::AllowAlways].into()),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
		let cx = CallContext::default();
		let camera = v01::HostDevicePermissionRequest::Camera;
		let request =
			|| host.request_device_permission(&cx, HostDevicePermissionRequest::V1(camera));
		let granted = Ok(HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
			granted: true,
		}));

		let responses = futures::join!(request(), request());

		assert_eq!(
			(responses, platform.device_permission_requests.lock().unwrap().clone()),
			((granted.clone(), granted), vec![camera])
		);
	});
}

#[test]
fn device_authorization_reuses_permanent_grants() {
	futures::executor::block_on(async {
		let platform = Arc::new(StubPlatform {
			device_permission_decisions: Mutex::new(
				[
					PermissionDecision::AllowAlways,
					PermissionDecision::AllowAlways,
					PermissionDecision::Deny,
				]
				.into(),
			),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
		let capabilities = [
			v01::HostDevicePermissionRequest::Camera,
			v01::HostDevicePermissionRequest::Microphone,
		];
		let mut responses = Vec::new();
		for _ in 0..2 {
			for capability in capabilities {
				responses.push(
					host.authorize_device_permission(
						&CallContext::default(),
						HostDevicePermissionRequest::V1(capability),
					)
					.await,
				);
			}
		}
		assert_eq!(
			(responses, platform.device_permission_requests.lock().unwrap().clone()),
			(
				vec![
					Ok(HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
						granted: true
					}));
					4
				],
				capabilities.to_vec(),
			),
		);
	});
}

#[test]
fn device_authorization_storage_failure_does_not_prompt_or_authorize() {
	let platform = Arc::new(StubPlatform {
		permission_storage_error: Some("device permission storage unavailable"),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let response = futures::executor::block_on(host.authorize_device_permission(
		&CallContext::default(),
		HostDevicePermissionRequest::V1(v01::HostDevicePermissionRequest::Camera),
	));
	assert_eq!(
        (response, platform.device_permission_requests.lock().unwrap().clone()),
        (
            Err(CallError::HostFailure {
                reason: "permission storage failed: GenericError { reason: \"device permission storage unavailable\" }".to_string(),
            }),
            vec![],
        ),
    );
}

#[test]
fn push_notification_delegates_payload_and_returns_host_id() {
	let pushed_notifications = Arc::new(Mutex::new(Vec::new()));
	let platform = Arc::new(StubPlatform {
		notification_id: 42,
		pushed_notifications: pushed_notifications.clone(),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	let cx = CallContext::default();
	let request = HostPushNotificationRequest::V1(v01::HostPushNotificationRequest {
		text: "Hello".to_string(),
		deeplink: Some("https://example.invalid/launch".to_string()),
		scheduled_at: Some(1_776_144_000_000),
	});

	let response = futures::executor::block_on(host.send_push_notification(&cx, request)).unwrap();

	assert_eq!(
		response,
		HostPushNotificationResponse::V1(v01::HostPushNotificationResponse { id: 42 })
	);
	assert_eq!(
		pushed_notifications
			.lock()
			.expect("notification list mutex poisoned")
			.as_slice(),
		&[latest::HostPushNotificationRequest {
			title: None,
			text: "Hello".to_string(),
			deeplink: Some("https://example.invalid/launch".to_string()),
			scheduled_at: Some(1_776_144_000_000),
		}]
	);
}

/// A title replaces the product id the person sees, so only a trusted product
/// may set one. Any other product could otherwise pass for the Polkadot app.
///
/// Trust is the stack's, so `dim2.testnet` sets none either. The bridges never
/// run a product the stack does not serve, so this context, built without
/// their check, tests the trust rule on its own.
#[test]
fn push_notification_keeps_a_title_only_from_a_trusted_product() {
	let delivered_titles = ["dim2.dot", "other.dot", "dim2.testnet"].map(|product| {
		let pushed_notifications = Arc::new(Mutex::new(Vec::new()));
		let platform = Arc::new(StubPlatform {
			pushed_notifications: pushed_notifications.clone(),
			..Default::default()
		});
		let host = ProductRuntimeHost::new(platform, runtime_config(product), Spawner::for_test());
		let request = HostPushNotificationRequest::V2(v02::HostPushNotificationRequest {
			title: Some("Daily Dollar".to_string()),
			text: "Your scratch card is ready".to_string(),
			deeplink: None,
			scheduled_at: None,
		});
		futures::executor::block_on(host.send_push_notification(&CallContext::default(), request))
			.expect("a notification the product may send is scheduled");
		let pushed = pushed_notifications.lock().expect("notification list mutex poisoned");
		pushed.iter().map(|notification| notification.title.clone()).collect::<Vec<_>>()
	});
	assert_eq!(delivered_titles, [vec![Some("Daily Dollar".to_string())], vec![None], vec![None]]);
}

/// Hosts show the product id only when the title is absent, so a blank title
/// from a trusted product would otherwise leave the notification unattributed.
#[test]
fn push_notification_drops_a_blank_title() {
	let pushed_notifications = Arc::new(Mutex::new(Vec::new()));
	let platform = Arc::new(StubPlatform {
		pushed_notifications: pushed_notifications.clone(),
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("dim2.dot"), Spawner::for_test());
	for title in ["", " \t\n", "\u{200B}\u{FEFF} \u{2060}"] {
		let request = HostPushNotificationRequest::V2(v02::HostPushNotificationRequest {
			title: Some(title.to_string()),
			text: "Your scratch card is ready".to_string(),
			deeplink: None,
			scheduled_at: None,
		});
		futures::executor::block_on(host.send_push_notification(&CallContext::default(), request))
			.expect("a blank title does not fail the notification");
	}
	let pushed = pushed_notifications.lock().expect("notification list mutex poisoned");
	let titles: Vec<Option<String>> =
		pushed.iter().map(|notification| notification.title.clone()).collect();
	assert_eq!(titles, [None, None, None]);
}

#[test]
fn push_notification_trims_the_title() {
	let pushed_notifications = Arc::new(Mutex::new(Vec::new()));
	let platform = Arc::new(StubPlatform {
		pushed_notifications: pushed_notifications.clone(),
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("dim2.dot"), Spawner::for_test());
	let request = HostPushNotificationRequest::V2(v02::HostPushNotificationRequest {
		title: Some("\u{200B} Daily Dollar\n".to_string()),
		text: "Your scratch card is ready".to_string(),
		deeplink: None,
		scheduled_at: None,
	});
	futures::executor::block_on(host.send_push_notification(&CallContext::default(), request))
		.expect("a notification the product may send is scheduled");
	let pushed = pushed_notifications.lock().expect("notification list mutex poisoned");
	let titles: Vec<Option<String>> =
		pushed.iter().map(|notification| notification.title.clone()).collect();
	assert_eq!(titles, [Some("Daily Dollar".to_string())]);
}

/// A notification the product withdrew must not reach the person.
#[test]
fn push_notification_withdrawn_before_it_is_scheduled_is_never_shown() {
	let pushed_notifications = Arc::new(Mutex::new(Vec::new()));
	let platform = Arc::new(StubPlatform {
		pushed_notifications: pushed_notifications.clone(),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	let cancel = truapi::CancellationToken::default();
	cancel.cancel();
	let cx = CallContext::with_parts("notification-withdrawn".to_string(), cancel);
	let request = HostPushNotificationRequest::V1(v01::HostPushNotificationRequest {
		text: "Hello".to_string(),
		deeplink: None,
		scheduled_at: None,
	});

	let result = futures::executor::block_on(host.send_push_notification(&cx, request));

	assert_eq!(
		result,
		Err(CallError::Domain(HostPushNotificationError::V1(
			v01::HostPushNotificationError::Unknown {
				reason: "notification cancelled".to_string(),
			}
		)))
	);
	assert!(pushed_notifications.lock().unwrap().is_empty());
}

#[test]
fn push_notification_consumes_allow_once_before_scheduling() {
	for request_upfront in [false, true] {
		let platform = Arc::new(StubPlatform {
			device_permission_decisions: Mutex::new(
				[
					crate::platform::PermissionDecision::AllowOnce,
					crate::platform::PermissionDecision::Deny,
				]
				.into(),
			),
			notification_id: 42,
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
		let cx = CallContext::default();
		let notification = latest::HostPushNotificationRequest {
			title: None,
			text: "Hello".to_string(),
			deeplink: None,
			scheduled_at: None,
		};

		if request_upfront {
			assert_eq!(
				futures::executor::block_on(host.request_device_permission(
					&cx,
					HostDevicePermissionRequest::V1(
						v01::HostDevicePermissionRequest::Notifications
					),
				))
				.unwrap(),
				HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse {
					granted: true
				})
			);
		}
		let first = futures::executor::block_on(
			host.send_push_notification(&cx, HostPushNotificationRequest::V2(notification.clone())),
		);
		let second = futures::executor::block_on(
			host.send_push_notification(&cx, HostPushNotificationRequest::V2(notification.clone())),
		);

		assert_eq!(
			(
				first,
				second,
				platform.pushed_notifications.lock().unwrap().clone(),
				platform.device_permission_requests.lock().unwrap().clone(),
			),
			(
				Ok(HostPushNotificationResponse::V2(v01::HostPushNotificationResponse { id: 42 })),
				Err(CallError::Domain(HostPushNotificationError::V2(
					v01::HostPushNotificationError::Unknown {
						reason: PERMISSION_DENIED_REASON.to_string(),
					},
				))),
				vec![notification],
				vec![v01::HostDevicePermissionRequest::Notifications; 2],
			),
			"request_upfront={request_upfront}"
		);
	}
}

#[test]
fn push_notification_denial_never_reaches_scheduler() {
	let platform = Arc::new(StubPlatform {
		device_permission_decisions: Mutex::new([crate::platform::PermissionDecision::Deny].into()),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();
	let request = HostPushNotificationRequest::V1(v01::HostPushNotificationRequest {
		text: "Hello".to_string(),
		deeplink: None,
		scheduled_at: None,
	});

	let response = futures::executor::block_on(host.send_push_notification(&cx, request));

	assert_eq!(
		(
			response,
			platform.pushed_notifications.lock().unwrap().clone(),
			platform.device_permission_requests.lock().unwrap().clone(),
		),
		(
			Err(CallError::Domain(HostPushNotificationError::V1(
				v01::HostPushNotificationError::Unknown {
					reason: PERMISSION_DENIED_REASON.to_string(),
				},
			))),
			vec![],
			vec![v01::HostDevicePermissionRequest::Notifications],
		)
	);
}

#[test]
fn push_notification_reuses_allow_always() {
	let platform = Arc::new(StubPlatform {
		device_permission_decisions: Mutex::new(
			[
				crate::platform::PermissionDecision::AllowAlways,
				crate::platform::PermissionDecision::Deny,
			]
			.into(),
		),
		notification_id: 42,
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();
	let notification = latest::HostPushNotificationRequest {
		title: None,
		text: "Hello".to_string(),
		deeplink: None,
		scheduled_at: None,
	};
	let first = futures::executor::block_on(
		host.send_push_notification(&cx, HostPushNotificationRequest::V2(notification.clone())),
	);
	let second = futures::executor::block_on(
		host.send_push_notification(&cx, HostPushNotificationRequest::V2(notification.clone())),
	);

	assert_eq!(
		(
			first,
			second,
			platform.pushed_notifications.lock().unwrap().clone(),
			platform.device_permission_requests.lock().unwrap().clone(),
		),
		(
			Ok(HostPushNotificationResponse::V2(v01::HostPushNotificationResponse { id: 42 })),
			Ok(HostPushNotificationResponse::V2(v01::HostPushNotificationResponse { id: 42 })),
			vec![notification; 2],
			vec![v01::HostDevicePermissionRequest::Notifications],
		)
	);
}

#[test]
fn cancel_notification_delegates_host_id() {
	let cancelled_notifications = Arc::new(Mutex::new(Vec::new()));
	let platform = Arc::new(StubPlatform {
		cancelled_notifications: cancelled_notifications.clone(),
		device_permission_decisions: Mutex::new([crate::platform::PermissionDecision::Deny].into()),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let cx = CallContext::default();
	let request =
		HostPushNotificationCancelRequest::V1(v01::HostPushNotificationCancelRequest { id: 42 });

	let response =
		futures::executor::block_on(host.cancel_push_notification(&cx, request)).unwrap();

	assert_eq!(
		(
			response,
			cancelled_notifications.lock().unwrap().clone(),
			platform.device_permission_requests.lock().unwrap().clone(),
		),
		(HostPushNotificationCancelResponse::V1, vec![42], vec![])
	);
}

#[test]
fn notification_activation_unsupported_does_not_request_permission() {
	use truapi::versioned::notifications::{
		NotificationActivationAcknowledgeError, NotificationActivationAcknowledgeRequest,
		NotificationActivationEventsError, NotificationActivationEventsRequest,
	};

	let platform = Arc::new(StubPlatform {
		device_permission_decisions: Mutex::new([crate::platform::PermissionDecision::Deny].into()),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
	let cx = CallContext::default();
	let unsupported =
		v01::GenericError { reason: "notification activation is unsupported".to_string() };

	assert_eq!(
		futures::executor::block_on(
			host.activation_events(&cx, NotificationActivationEventsRequest::V1)
		),
		Err(CallError::Domain(NotificationActivationEventsError::V1(unsupported.clone())))
	);
	for sequence in [0, 1, u64::MAX] {
		assert_eq!(
			futures::executor::block_on(host.acknowledge_activation(
				&cx,
				NotificationActivationAcknowledgeRequest::V1(
					v01::NotificationActivationAcknowledgeRequest { sequence }
				),
			)),
			Err(CallError::Domain(NotificationActivationAcknowledgeError::V1(unsupported.clone())))
		);
	}
	assert!(platform.device_permission_requests.lock().is_ok_and(|calls| calls.is_empty()));
	assert!(platform.remote_permission_requests.lock().is_ok_and(|calls| calls.is_empty()));
	assert!(platform.pushed_notifications.lock().is_ok_and(|calls| calls.is_empty()));
	assert!(platform.cancelled_notifications.lock().is_ok_and(|calls| calls.is_empty()));
}

#[test]
fn notification_activation_rejects_oversized_platform_batch() {
	use truapi::versioned::notifications::NotificationActivationEventsRequest;

	for count in [0, 32, 33] {
		let platform = Arc::new(StubPlatform {
			notification_activations: Some(v01::NotificationActivations {
				events: (0..count)
					.map(|sequence| v01::NotificationActivation {
						sequence,
						notification_id: 42,
						route: "/inbox".to_string(),
					})
					.collect(),
			}),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
		let response =
			futures::executor::block_on(host.activation_events(
				&CallContext::default(),
				NotificationActivationEventsRequest::V1,
			));
		if count > 32 {
			assert!(matches!(response, Err(CallError::HostFailure { .. })));
		} else {
			assert!(response.is_ok());
		}
		assert!(platform.device_permission_requests.lock().is_ok_and(|calls| calls.is_empty()));
		assert!(platform.remote_permission_requests.lock().is_ok_and(|calls| calls.is_empty()));
	}
}

#[test]
fn get_account_requires_session() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::default();
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("myapp.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
	});
	let err = futures::executor::block_on(host.get_account(&cx, request)).unwrap_err();
	std::assert_matches!(
		err,
		CallError::Domain(HostAccountGetError::V1(v01::HostAccountGetError::NotConnected))
	);
}

#[test]
fn get_account_maps_subtree_disconnect_race_to_not_connected() {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		sso_response_script: Some(sso_peer_disconnect_response_script(&session)),
		..Default::default()
	});
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(session);
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: account_id("myapp.dot", 0),
	});

	let err = futures::executor::block_on(host.get_account(&CallContext::default(), request))
		.unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(HostAccountGetError::V1(v01::HostAccountGetError::NotConnected))
	);
}

/// A paired session without an SSO channel cannot reach the phone, so the
/// product hears it is not connected and the user is never asked to share
/// an account that could not be fetched.
#[test]
fn get_account_on_a_session_without_sso_is_not_connected_and_asks_nobody() {
	let platform = Arc::new(StubPlatform::default());
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: account_id("myapp.dot", 0),
	});

	let err = futures::executor::block_on(host.get_account(&CallContext::default(), request))
		.unwrap_err();

	assert_eq!(
		(err, platform.product_subtree_reviews.lock().unwrap().len()),
		(CallError::Domain(HostAccountGetError::V1(v01::HostAccountGetError::NotConnected)), 0)
	);
}

/// An account that names no product is rejected when the request is decoded,
/// so no handler ever sees it.
#[test]
fn a_request_for_an_account_of_no_product_does_not_decode() {
	let request_naming =
		|product: &str| (0u8, product.to_string(), v01::DerivationIndex::Index(0)).encode();

	assert!(HostAccountGetRequest::decode(&mut &request_naming("myapp.dot")[..]).is_ok());
	assert!(HostAccountGetRequest::decode(&mut &request_naming("example")[..]).is_err());
}

#[test]
fn list_ring_vrf_keys_rejects_invalid_owners_before_dispatch() {
	let frame = (0u8, "example", v01::RingVrfKeyDisclosure::Anonymized).encode();
	assert!(HostAccountListRingVrfKeysRequest::decode(&mut frame.as_slice()).is_err());
}

#[test]
fn cross_product_storage_rejects_invalid_targets_before_dispatch() {
	for target in ["not a product", "", "example"] {
		let frame = (1u8, Some(target), "k").encode();
		assert!(HostLocalStorageReadRequest::decode(&mut frame.as_slice()).is_err());
	}
	let frame = (1u8, Some("wallet.dot"), "k").encode();
	assert!(HostLocalStorageReadRequest::decode(&mut frame.as_slice()).is_ok());
}

/// Manifests are cached by bare label, so `granting.paseo` would get
/// `granting.dot`'s manifest. For an id the stack does not serve the readers
/// return no manifest.
#[test]
fn an_unserved_product_is_not_answered_with_its_namesakes_manifest() {
	use futures::executor::block_on;

	let platform = stub_platform();
	let granting = ProductId::for_test("granting.dot");
	cache_manifest(&platform, "granting.dot", r#"{"unknown":["storage"]}"#, 0);
	for (key, json) in [
		(
			product_manifest::worker_manifest_cache_key(&granting),
			r#"{"$v":1,"appVersion":[1,0,0],"kind":"worker","entrypoint":"index.js","includes":{"chat":true}}"#,
		),
		(
			product_manifest::app_manifest_cache_key(&granting),
			r#"{"$v":1,"appVersion":[1,0,0],"kind":"app","entrypoint":"index.html"}"#,
		),
	] {
		let entry =
			encode_cached_root_manifest(&dot_test_stack().run(), Some(json), current_unix_secs());
		block_on(platform.write_core_storage(key, entry))
			.expect("stub core storage accepts the entry");
	}
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	let connection = &host.connection;
	let (services, platform) = (&connection.services, connection.platform.as_ref());

	let reads = |target: &str| {
		let target = ProductId::for_test(target);
		[
			block_on(connection.holds_cross_product_scope(&target, Granted::Storage)),
			block_on(product_manifest::read_worker_manifest(
				services,
				platform,
				&target,
				product_manifest::CachePolicy::UseCache,
			))
			.is_ok_and(|(manifest, _)| manifest.is_some()),
			block_on(product_manifest::publishes_app(
				services,
				platform,
				&target,
				Duration::from_secs(1),
			)) == Some(true),
		]
	};

	assert_eq!(reads("granting.dot"), [true; 3]);
	assert_eq!(reads("granting.paseo"), [false; 3]);
	assert_eq!(reads("granting.com"), [false; 3]);
}

fn is_malformed<T, E>(result: Result<T, CallError<E>>) -> bool {
	matches!(result, Err(CallError::MalformedFrame { .. }))
}

/// An id on a TLD the stack does not serve still decodes, because decoding
/// has no stack. Every call that names it fails as if the id did not decode,
/// before any key, grant or manifest lookup.
#[test]
fn a_call_naming_a_product_the_stack_does_not_serve_is_malformed() {
	use futures::executor::block_on;

	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();

	for product in ["other.testnet", "example.com"] {
		let account = account_id(product, 0);
		let own_account = account_id("myapp.dot", 0);
		let get_account = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
			product_account_id: account.clone(),
		});
		let sign_payload = HostSignPayloadRequest::V1(v01::HostSignPayloadRequest {
			account: account.clone(),
			payload: crate::test_support::sign_payload_data(),
		});
		let sign_raw = HostSignRawRequest::V1(v01::HostSignRawRequest {
			account: account.clone(),
			payload: raw_payload(),
		});
		let sign_vrf = HostAccountSignVrfRequest::V1(v01::HostAccountSignVrfRequest {
			account: account.clone(),
			transcript_label: b"ctx".to_vec(),
			items: vec![],
		});
		let create_transaction = ProductAccountTxPayload::V1(v01::ProductAccountTxPayload {
			signer: account.clone(),
			genesis_hash: [1; 32],
			call_data: vec![],
			extensions: vec![],
			tx_ext_version: 0,
			contacts: vec![],
		});
		let list_keys =
			HostAccountListRingVrfKeysRequest::V1(v01::HostAccountListRingVrfKeysRequest {
				owner: ProductId::for_test(product),
				disclosure: v01::RingVrfKeyDisclosure::Anonymized,
			});
		let statement_proof = RemoteStatementStoreCreateProofRequest::V1(
			truapi::latest::RemoteStatementStoreCreateProofRequest {
				product_account_id: account.clone(),
				statement: statement(),
			},
		);
		let storage_read = HostLocalStorageReadRequest::V2(v02::HostLocalStorageReadRequest {
			product: Some(ProductId::for_test(product)),
			key: "k".to_string(),
		});
		// A request naming both is served only when both are, so one row names
		// the unserved product as the key handle and one as the context.
		let alias = |key_handle: &v01::ProductAccountId, context: &str| {
			truapi::versioned::account::HostAccountGetAliasRequest::V1(
				v01::HostAccountGetAliasRequest {
					key_handle: key_handle.clone(),
					context: product_proof_context(context),
					ring_location: ring_location_fixture(),
				},
			)
		};
		let proof = |key_handle: &v01::ProductAccountId, context: &str| {
			HostAccountCreateProofRequest::V1(v01::HostAccountCreateProofRequest {
				key_handle: key_handle.clone(),
				context: product_proof_context(context),
				ring_location: ring_location_fixture(),
				message: vec![],
			})
		};

		let list_purses = truapi::versioned::nft_purse::HostNftPurseListPursesRequest::V1(
			v01::HostNftPurseListPursesRequest {
				owner: v01::NftPurseOwner::Product(ProductId::for_test(product)),
			},
		);

		let read_purses_permission = truapi::versioned::permissions::RemotePermissionRequest::V1(
			v01::RemotePermissionRequest {
				permission: v01::RemotePermission::NftPurseRead {
					owner: v01::NftPurseOwner::Product(ProductId::for_test(product)),
				},
			},
		);

		let calls = [
			(
				"request_remote_permission",
				is_malformed(block_on(host.request_remote_permission(&cx, read_purses_permission))),
			),
			(
				"list_purses",
				is_malformed(block_on(crate::api::NftPurse::list_purses(&host, &cx, list_purses))),
			),
			("get_account", is_malformed(block_on(host.get_account(&cx, get_account)))),
			("sign_payload", is_malformed(block_on(host.sign_payload(&cx, sign_payload)))),
			("sign_raw", is_malformed(block_on(host.sign_raw(&cx, sign_raw)))),
			("sign_vrf", is_malformed(block_on(host.sign_vrf(&cx, sign_vrf)))),
			(
				"create_transaction",
				is_malformed(block_on(host.create_transaction(&cx, create_transaction))),
			),
			("list_ring_vrf_keys", is_malformed(block_on(host.list_ring_vrf_keys(&cx, list_keys)))),
			(
				"ring_vrf_sign",
				is_malformed(block_on(host.ring_vrf_sign(&cx, ring_vrf_sign_request(product)))),
			),
			(
				"get_account_alias key handle",
				is_malformed(block_on(host.get_account_alias(&cx, alias(&account, "myapp.dot")))),
			),
			(
				"get_account_alias context",
				is_malformed(block_on(host.get_account_alias(&cx, alias(&own_account, product)))),
			),
			(
				"create_account_proof key handle",
				is_malformed(block_on(
					host.create_account_proof(&cx, proof(&account, "myapp.dot")),
				)),
			),
			(
				"create_account_proof context",
				is_malformed(block_on(
					host.create_account_proof(&cx, proof(&own_account, product)),
				)),
			),
			(
				"statement create_proof",
				is_malformed(block_on(StatementStore::create_proof(&host, &cx, statement_proof))),
			),
			(
				"local storage read",
				is_malformed(block_on(LocalStorage::read(&host, &cx, storage_read))),
			),
		];
		for (call, malformed) in calls {
			assert!(malformed, "{call} naming {product}");
		}
	}

	let reached = [
		("permission prompt", platform.permission_prompt_products.lock().unwrap().len()),
		("remote permission prompt", platform.remote_permission_requests.lock().unwrap().len()),
		("account access prompt", platform.account_access_reviews.lock().unwrap().len()),
		("sign payload review", platform.sign_payload_reviews.lock().unwrap().len()),
		("sign raw review", platform.sign_raw_reviews.lock().unwrap().len()),
		("sign VRF review", platform.sign_vrf_reviews.lock().unwrap().len()),
		("transaction review", platform.create_transaction_reviews.lock().unwrap().len()),
		(
			"statement signing review",
			platform.statement_store_product_sign_reviews.lock().unwrap().len(),
		),
		("product subtree review", platform.product_subtree_reviews.lock().unwrap().len()),
		("chain connection", platform.chain_connects.lock().unwrap().len()),
		("wallet request", platform.sent_rpc.lock().unwrap().len()),
	]
	.into_iter()
	.filter(|(_, count)| *count > 0)
	.collect::<Vec<_>>();
	assert_eq!(reached, [], "a refused call reached a prompt, the chain or the wallet");
}

#[test]
fn get_account_other_product_rejects_when_user_declines() {
	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("other.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
	});
	let err = futures::executor::block_on(host.get_account(&cx, request)).unwrap_err();
	std::assert_matches!(
		err,
		CallError::Domain(HostAccountGetError::V1(v01::HostAccountGetError::Rejected))
	);
	assert_eq!(
		platform
			.account_access_reviews
			.lock()
			.expect("account access review list mutex poisoned")
			.as_slice(),
		&[AccountAccessReview {
			requesting_product_id: ProductId::for_test("myapp.dot"),
			target_product_id: ProductId::for_test("other.dot"),
		}]
	);
}

#[test]
fn get_account_other_product_maps_confirmation_failure_to_host_failure() {
	let host = ProductRuntimeHost::new(
		Arc::new(StubPlatform { account_access_error: Some("modal failed"), ..Default::default() }),
		runtime_config("myapp.dot"),
		Spawner::for_test(),
	);
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("other.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
	});
	let err = futures::executor::block_on(host.get_account(&cx, request)).unwrap_err();
	std::assert_matches!(err, CallError::HostFailure { reason } if reason.contains("modal failed"));
}

#[test]
fn get_account_other_product_accepts_confirmation_then_derives_key() {
	let host = ProductRuntimeHost::new(
		Arc::new(StubPlatform { account_access_confirmed: true, ..Default::default() }),
		runtime_config("myapp.dot"),
		Spawner::for_test(),
	);
	let session = sso_session_info();
	install_pairing_session(&host, session.clone());
	cache_test_product_subtree(&host, &session, "other.dot");
	let cx = CallContext::default();
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("other.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
	});
	let response = futures::executor::block_on(host.get_account(&cx, request)).unwrap();
	let HostAccountGetResponse::V1(inner) = response;
	assert_eq!(inner.account.public_key, test_product_account_public("other.dot", 0).to_vec());
}

#[test]
fn get_account_other_product_skips_confirmation_for_a_blessed_product() {
	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("dim2.dot"), Spawner::for_test());
	let session = sso_session_info();
	install_pairing_session(&host, session.clone());
	cache_test_product_subtree(&host, &session, "other.dot");
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: account_id("other.dot", 0),
	});
	let HostAccountGetResponse::V1(inner) =
		futures::executor::block_on(host.get_account(&CallContext::default(), request)).unwrap();
	assert_eq!(
		(inner.account.public_key, platform.account_access_reviews.lock().unwrap().len()),
		(test_product_account_public("other.dot", 0).to_vec(), 0)
	);
}

/// Allow once covers later reads in the same activation without saving a
/// decision, as in release 0.30.
#[test]
fn get_account_allow_once_covers_later_reads_without_saving_a_grant() {
	futures::executor::block_on(async {
		let platform = Arc::new(StubPlatform {
			permission_confirmation_decisions: Mutex::new(
				[crate::platform::PermissionDecision::AllowOnce].into(),
			),
			..Default::default()
		});
		let host = ProductRuntimeHost::new(
			platform.clone(),
			runtime_config("myapp.dot"),
			Spawner::for_test(),
		);
		let session = sso_session_info();
		install_pairing_session(&host, session.clone());
		cache_test_product_subtree(&host, &session, "other.dot");
		let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
			product_account_id: account_id("other.dot", 0),
		});
		let HostAccountGetResponse::V1(response) =
			host.get_account(&CallContext::default(), request.clone()).await.unwrap();
		let saved = platform
			.read_core_storage(CoreStorageKey::product_account_access_authorization(
				&ProductId::for_test("myapp.dot"),
				&ProductId::for_test("other.dot"),
			))
			.await
			.unwrap();
		let mut allowed = Vec::new();
		for _ in 0..2 {
			allowed.push(host.get_account(&CallContext::default(), request.clone()).await.is_ok());
		}
		assert_eq!(
			(
				response.account.public_key,
				saved,
				allowed,
				platform.account_access_reviews.lock().unwrap().len(),
			),
			(test_product_account_public("other.dot", 0).to_vec(), None, vec![true, true], 1,),
		);
	});
}

#[test]
fn get_account_derives_rfc0022_product_key() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	let cx = CallContext::default();
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("myapp.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
	});
	let response = futures::executor::block_on(host.get_account(&cx, request)).unwrap();
	let HostAccountGetResponse::V1(inner) = response;
	assert_eq!(
		hex::encode(inner.account.public_key),
		"1c1ae478b564572f806ffa6352b4273d612beb01610b19f4e5bf444521cd5b5c"
	);
}

/// A product names itself as its code spells it. On a `paseo` host `myapp.dot`
/// is the product `myapp.paseo`, so the call is for the product's own account
/// and answers from that product's subtree. A subtree an earlier release kept
/// under the `dot` id, whose keys are a Polkadot product's, is never read.
#[test]
fn a_call_naming_a_dot_id_gets_the_stacks_own_products_account() {
	let (mut host_config, _) = runtime_config("myapp.paseo");
	host_config.stack = crate::test_support::paseo_test_stack();
	let product = ProductContext::new(ProductId::for_test("myapp.paseo"));
	let host =
		ProductRuntimeHost::new(stub_platform(), (host_config, product), Spawner::for_test());
	let session = sso_session_info();
	for kept in ["myapp.paseo", "myapp.dot"] {
		host.test_cache_product_subtree(
			&session,
			&ProductId::for_test(kept),
			test_product_subtree(kept),
		);
	}
	host.test_session_state().set_session(session);
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: account_id("myapp.dot", 0),
	});

	let HostAccountGetResponse::V1(response) =
		futures::executor::block_on(host.get_account(&CallContext::default(), request))
			.expect("a product's own account needs no prompt");

	assert_eq!(response.account.public_key, test_product_account_public("myapp.paseo", 0));
}

#[test]
fn get_account_answers_when_host_storage_never_returns() {
	// A host whose storage never answers must not be able to park the request.
	// Resolving an own-product account reads the persisted subtree first, and
	// that read is a host callback: without a deadline the call never settles,
	// so the product waits forever with no response and no error frame
	// (paritytech/dotli-community#271).
	let host = ProductRuntimeHost::new(
		Arc::new(StubPlatform { core_storage_pending: true, ..Default::default() }),
		runtime_config("myapp.dot"),
		crate::Spawner::for_test(),
	);
	host.test_session_state().set_session(sso_session_info());
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: account_id("myapp.dot", 0),
	});
	// The caller's deadline is what bounds it; a short one keeps the test fast
	// and proves the bound is the context's rather than a fixed sleep.
	let mut cx = CallContext::default();
	cx.set_timeout(std::time::Duration::from_millis(200));

	let outcome = futures::executor::block_on(async {
		use futures::{FutureExt, pin_mut};
		let call = host.get_account(&cx, request).fuse();
		let guard = futures_timer::Delay::new(std::time::Duration::from_secs(10)).fuse();
		pin_mut!(call, guard);
		futures::select! {
			result = call => Some(result),
			() = guard => None,
		}
	});

	let Some(result) = outcome else {
		panic!("get_account never answered a host whose storage does not return");
	};
	assert!(
		result.is_err(),
		"a host that cannot answer its own storage must not resolve an account"
	);
}

#[test]
fn get_account_own_product_prompts_and_rejects_on_a_cold_subtree() {
	let host = ProductRuntimeHost::new(
		Arc::new(StubPlatform { product_subtree_denied: true, ..Default::default() }),
		runtime_config("myapp.dot"),
		Spawner::for_test(),
	);
	host.test_session_state().set_session(sso_session_info());
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: account_id("myapp.dot", 0),
	});

	let err = futures::executor::block_on(host.get_account(&CallContext::default(), request))
		.unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(HostAccountGetError::V1(v01::HostAccountGetError::Rejected))
	);
}

#[test]
fn get_account_own_product_skips_the_prompt_when_the_subtree_is_cached() {
	// denied would reject if the prompt fired; a warm cache must not prompt.
	let host = ProductRuntimeHost::new(
		Arc::new(StubPlatform { product_subtree_denied: true, ..Default::default() }),
		runtime_config("myapp.dot"),
		Spawner::for_test(),
	);
	install_pairing_session(&host, sso_session_info());
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: account_id("myapp.dot", 0),
	});

	let response = futures::executor::block_on(host.get_account(&CallContext::default(), request))
		.expect("a cached subtree resolves without prompting");
	let HostAccountGetResponse::V1(inner) = response;
	assert_eq!(inner.account.public_key, test_product_account_public("myapp.dot", 0).to_vec());
}

#[test]
fn concurrent_get_account_calls_share_one_subtree_request() {
	// A product asking on every keystroke must not stack requests on the phone.
	// The confirmation is not shared, so each call still raises its own.
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		sso_response_script: Some(sso_success_response_script(
			&session,
			RemoteMessage {
				message_id: "wallet-subtree-1".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::ProductSubtreeResponse(Response {
					responding_to: String::new(),
					payload: Ok(test_product_subtree("myapp.dot")),
				})),
			},
		)),
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(session.clone());
	let contexts: Vec<_> = (0..3).map(|_| CallContext::default()).collect();
	let calls = contexts.iter().zip(0..).map(|(cx, index)| {
		host.get_account(
			cx,
			HostAccountGetRequest::V1(v01::HostAccountGetRequest {
				product_account_id: account_id("myapp.dot", index),
			}),
		)
	});

	let public_keys: Vec<_> = futures::executor::block_on(futures::future::join_all(calls))
		.into_iter()
		.map(|response| {
			let HostAccountGetResponse::V1(inner) = response.expect("the shared request serves");
			inner.account.public_key
		})
		.collect();
	let subtree_requests = submitted_remote_messages(&platform, &session)
		.into_iter()
		.filter(|message| {
			matches!(
				message.data,
				RemoteMessageData::V1(v1::RemoteMessage::ProductSubtreeRequest(_))
			)
		})
		.count();

	assert_eq!(
		(public_keys, platform.product_subtree_reviews.lock().unwrap().clone(), subtree_requests),
		(
			(0..3)
				.map(|index| test_product_account_public("myapp.dot", index).to_vec())
				.collect(),
			vec![ProductSubtreeReview { product_id: ProductId::for_test("myapp.dot") }; 3],
			1,
		)
	);
}

/// A subtree request callers share stays on the phone while any of them still
/// waits for it, and is withdrawn there once the last of them is withdrawn.
#[test]
fn a_shared_subtree_request_is_cancelled_on_the_phone_with_its_last_caller() {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			subscribe_ack_frame("truapi:1", "own-sub-shared-subtree"),
			subscribe_ack_frame("truapi:2", "peer-sub-shared-subtree"),
			r#"{"jsonrpc":"2.0","id":"truapi:3","result":{"status":"new"}}"#.to_string(),
		],
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(session.clone());
	let first_cancel = truapi::CancellationToken::default();
	let second_cancel = truapi::CancellationToken::default();
	let calls = std::thread::spawn({
		let first = CallContext::with_parts("account-first".to_string(), first_cancel.clone());
		let second = CallContext::with_parts("account-second".to_string(), second_cancel.clone());
		move || {
			let request = |index| {
				HostAccountGetRequest::V1(v01::HostAccountGetRequest {
					product_account_id: account_id("myapp.dot", index),
				})
			};
			let (first, second) = futures::executor::block_on(futures::future::join(
				host.get_account(&first, request(0)),
				host.get_account(&second, request(1)),
			));
			(first.is_err(), second.is_err())
		}
	});
	let published = submitted_remote_message(&platform, &session).message_id;
	wait_until(
		|| platform.product_subtree_reviews.lock().unwrap().len() == 2,
		"both calls did not reach the subtree request",
	);

	first_cancel.cancel();
	// Long enough for a wrongly spawned `Cancel` to have been submitted.
	std::thread::sleep(std::time::Duration::from_millis(200));
	let withdrawn_while_one_waits = withdrawn_requests(&platform, &session);
	second_cancel.cancel();
	let both_failed = calls.join().expect("get_account thread panicked");

	let withdrawn = || withdrawn_requests(&platform, &session);
	wait_until(|| !withdrawn().is_empty(), "no request was withdrawn");
	assert_eq!(
		(withdrawn_while_one_waits, both_failed, withdrawn()),
		(vec![], (true, true), vec![published])
	);
}

#[test]
fn remote_authority_call_bounds_a_call_that_never_unwinds() {
	let mut cx = CallContext::default();
	cx.set_timeout(Duration::from_millis(1));
	// A call that never completes and never observes the token, standing in
	// for one parked in the un-cancellable statement-store setup. The old
	// code awaited it after cancelling and hung; it must now be dropped at
	// the grace and return a bounded timeout.
	let call = core::future::pending::<Result<(), AuthorityError>>();

	let err = futures::executor::block_on(remote_authority_call(&cx, call))
		.expect_err("a never-unwinding call is bounded by the deadline plus grace");

	std::assert_matches!(err, AuthorityError::Cancelled(_));
}

#[test]
fn get_account_normalizes_product_identifier_before_deriving() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("MyApp.DOT"), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	let cx = CallContext::default();
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("MyApp.DOT"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
	});
	let response = futures::executor::block_on(host.get_account(&cx, request)).unwrap();
	let HostAccountGetResponse::V1(inner) = response;
	assert_eq!(
		hex::encode(inner.account.public_key),
		"1c1ae478b564572f806ffa6352b4273d612beb01610b19f4e5bf444521cd5b5c"
	);
}

#[test]
fn get_account_localhost_product_prompts_for_other_product_identifier() {
	let host = ProductRuntimeHost::new(
		Arc::new(StubPlatform { account_access_confirmed: true, ..Default::default() }),
		runtime_config("localhost:3000"),
		Spawner::for_test(),
	);
	let session = sso_session_info();
	install_pairing_session(&host, session.clone());
	cache_test_product_subtree(&host, &session, "myapp.dot");
	let cx = CallContext::default();
	let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
		product_account_id: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("myapp.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
	});
	let response = futures::executor::block_on(host.get_account(&cx, request)).unwrap();
	let HostAccountGetResponse::V1(inner) = response;
	assert_eq!(
		hex::encode(inner.account.public_key),
		"1c1ae478b564572f806ffa6352b4273d612beb01610b19f4e5bf444521cd5b5c"
	);
}

#[test]
fn get_account_alias_requires_session() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::default();
	let err = futures::executor::block_on(
		host.get_account_alias(&cx, account_alias_request("myapp.dot")),
	)
	.unwrap_err();
	std::assert_matches!(
		err,
		CallError::Domain(HostAccountGetAliasError::V1(v01::HostAccountGetAliasError::Rejected))
	);
}

#[test]
fn get_account_alias_forwards_without_pairing_host_confirmation() {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		sso_response_script: Some(sso_success_response_script(
			&session,
			RemoteMessage {
				message_id: "wallet-alias-1".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::GetAccountAliasResponse(Response {
					responding_to: "alias-1".to_string(),
					payload: Ok(v01::ContextualAlias { context: [9; 32], alias: vec![1, 2, 3] }),
				})),
			},
		)),
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	let cx = CallContext::with_request_id("alias-1".to_string());
	let response = futures::executor::block_on(
		host.get_account_alias(&cx, account_alias_request("myapp.dot")),
	)
	.unwrap();
	let HostAccountGetAliasResponse::V1(inner) = response;
	assert_eq!(inner.context, [9; 32]);
	assert_eq!(inner.alias, vec![1, 2, 3]);
	let message = submitted_remote_message(&platform, &session);
	let RemoteMessageData::V1(v1::RemoteMessage::GetAccountAliasRequest(request)) = message.data
	else {
		panic!("expected ring VRF alias request");
	};
	assert_eq!(request.calling_product_id, "myapp.dot");
	assert_eq!(request.payload.context.product_id, "myapp.dot");
	assert_eq!(request.payload.ring_location.chain_id, [1; 32]);
}

#[test]
fn create_account_proof_requires_session() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::default();
	let err = futures::executor::block_on(
		host.create_account_proof(&cx, create_proof_request("myapp.dot")),
	)
	.unwrap_err();
	std::assert_matches!(
		err,
		CallError::Domain(HostAccountCreateProofError::V1(
			v01::HostAccountCreateProofError::Rejected
		))
	);
}

#[test]
fn create_account_proof_returns_sso_proof() {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		sso_response_script: Some(sso_success_response_script(
			&session,
			RemoteMessage {
				message_id: "wallet-proof-1".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::CreateAccountProofResponse(
					Response {
						responding_to: "proof-1".to_string(),
						payload: Ok(v01::HostAccountCreateProofResponse {
							proof: vec![0xaa, 0xbb],
							contextual_alias: v01::ContextualAlias {
								context: [9; 32],
								alias: vec![1, 2, 3],
							},
							ring_index: 5,
							ring_revision: 7,
						}),
					},
				)),
			},
		)),
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	let cx = CallContext::with_request_id("proof-1".to_string());
	let response = futures::executor::block_on(
		host.create_account_proof(&cx, create_proof_request("myapp.dot")),
	)
	.unwrap();
	let HostAccountCreateProofResponse::V1(inner) = response;
	assert_eq!(inner.proof, vec![0xaa, 0xbb]);
	assert_eq!(inner.ring_index, 5);
	assert_eq!(inner.ring_revision, 7);
	let message = submitted_remote_message(&platform, &session);
	let RemoteMessageData::V1(v1::RemoteMessage::CreateAccountProofRequest(request)) = message.data
	else {
		panic!("expected ring VRF proof request");
	};
	assert_eq!(request.calling_product_id, "myapp.dot");
	assert_eq!(request.payload.context.product_id, "myapp.dot");
	assert_eq!(request.payload.message, vec![4, 5, 6]);
}

#[test]
fn create_account_proof_maps_not_member_error() {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		sso_response_script: Some(sso_success_response_script(
			&session,
			RemoteMessage {
				message_id: "wallet-proof-1".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::CreateAccountProofResponse(
					Response {
						responding_to: "proof-1".to_string(),
						payload: Err(RingVrfError::NotMember),
					},
				)),
			},
		)),
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session);
	let cx = CallContext::with_request_id("proof-1".to_string());
	let err = futures::executor::block_on(
		host.create_account_proof(&cx, create_proof_request("myapp.dot")),
	)
	.unwrap_err();
	std::assert_matches!(
		err,
		CallError::Domain(HostAccountCreateProofError::V1(
			v01::HostAccountCreateProofError::NotMember
		))
	);
}

#[test]
fn get_legacy_accounts_returns_empty_when_connected() {
	let host = ProductRuntimeHost::new(
		stub_platform(),
		runtime_config("localhost:3000"),
		Spawner::for_test(),
	);
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	let response = futures::executor::block_on(
		host.get_legacy_accounts(&cx, HostGetLegacyAccountsRequest::V1),
	)
	.unwrap();
	let HostGetLegacyAccountsResponse::V1(inner) = response;
	assert!(inner.accounts.is_empty());
}

#[test]
fn get_legacy_accounts_returns_empty_when_disconnected() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let response = futures::executor::block_on(
		host.get_legacy_accounts(&cx, HostGetLegacyAccountsRequest::V1),
	)
	.unwrap();
	let HostGetLegacyAccountsResponse::V1(inner) = response;
	assert!(inner.accounts.is_empty());
}

#[test]
fn get_user_id_returns_primary_username() {
	let platform =
		Arc::new(StubPlatform { identity_disclosure_confirmed: true, ..Default::default() });
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	let response =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap();
	let HostGetUserIdResponse::V1(inner) = response;
	assert_eq!(inner.primary_username, "Alice Smith");
	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn get_user_id_caches_identity_disclosure_grant() {
	let platform =
		Arc::new(StubPlatform { identity_disclosure_confirmed: true, ..Default::default() });
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();

	futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap();
	futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap();

	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 1);
	let status = futures::executor::block_on(
		host.connection
			.permission_authorization_status(PermissionAuthorizationRequest::IdentityDisclosure),
	)
	.unwrap();
	assert_eq!(status, PermissionAuthorizationStatus::Authorized);
}

#[test]
fn get_user_id_allow_once_does_not_authorize_the_next_disclosure() {
	futures::executor::block_on(async {
		let platform = Arc::new(StubPlatform {
			permission_confirmation_decisions: Mutex::new(
				[
					crate::platform::PermissionDecision::AllowOnce,
					crate::platform::PermissionDecision::Deny,
				]
				.into(),
			),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
		install_pairing_session(&host, session_info());
		let response = host
			.get_user_id(&CallContext::default(), HostGetUserIdRequest::V1)
			.await
			.unwrap();
		let HostGetUserIdResponse::V1(response) = response;
		let status = host
			.connection
			.permission_authorization_status(PermissionAuthorizationRequest::IdentityDisclosure)
			.await
			.unwrap();
		let mut rejected = Vec::new();
		for _ in 0..2 {
			rejected.push(matches!(
				host.get_user_id(&CallContext::default(), HostGetUserIdRequest::V1).await,
				Err(CallError::Domain(HostGetUserIdError::V1(
					v01::HostGetUserIdError::PermissionDenied
				)))
			));
		}
		assert_eq!(
			(
				response.primary_username,
				status,
				rejected,
				platform.identity_disclosure_calls.load(Ordering::SeqCst),
			),
			(
				"Alice Smith".to_string(),
				PermissionAuthorizationStatus::NotDetermined,
				vec![true, true],
				2,
			),
		);
	});
}

#[test]
fn get_user_id_caches_identity_disclosure_denial() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();

	let first =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap_err();
	let second =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap_err();

	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 1);
	std::assert_matches!(
		first,
		CallError::Domain(HostGetUserIdError::V1(v01::HostGetUserIdError::PermissionDenied))
	);
	std::assert_matches!(
		second,
		CallError::Domain(HostGetUserIdError::V1(v01::HostGetUserIdError::PermissionDenied))
	);
	let status = futures::executor::block_on(
		host.connection
			.permission_authorization_status(PermissionAuthorizationRequest::IdentityDisclosure),
	)
	.unwrap();
	assert_eq!(status, PermissionAuthorizationStatus::Denied);
}

#[test]
fn get_user_id_dismissed_identity_disclosure_stays_not_determined() {
	let platform = Arc::new(StubPlatform {
		identity_disclosure_error: Some("dismissed"),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();

	let first =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap_err();
	let second =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap_err();

	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 2);
	std::assert_matches!(
		first,
		CallError::Domain(HostGetUserIdError::V1(v01::HostGetUserIdError::PermissionDenied))
	);
	std::assert_matches!(
		second,
		CallError::Domain(HostGetUserIdError::V1(v01::HostGetUserIdError::PermissionDenied))
	);
	let status = futures::executor::block_on(
		host.connection
			.permission_authorization_status(PermissionAuthorizationRequest::IdentityDisclosure),
	)
	.unwrap();
	assert_eq!(status, PermissionAuthorizationStatus::NotDetermined);
}

#[test]
fn get_user_id_checks_identity_disclosure_before_username() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let mut session = session_info();
	session.full_username = None;
	session.lite_username = None;
	install_pairing_session(&host, session);
	let cx = CallContext::default();

	let err =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(HostGetUserIdError::V1(v01::HostGetUserIdError::PermissionDenied))
	);
	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn get_user_id_reports_lookup_unavailability_after_identity_disclosure() {
	let platform =
		Arc::new(StubPlatform { identity_disclosure_confirmed: true, ..Default::default() });
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let mut session = session_info();
	session.full_username = None;
	session.lite_username = None;
	install_pairing_session(&host, session);
	let cx = CallContext::default();

	let err =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap_err();

	std::assert_matches!(
		err,
		CallError::HostFailure { ref reason }
			if reason.contains("username lookup unavailable")
	);
	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn get_user_id_rejects_a_cached_name_after_owner_changes_during_consent() {
	futures::executor::block_on(async {
		let (release, gate) = futures::channel::oneshot::channel();
		let platform = Arc::new(StubPlatform {
			identity_disclosure_confirmed: true,
			identity_disclosure_confirmation_gate: parking_lot::Mutex::new(Some(gate)),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
		let original = session_info();
		install_pairing_session(&host, original.clone());
		let cx = CallContext::default();
		let disclosure = host.get_user_id(&cx, HostGetUserIdRequest::V1);
		futures::pin_mut!(disclosure);
		assert!(futures::poll!(&mut disclosure).is_pending());
		assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 1);
		let mut replacement = original;
		// Keep the root/session token, but change the trusted username owner.
		replacement.identity_account_id = Some([0x99; 32]);
		replacement.full_username = Some("Other Owner".to_string());
		install_pairing_session(&host, replacement);
		release.send(()).unwrap();
		assert!(matches!(
			disclosure.await,
			Err(CallError::Domain(HostGetUserIdError::V1(v01::HostGetUserIdError::NotConnected)))
		));
	});
}

#[test]
fn get_user_id_accepts_refreshed_names_for_the_same_pairing_identity() {
	futures::executor::block_on(async {
		let (release, gate) = futures::channel::oneshot::channel();
		let platform = Arc::new(StubPlatform {
			identity_disclosure_confirmed: true,
			identity_disclosure_confirmation_gate: parking_lot::Mutex::new(Some(gate)),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform, crate::Spawner::for_test());
		let mut session = session_info();
		session.full_username = None;
		session.lite_username = None;
		install_pairing_session(&host, session.clone());
		let cx = CallContext::default();
		let disclosure = host.get_user_id(&cx, HostGetUserIdRequest::V1);
		futures::pin_mut!(disclosure);
		assert!(futures::poll!(&mut disclosure).is_pending());
		session.full_username = Some("refreshed.dot".into());
		install_pairing_session(&host, session);
		release.send(()).unwrap();
		let HostGetUserIdResponse::V1(response) = disclosure.await.unwrap();
		assert_eq!(response.primary_username, "refreshed.dot");
	});
}

#[test]
fn get_user_id_local_consent_respects_product_and_account_revocation() {
	for revoked_product in [Some("other.dot"), Some("seity.dot"), None] {
		let (release, gate) = futures::channel::oneshot::channel();
		let platform = Arc::new(StubPlatform {
			identity_disclosure_confirmed: true,
			identity_disclosure_confirmation_gate: parking_lot::Mutex::new(Some(gate)),
			..Default::default()
		});
		let (host_config, _) = runtime_config("seity.dot");
		let services = RuntimeServices::new(
			platform as Arc<dyn Platform>,
			host_config.host.host_info.clone(),
			host_config.stack.clone(),
			Spawner::for_test(),
		);
		let authority = SigningHost::new(services.clone(), None);
		futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
			.unwrap();
		let state = authority.session_state();
		let mut session = state.current().unwrap();
		session.full_username = Some("alice.dot".into());
		state.set_session(session);
		let host = product_runtime_for(services, authority.clone(), "seity.dot");
		let cx = CallContext::default();
		let mut disclosure = Box::pin(host.get_user_id(&cx, HostGetUserIdRequest::V1));
		assert!(disclosure.as_mut().now_or_never().is_none());
		revoke_contact_authority(&authority, revoked_product);
		let result = if revoked_product == Some("other.dot") {
			release.send(()).unwrap();
			futures::executor::block_on(disclosure)
		} else {
			let result = futures::executor::block_on(disclosure);
			assert!(release.send(()).is_err(), "revocation must drop the pending consent");
			result
		};
		if revoked_product == Some("other.dot") {
			let HostGetUserIdResponse::V1(response) = result.unwrap();
			assert_eq!(response.primary_username, "alice.dot");
		} else {
			assert!(matches!(
				result,
				Err(CallError::Domain(HostGetUserIdError::V1(
					v01::HostGetUserIdError::NotConnected
				)))
			));
		}
		let status =
			futures::executor::block_on(host.connection.permission_authorization_status(
				PermissionAuthorizationRequest::IdentityDisclosure,
			))
			.unwrap();
		assert_eq!(
			status,
			if revoked_product == Some("other.dot") {
				PermissionAuthorizationStatus::Authorized
			} else {
				PermissionAuthorizationStatus::NotDetermined
			},
		);
	}
}

#[test]
fn get_user_id_respects_pre_authorized_identity_disclosure() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	futures::executor::block_on(host.connection.set_permission_authorization_status(
		PermissionAuthorizationRequest::IdentityDisclosure,
		PermissionAuthorizationStatus::Authorized,
	))
	.unwrap();

	let response =
		futures::executor::block_on(host.get_user_id(&cx, HostGetUserIdRequest::V1)).unwrap();
	let HostGetUserIdResponse::V1(inner) = response;
	assert_eq!(inner.primary_username, "Alice Smith");
	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn derive_entropy_matches_dotli_vector() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	let mut session = sso_session_info();
	session.root_entropy_source = session_info().root_entropy_source;
	install_pairing_session(&host, session);
	let cx = CallContext::default();
	let request = HostDeriveEntropyRequest::V1(v01::HostDeriveEntropyRequest {
		context: b"product-key".to_vec(),
	});
	let response = futures::executor::block_on(host.derive(&cx, request)).unwrap();
	let HostDeriveEntropyResponse::V1(inner) = response;
	assert_eq!(
		hex::encode(inner.entropy),
		"ab1887248c9de3cf4b8c5a255782796d3d35a98c8eb2d7df61a410db8b14da36"
	);
}

/// A pairing host derives product entropy from the session's entropy source
/// without asking the wallet, so it refuses an id its stack does not serve
/// itself. On a `paseo` host that includes a `dot` id, whose entropy is a
/// Polkadot product's.
#[test]
fn derive_entropy_refuses_an_id_the_stack_does_not_serve() {
	use crate::test_support::{dot_test_stack, paseo_test_stack};

	let derives = |stack: crate::platform::Stack, product_id: &str| {
		let (mut host_config, product) = runtime_config(product_id);
		host_config.stack = stack;
		let host =
			ProductRuntimeHost::new(stub_platform(), (host_config, product), Spawner::for_test());
		let mut session = sso_session_info();
		session.root_entropy_source = session_info().root_entropy_source;
		install_pairing_session(&host, session);
		let request = HostDeriveEntropyRequest::V1(v01::HostDeriveEntropyRequest {
			context: b"product-key".to_vec(),
		});
		futures::executor::block_on(host.derive(&CallContext::default(), request)).is_ok()
	};

	assert_eq!(
		[
			derives(paseo_test_stack(), "myapp.paseo"),
			derives(paseo_test_stack(), "myapp.dot"),
			derives(dot_test_stack(), "myapp.dot"),
		],
		[true, false, true]
	);
}

#[test]
fn derive_entropy_requires_session() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let request = HostDeriveEntropyRequest::V1(v01::HostDeriveEntropyRequest {
		context: b"product-key".to_vec(),
	});
	let err = futures::executor::block_on(host.derive(&cx, request)).unwrap_err();
	match err {
		CallError::Domain(HostDeriveEntropyError::V1(v01::HostDeriveEntropyError::Unknown {
			reason,
		})) => assert_eq!(reason, "Not connected"),
		other => panic!("expected Unknown entropy error, got {other:?}"),
	}
}

#[test]
fn derive_entropy_requires_secret() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let mut session = sso_session_info();
	session.root_entropy_source = None;
	install_pairing_session(&host, session);
	let cx = CallContext::default();
	let request = HostDeriveEntropyRequest::V1(v01::HostDeriveEntropyRequest {
		context: b"product-key".to_vec(),
	});
	let err = futures::executor::block_on(host.derive(&cx, request)).unwrap_err();
	match err {
		CallError::Domain(HostDeriveEntropyError::V1(v01::HostDeriveEntropyError::Unknown {
			reason,
		})) => assert_eq!(reason, "Session secret missing"),
		other => panic!("expected Unknown entropy error, got {other:?}"),
	}
}

#[test]
fn derive_entropy_rejects_empty_context_like_dotli_key() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let mut session = sso_session_info();
	session.root_entropy_source = session_info().root_entropy_source;
	install_pairing_session(&host, session);
	let cx = CallContext::default();
	let request = HostDeriveEntropyRequest::V1(v01::HostDeriveEntropyRequest { context: vec![] });
	let err = futures::executor::block_on(host.derive(&cx, request)).unwrap_err();
	match err {
		CallError::Domain(HostDeriveEntropyError::V1(v01::HostDeriveEntropyError::Unknown {
			reason,
		})) => assert_eq!(reason, "\"key\" must be between 1 and 32 bytes, got 0"),
		other => panic!("expected Unknown entropy error, got {other:?}"),
	}
}

#[test]
fn preimage_submit_requires_session_first() {
	let host = ProductRuntimeHost::new_compat_with_bulletin(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let request = RemotePreimageSubmitRequest::V1(vec![1, 2, 3]);

	let err = futures::executor::block_on(Preimage::submit(&host, &cx, request)).unwrap_err();

	match err {
		CallError::Domain(PreimageSubmitError::V1(v01::PreimageSubmitError::Unknown {
			reason,
		})) => assert_eq!(reason, "No active session"),
		other => panic!("expected preimage session error, got {other:?}"),
	}
}

#[test]
fn preimage_submit_requires_remote_permission_before_backend_call() {
	let platform = Arc::new(StubPlatform { remote_permission_denied: true, ..Default::default() });
	let host = ProductRuntimeHost::new_compat_with_bulletin(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	let request = RemotePreimageSubmitRequest::V1(vec![1, 2, 3]);
	let err = futures::executor::block_on(Preimage::submit(&host, &cx, request)).unwrap_err();
	match err {
		CallError::Domain(PreimageSubmitError::V1(v01::PreimageSubmitError::Unknown {
			reason,
		})) => assert_eq!(reason, PERMISSION_DENIED_REASON),
		other => panic!("expected preimage permission denial, got {other:?}"),
	}
	assert!(platform.sent_rpc.lock().expect("rpc list mutex poisoned").is_empty());
}

/// A product that backs up in the background must not ask again once the user
/// allows `PreimageSubmit` always, or the user either approves a task they did
/// not start or dismisses it and the backups stop. `AllowOnce` covers a single
/// upload.
#[test]
fn a_preimage_grant_covers_uploads_without_a_per_upload_prompt() {
	use crate::platform::PermissionDecision::{AllowAlways, AllowOnce};

	#[derive(Debug, PartialEq)]
	struct Outcome {
		permission_prompts: usize,
		uploads_authorized: usize,
	}

	// The stub has no signing host, so an authorized upload fails at the
	// allowance step. Getting that error means nothing between the permission
	// check and the allowance refused the upload.
	let allowance_error = bulletin_allowance_error_reason(AuthorityError::Disconnected);

	let outcomes = [(vec![AllowAlways], 3), (vec![AllowOnce, AllowOnce], 2)].map(
		|(remote_permission_decisions, uploads)| {
			let platform = Arc::new(StubPlatform {
				remote_permission_decisions: Mutex::new(remote_permission_decisions.into()),
				..Default::default()
			});
			let host = ProductRuntimeHost::new(
				platform.clone(),
				runtime_config("t3ams.dot"),
				Spawner::for_test(),
			);
			install_pairing_session(&host, session_info());
			let mut uploads_authorized = 0;
			for _ in 0..uploads {
				let result = futures::executor::block_on(Preimage::submit(
					&host,
					&CallContext::default(),
					RemotePreimageSubmitRequest::V1(vec![1, 2, 3]),
				));
				if matches!(
					result,
					Err(CallError::Domain(PreimageSubmitError::V1(
						v01::PreimageSubmitError::Unknown { reason },
					))) if reason == allowance_error
				) {
					uploads_authorized += 1;
				}
			}
			Outcome {
				permission_prompts: platform.remote_permission_requests.lock().unwrap().len(),
				uploads_authorized,
			}
		},
	);

	assert_eq!(
		outcomes,
		[
			Outcome { permission_prompts: 1, uploads_authorized: 3 },
			Outcome { permission_prompts: 2, uploads_authorized: 2 },
		]
	);
}

fn broadcast_request() -> RemoteChainTransactionBroadcastRequest {
	RemoteChainTransactionBroadcastRequest::V1(v01::RemoteChainTransactionBroadcastRequest {
		genesis_hash: vec![0; 32],
		transaction: vec![1, 2, 3],
	})
}

/// Only a `Cancel` frame turns the answer into `Cancelled`. A token the host
/// fires itself still answers with the operation id, so the product is the one
/// holding it and the broadcast must keep running.
#[test]
fn a_broadcast_the_host_cancels_itself_keeps_running() {
	let (release, gate) = futures::channel::oneshot::channel();
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: vec![
			("transaction_v1_broadcast", r#""REMOTE-OP""#.to_string()),
			("transaction_v1_stop", "null".to_string()),
		],
		rpc_method_responses_gate: Arc::new(Mutex::new(Some(gate))),
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("broadcast-timed-out".to_string(), cancel.clone());
	let request = broadcast_request();
	let call = std::thread::spawn(move || {
		futures::executor::block_on(Chain::broadcast_transaction(&host, &cx, request))
	});
	wait_until(
		|| recorded_rpc_method_count(&platform.sent_rpc, "transaction_v1_broadcast") == 1,
		"the broadcast was not sent",
	);

	cancel.cancel_with_reason(truapi::CancellationReason::TimedOut {
		timeout: std::time::Duration::from_secs(1),
	});
	release.send(()).unwrap();
	let RemoteChainTransactionBroadcastResponse::V1(response) =
		call.join().expect("broadcast thread panicked").unwrap();

	assert_eq!(
		(
			response.operation_id.is_some(),
			recorded_rpc_method_count(&platform.sent_rpc, "transaction_v1_stop")
		),
		(true, 0)
	);
}

/// The product withdrew a broadcast that had already gone out, and the
/// `Cancelled` it is answered with carries no operation id, so the host is the
/// only one left that can stop it.
#[test]
fn a_broadcast_withdrawn_in_flight_is_stopped_by_the_host() {
	let (release, gate) = futures::channel::oneshot::channel();
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: vec![
			("transaction_v1_broadcast", r#""REMOTE-OP""#.to_string()),
			("transaction_v1_stop", "null".to_string()),
		],
		rpc_method_responses_gate: Arc::new(Mutex::new(Some(gate))),
		..Default::default()
	});
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("broadcast-withdrawn".to_string(), cancel.clone());
	let request = broadcast_request();
	let call = std::thread::spawn(move || {
		futures::executor::block_on(Chain::broadcast_transaction(&host, &cx, request))
	});
	wait_until(
		|| recorded_rpc_method_count(&platform.sent_rpc, "transaction_v1_broadcast") == 1,
		"the broadcast was not sent",
	);

	cancel.cancel();
	release.send(()).unwrap();
	call.join().expect("broadcast thread panicked").unwrap();

	assert_eq!(recorded_rpc_method_count(&platform.sent_rpc, "transaction_v1_stop"), 1);
}

/// A call withdrawn before its broadcast went out must not send it.
#[test]
fn a_broadcast_withdrawn_before_it_is_sent_never_reaches_the_node() {
	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cancel = truapi::CancellationToken::default();
	cancel.cancel();
	let cx = CallContext::with_parts("broadcast-withdrawn-early".to_string(), cancel);
	let request = broadcast_request();

	let result = Chain::broadcast_transaction(&host, &cx, request)
		.now_or_never()
		.expect("a withdrawn broadcast settles without waiting");

	assert_eq!(
		result,
		Err(CallError::Domain(RemoteChainTransactionBroadcastError::V1(v01::GenericError {
			reason: "broadcast cancelled".to_string(),
		})))
	);
	assert_eq!(recorded_rpc_method_count(&platform.sent_rpc, "transaction_v1_broadcast"), 0);
}

#[test]
fn chain_broadcast_requires_remote_permission_before_backend_call() {
	let platform = Arc::new(StubPlatform { remote_permission_denied: true, ..Default::default() });
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let cx = CallContext::default();
	let request =
		RemoteChainTransactionBroadcastRequest::V1(v01::RemoteChainTransactionBroadcastRequest {
			genesis_hash: vec![0; 32],
			transaction: vec![1, 2, 3],
		});
	let err =
		futures::executor::block_on(Chain::broadcast_transaction(&host, &cx, request)).unwrap_err();
	match err {
		CallError::Domain(RemoteChainTransactionBroadcastError::V1(v01::GenericError {
			reason,
		})) => assert_eq!(reason, PERMISSION_DENIED_REASON),
		other => panic!("expected chain broadcast permission denial, got {other:?}"),
	}
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}

#[test]
fn preimage_lookup_cache_hit_emits_once_and_stays_open() {
	use futures::FutureExt;

	use crate::host_internal::bulletin::preimage_key;

	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let value = vec![4, 5, 6, 7];
	let key = preimage_key(&value);
	host.connection.services.cache_preimage(key, value.clone());

	let cx = CallContext::default();
	let request =
		RemotePreimageLookupSubscribeRequest::V1(v01::RemotePreimageLookupSubscribeRequest {
			key: key.to_vec(),
		});
	let mut subscription = futures::executor::block_on(host.lookup_subscribe(&cx, request));
	let item = futures::executor::block_on(subscription.next()).expect("preimage item");
	assert_eq!(
		item,
		Ok(RemotePreimageLookupSubscribeItem::V1(v01::RemotePreimageLookupSubscribeItem {
			value: Some(value)
		}))
	);
	// The subscription stays open (no completion/interrupt frame) after the
	// single cache-hit emission.
	assert!(subscription.next().now_or_never().is_none());
}

#[test]
fn preimage_lookup_forged_host_bytes_downgraded_to_miss() {
	use crate::host_internal::bulletin::preimage_key;

	let value = vec![1, 1, 2, 3, 5, 8];
	let key = preimage_key(&value);

	// Host returns bytes that do not hash to the requested key.
	let forged =
		Arc::new(StubPlatform { preimage_lookup_value: Some(vec![9, 9, 9]), ..Default::default() });
	let host = ProductRuntimeHost::new_compat(forged, Spawner::for_test());
	let cx = CallContext::default();
	let request =
		RemotePreimageLookupSubscribeRequest::V1(v01::RemotePreimageLookupSubscribeRequest {
			key: key.to_vec(),
		});
	let mut subscription = futures::executor::block_on(host.lookup_subscribe(&cx, request));
	let item = futures::executor::block_on(subscription.next()).expect("preimage item");
	assert_eq!(
		item,
		Ok(RemotePreimageLookupSubscribeItem::V1(v01::RemotePreimageLookupSubscribeItem {
			value: None
		}))
	);

	// Correct bytes pass the integrity check through.
	let genuine =
		Arc::new(StubPlatform { preimage_lookup_value: Some(value.clone()), ..Default::default() });
	let host = ProductRuntimeHost::new_compat(genuine, Spawner::for_test());
	let request =
		RemotePreimageLookupSubscribeRequest::V1(v01::RemotePreimageLookupSubscribeRequest {
			key: key.to_vec(),
		});
	let mut subscription = futures::executor::block_on(host.lookup_subscribe(&cx, request));
	let item = futures::executor::block_on(subscription.next()).expect("preimage item");
	assert_eq!(
		item,
		Ok(RemotePreimageLookupSubscribeItem::V1(v01::RemotePreimageLookupSubscribeItem {
			value: Some(value)
		}))
	);
}

fn storage_item(
	value: Option<&[u8]>,
) -> Result<HostLocalStorageChangeItem, CallError<HostLocalStorageSubscribeError>> {
	Ok(HostLocalStorageChangeItem::V1(v01::HostLocalStorageChangeItem {
		value: value.map(<[u8]>::to_vec),
	}))
}

fn subscribe_storage_key(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	key: &str,
) -> Subscription<HostLocalStorageChangeItem, CallError<HostLocalStorageSubscribeError>> {
	futures::executor::block_on(LocalStorage::subscribe(
		host,
		&CallContext::default(),
		HostLocalStorageSubscribeRequest::V1(v01::HostLocalStorageSubscribeRequest {
			key: key.to_string(),
		}),
	))
}

fn write_storage_key(host: &ProductRuntimeHost<RemoteAccountHolder>, key: &str, value: &[u8]) {
	futures::executor::block_on(host.write(
		&CallContext::default(),
		HostLocalStorageWriteRequest::V1(v01::HostLocalStorageWriteRequest {
			key: key.to_string(),
			value: value.to_vec(),
		}),
	))
	.expect("storage write");
}

#[test]
fn local_storage_subscribe_sees_writes_and_clears_but_not_identical_rewrites() {
	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let mut subscription = subscribe_storage_key(&host, "progress");
	let next = |subscription: &mut Subscription<
		HostLocalStorageChangeItem,
		CallError<HostLocalStorageSubscribeError>,
	>| { futures::executor::block_on(subscription.next()).expect("storage item") };

	assert_eq!(next(&mut subscription), storage_item(None), "the first item is the current value");

	write_storage_key(&host, "progress", b"1");
	assert_eq!(next(&mut subscription), storage_item(Some(b"1")));

	write_storage_key(&host, "progress", b"1");
	assert!(
		futures::FutureExt::now_or_never(subscription.next()).is_none(),
		"a byte-identical rewrite emits nothing"
	);
	assert_eq!(
		platform
			.local_storage_writes
			.lock()
			.expect("local storage writes mutex poisoned")
			.len(),
		2,
		"every write reaches the platform, so a host hanging quota or sync off \
         one still sees it; the subscription is what drops the repeat"
	);

	futures::executor::block_on(host.clear(
		&CallContext::default(),
		HostLocalStorageClearRequest::V1(v01::HostLocalStorageClearRequest {
			key: "progress".to_string(),
		}),
	))
	.expect("storage clear");
	assert_eq!(next(&mut subscription), storage_item(None));
}

#[test]
fn local_storage_subscribe_is_scoped_to_the_calling_product() {
	let platform = stub_platform();
	let mine =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let other = ProductRuntimeHost::new(platform, runtime_config("other.dot"), Spawner::for_test());
	write_storage_key(&mine, "shared", b"mine");

	let mut mine_items = subscribe_storage_key(&mine, "shared");
	let mut other_items = subscribe_storage_key(&other, "shared");
	assert_eq!(futures::executor::block_on(mine_items.next()), Some(storage_item(Some(b"mine"))));
	assert_eq!(
		futures::executor::block_on(other_items.next()),
		Some(storage_item(None)),
		"the same key name in another product is a different key"
	);

	write_storage_key(&mine, "shared", b"again");
	assert_eq!(futures::executor::block_on(mine_items.next()), Some(storage_item(Some(b"again"))));
	assert!(
		futures::FutureExt::now_or_never(other_items.next()).is_none(),
		"another product's write never reaches this subscriber"
	);
}

#[test]
fn local_storage_subscribe_interrupts_on_a_platform_stream_failure() {
	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let mut subscription = subscribe_storage_key(&host, "progress");
	assert_eq!(futures::executor::block_on(subscription.next()), Some(storage_item(None)));

	platform.fail_storage_subscriptions(
		&futures::executor::block_on(
			host.connection
				.product_storage_key(&ProductId::for_test("myapp.dot"), "progress".to_string()),
		)
		.expect("the key resolves"),
		"store unavailable",
	);

	assert_eq!(
		futures::executor::block_on(subscription.next()),
		Some(Err(CallError::HostFailure { reason: "store unavailable".to_string() })),
		"a platform failure reaches the product instead of freezing it on the last value"
	);
}

/// `session_info` signed in as the wallet whose root public key is `wallet`.
fn wallet_session(wallet: u8) -> SessionInfo {
	SessionInfo { public_key: [wallet; 32], ..session_info() }
}

fn read_own_storage(host: &ProductRuntimeHost<RemoteAccountHolder>, key: &str) -> Option<Vec<u8>> {
	let HostLocalStorageReadResponse::V2(v01::HostLocalStorageReadResponse { value }) =
		read_storage(host, None, key).expect("an own read is served")
	else {
		panic!("a v2 request answers with a v2 response");
	};
	value
}

/// The unscoped key `product`'s value at `key` is stored under.
fn unscoped_key(product: &str, key: &str) -> String {
	format!("{}{key}", ProductStorageKey::unscoped_owner_prefix(&ProductId::for_test(product)))
}

#[test]
fn each_wallet_and_the_signed_out_state_keep_their_own_values() {
	// Product storage is per wallet: a product opened by the next wallet on a
	// shared device must not read what it stored for the previous one, and a
	// wallet that signs back in finds its own values again.
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	let sessions = host.test_session_state();
	write_storage_key(&host, "k", b"signed out");
	sessions.set_session(wallet_session(1));
	write_storage_key(&host, "k", b"wallet 1");
	sessions.set_session(wallet_session(2));
	let wallet_2_first_read = read_own_storage(&host, "k");
	write_storage_key(&host, "k", b"wallet 2");

	sessions.set_session(wallet_session(1));
	let wallet_1 = read_own_storage(&host, "k");
	sessions.clear_session();
	let signed_out = read_own_storage(&host, "k");

	assert_eq!(
		(wallet_2_first_read, wallet_1, signed_out),
		(None, Some(b"wallet 1".to_vec()), Some(b"signed out".to_vec())),
	);
}

/// The next item `subscription` holds, which a stubbed store always has
/// ready.
fn next_ready(
	subscription: &mut Subscription<
		HostLocalStorageChangeItem,
		CallError<HostLocalStorageSubscribeError>,
	>,
) -> Option<Result<HostLocalStorageChangeItem, CallError<HostLocalStorageSubscribeError>>> {
	futures::FutureExt::now_or_never(subscription.next())
		.expect("the subscription has an item ready")
}

/// The key `product`'s value at `key` is stored under for `wallet`.
fn wallet_key(product: &str, wallet: u8, key: &str) -> String {
	ProductStorageKey::new(
		ProductId::for_test(product),
		ProductStorageScope::Account([wallet; 32]),
		key,
	)
	.encode()
}

/// The product storage keys `platform` holds, without the core's own slots.
fn product_storage_keys(platform: &StubPlatform) -> Vec<String> {
	let storage = platform.local_storage.lock().expect("mutex");
	let mut keys: Vec<String> = storage
		.keys()
		.filter(|key| ProductStorageKey::owner_of(key).is_some())
		.cloned()
		.collect();
	keys.sort();
	keys
}

#[test]
fn a_storage_subscription_follows_the_wallet_signed_in() {
	let platform = stub_platform();
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let sessions = host.test_session_state();
	sessions.set_session(wallet_session(1));
	write_storage_key(&host, "k", b"wallet 1");
	let mut subscription = subscribe_storage_key(&host, "k");
	assert_eq!(next_ready(&mut subscription), Some(storage_item(Some(b"wallet 1"))));

	sessions.set_session(wallet_session(2));
	assert_eq!(
		next_ready(&mut subscription),
		Some(storage_item(None)),
		"the next wallet sees its own, empty, value"
	);
	write_storage_key(&host, "k", b"wallet 2");
	assert_eq!(next_ready(&mut subscription), Some(storage_item(Some(b"wallet 2"))));

	futures::executor::block_on(crate::platform::ProductStorage::write(
		&*platform,
		wallet_key("myapp.dot", 1, "k"),
		b"wallet 1 again".to_vec(),
	))
	.expect("stub storage accepts the write");
	assert!(
		futures::FutureExt::now_or_never(subscription.next()).is_none(),
		"a change to a wallet that is not signed in never reaches the subscriber"
	);
}

#[test]
fn unscoped_values_move_to_the_wallet_signed_in_when_first_needed() {
	// The first launch after the upgrade decides who owned the values: the
	// wallet signed in then. Nobody who signs in later reads them.
	let platform = stub_platform();
	{
		let mut storage = platform.local_storage.lock().expect("mutex");
		storage.insert(unscoped_key("myapp.dot", "k"), b"from before".to_vec());
		storage.insert(unscoped_key("other.dot", "k"), b"another product's".to_vec());
	}
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	let sessions = host.test_session_state();
	sessions.set_session(wallet_session(1));
	let first_wallet = read_own_storage(&host, "k");
	sessions.set_session(wallet_session(2));
	let next_wallet = read_own_storage(&host, "k");
	sessions.clear_session();
	let signed_out = read_own_storage(&host, "k");

	assert_eq!(
		(first_wallet, next_wallet, signed_out),
		(Some(b"from before".to_vec()), None, None),
	);
	assert_eq!(
		product_storage_keys(&platform),
		vec![unscoped_key("other.dot", "k"), wallet_key("myapp.dot", 1, "k")],
		"the old key is gone, and another product's values wait for that product"
	);
}

#[test]
fn unscoped_values_stay_signed_out_when_nobody_was_signed_in() {
	// A device whose store holds no session was used signed out, so its
	// unscoped values stay with the signed-out state rather than go to
	// whichever wallet signs in next.
	let (host, pairing_host) = booting_host_with_an_unscoped_value(stub_platform(), "myapp.dot");
	run_boot_restore(&host, &pairing_host);
	let signed_out = read_own_storage(&host, "k");
	host.test_session_state().set_session(wallet_session(1));
	let wallet = read_own_storage(&host, "k");

	assert_eq!((signed_out, wallet), (Some(b"from before".to_vec()), None));
}

#[test]
fn unscoped_values_wait_for_a_wallet_while_the_core_cannot_read_the_session() {
	// A core that could not read the stored session is signed out without
	// knowing who uses the device. Handing the unscoped values to the
	// signed-out state then would hide them from their wallet for good.
	let platform =
		Arc::new(StubPlatform { session_error: Some("store unavailable"), ..Default::default() });
	let (host, pairing_host) = booting_host_with_an_unscoped_value(platform, "myapp.dot");
	run_boot_restore(&host, &pairing_host);
	let signed_out = read_own_storage(&host, "k");
	host.test_session_state().set_session(wallet_session(1));
	let wallet = read_own_storage(&host, "k");

	assert_eq!((signed_out, wallet), (None, Some(b"from before".to_vec())));
}

#[test]
fn every_product_moves_its_unscoped_values_to_the_same_owner() {
	// The owner is decided once for the whole device. Another product used
	// first under a later wallet must not hand that wallet its own old values.
	let platform = stub_platform();
	{
		let mut storage = platform.local_storage.lock().expect("mutex");
		storage.insert(unscoped_key("myapp.dot", "k"), b"my own".to_vec());
		storage.insert(unscoped_key("other.dot", "k"), b"another product's".to_vec());
	}
	let first =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	first.test_session_state().set_session(wallet_session(1));
	read_own_storage(&first, "k");

	let later =
		ProductRuntimeHost::new(platform.clone(), runtime_config("other.dot"), Spawner::for_test());
	let sessions = later.test_session_state();
	sessions.set_session(wallet_session(2));
	let later_wallet = read_own_storage(&later, "k");
	sessions.set_session(wallet_session(1));
	let owner = read_own_storage(&later, "k");

	assert_eq!((later_wallet, owner), (None, Some(b"another product's".to_vec())));
}

/// Core storage held in memory whose reads yield to the executor once they
/// have read, so another task runs between a read and the write after it.
#[derive(Default)]
struct StorageYieldingAfterReads(MemoryCoreStorage);

#[async_trait::async_trait]
impl PlatformCoreStorage for StorageYieldingAfterReads {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, truapi::latest::GenericError> {
		let value = self.0.read_core_storage(key).await;
		let mut yielded = false;
		futures::future::poll_fn(|cx| {
			if yielded {
				return std::task::Poll::Ready(());
			}
			yielded = true;
			cx.waker().wake_by_ref();
			std::task::Poll::Pending
		})
		.await;
		value
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), truapi::latest::GenericError> {
		self.0.write_core_storage(key, value).await
	}

	async fn clear_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<(), truapi::latest::GenericError> {
		self.0.clear_core_storage(key).await
	}

	async fn compare_exchange_core_storage(
		&self,
		key: CoreStorageKey,
		expected: Option<Vec<u8>>,
		replacement: Vec<u8>,
		notify_on_success: bool,
	) -> Result<bool, truapi::latest::GenericError> {
		self.0
			.compare_exchange_core_storage(key, expected, replacement, notify_on_success)
			.await
	}

	fn core_storage_changed(&self, key: CoreStorageKey) {
		self.0.core_storage_changed(key);
	}
}

#[test]
fn owners_decided_at_the_same_time_settle_on_one() {
	// Two products' first storage calls can be in flight together across a
	// sign-in. Each finds no owner recorded; if both then recorded their own
	// scope, each would move its values there and the device's old values
	// would end up split between two people.
	let platform = Arc::new(StubPlatform {
		core_storage_override: Some(Arc::new(StorageYieldingAfterReads::default())),
		..Default::default()
	});
	let (host_config, _) = runtime_config("myapp.dot");
	let services = RuntimeServices::new(
		platform as Arc<dyn Platform>,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	let signed_out = ProductStorageScope::Anonymous;

	let owners = futures::executor::block_on(futures::future::join(
		services.unscoped_storage_owner(signed_out),
		services.unscoped_storage_owner(ProductStorageScope::Account([1; 32])),
	));

	assert_eq!(owners, (Ok(Some(signed_out)), Ok(Some(signed_out))));
}

#[test]
fn an_unreadable_owner_leaves_unscoped_values_where_they_are() {
	// An owner this core cannot read, such as one a later release recorded,
	// says nothing about whose the values are. Failing storage calls over it
	// would leave the product unable to use its storage at all.
	let platform = stub_platform();
	platform
		.local_storage
		.lock()
		.expect("mutex")
		.insert(unscoped_key("myapp.dot", "k"), b"from before".to_vec());
	futures::executor::block_on(
		platform.write_core_storage(CoreStorageKey::UnscopedProductStorageOwner, vec![9]),
	)
	.expect("seed an unreadable owner");
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(wallet_session(1));

	let read = read_own_storage(&host, "k");

	assert_eq!(
		(read, product_storage_keys(&platform)),
		(None, vec![unscoped_key("myapp.dot", "k")])
	);
}

#[test]
fn a_product_with_no_unscoped_values_leaves_their_owner_open() {
	// A product that never stored anything says nothing about who used the
	// device before, so it must not decide whose another product's values are.
	let platform = stub_platform();
	platform
		.local_storage
		.lock()
		.expect("mutex")
		.insert(unscoped_key("other.dot", "k"), b"another product's".to_vec());
	let empty =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	empty.test_session_state().set_session(wallet_session(2));
	read_own_storage(&empty, "k");

	let owner =
		ProductRuntimeHost::new(platform.clone(), runtime_config("other.dot"), Spawner::for_test());
	owner.test_session_state().set_session(wallet_session(1));

	assert_eq!(read_own_storage(&owner, "k"), Some(b"another product's".to_vec()));
}

#[test]
fn a_moved_value_never_replaces_one_the_wallet_already_stored() {
	let platform = stub_platform();
	{
		let mut storage = platform.local_storage.lock().expect("mutex");
		storage.insert(unscoped_key("myapp.dot", "k"), b"from before".to_vec());
		storage.insert(wallet_key("myapp.dot", 1, "k"), b"written since".to_vec());
	}
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(wallet_session(1));

	assert_eq!(read_own_storage(&host, "k"), Some(b"written since".to_vec()));
	assert_eq!(
		product_storage_keys(&platform),
		vec![wallet_key("myapp.dot", 1, "k")],
		"the old key is cleared either way"
	);
}

#[test]
fn a_failed_move_fails_the_call_and_runs_again_on_the_next() {
	// Serving the call anyway would let the product write over a value that
	// has not moved yet, or decide it has no data.
	let platform = stub_platform();
	platform
		.local_storage
		.lock()
		.expect("mutex")
		.insert(unscoped_key("myapp.dot", "k"), b"from before".to_vec());
	*platform.product_storage_listing_error.lock().expect("mutex") = Some("store unavailable");
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(wallet_session(1));

	let failed = read_storage(&host, None, "k");
	*platform.product_storage_listing_error.lock().expect("mutex") = None;

	assert_eq!(
		failed.unwrap_err(),
		CallError::Domain(HostLocalStorageReadError::V2(v02::HostLocalStorageReadError::Unknown {
			reason: "store unavailable".to_string()
		}))
	);
	assert_eq!(read_own_storage(&host, "k"), Some(b"from before".to_vec()));
}

#[test]
fn a_storage_subscription_moves_unscoped_values_first() {
	let platform = stub_platform();
	platform
		.local_storage
		.lock()
		.expect("mutex")
		.insert(unscoped_key("myapp.dot", "k"), b"from before".to_vec());
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	host.test_session_state().set_session(wallet_session(1));

	let mut subscription = subscribe_storage_key(&host, "k");

	assert_eq!(next_ready(&mut subscription), Some(storage_item(Some(b"from before"))));
}

#[test]
fn a_storage_subscription_whose_move_fails_ends_with_the_failure() {
	let platform = stub_platform();
	*platform.product_storage_listing_error.lock().expect("mutex") = Some("store unavailable");
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());

	let mut subscription = subscribe_storage_key(&host, "k");

	assert_eq!(
		(next_ready(&mut subscription), next_ready(&mut subscription)),
		(Some(Err(CallError::HostFailure { reason: "store unavailable".to_string() })), None)
	);
}

/// A pairing host for `product` whose core has not yet read the session
/// `platform` keeps, as while the host boots, with `product`'s value at `k`
/// under an unscoped key.
fn booting_host_with_an_unscoped_value(
	platform: Arc<StubPlatform>,
	product: &str,
) -> (ProductRuntimeHost<RemoteAccountHolder>, Arc<PairingHost>) {
	platform
		.local_storage
		.lock()
		.expect("mutex")
		.insert(unscoped_key(product, "k"), b"from before".to_vec());
	let (host_config, product) = runtime_config(product);
	let services = RuntimeServices::new(
		platform as Arc<dyn Platform>,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	(host, pairing_host)
}

/// Runs the restore of the stored session a pairing host's core starts at
/// boot, and waits for it to finish.
fn run_boot_restore(host: &ProductRuntimeHost<RemoteAccountHolder>, pairing_host: &PairingHost) {
	pairing_host.session().clone().start_session_store_sync(Spawner::for_test());
	let sessions = host.test_session_state();
	wait_until(
		|| futures::FutureExt::now_or_never(sessions.restored()).is_some(),
		"the boot restore never finished",
	);
}

/// Restores wallet 1 as the session the host keeps.
fn restore_wallet_1(host: &ProductRuntimeHost<RemoteAccountHolder>) {
	let sessions = host.test_session_state();
	sessions.set_session(wallet_session(1));
	futures::executor::block_on(sessions.mark_restored());
}

#[test]
fn a_storage_call_made_while_the_host_boots_reaches_the_wallet_it_restores() {
	// Until the core has read the stored session it cannot tell a signed-out
	// device from one whose wallet it has not restored yet. Answering early
	// would serve the signed-out values, and fix them as the owner of the old
	// ones.
	let (host, _) = booting_host_with_an_unscoped_value(stub_platform(), "myapp.dot");
	let cx = CallContext::default();
	let mut read = Box::pin(LocalStorage::read(
		&host,
		&cx,
		HostLocalStorageReadRequest::V2(v02::HostLocalStorageReadRequest {
			product: None,
			key: "k".to_string(),
		}),
	));
	assert!(
		futures::FutureExt::now_or_never(&mut read).is_none(),
		"the call waits for the stored session"
	);

	restore_wallet_1(&host);

	assert_eq!(
		futures::executor::block_on(read),
		Ok(HostLocalStorageReadResponse::V2(v01::HostLocalStorageReadResponse {
			value: Some(b"from before".to_vec())
		}))
	);
}

#[test]
fn a_storage_subscription_opened_while_the_host_boots_starts_with_the_wallet_it_restores() {
	let (host, _) = booting_host_with_an_unscoped_value(stub_platform(), "myapp.dot");
	let mut subscription = subscribe_storage_key(&host, "k");
	assert!(
		futures::FutureExt::now_or_never(subscription.next()).is_none(),
		"the subscription waits for the stored session"
	);

	restore_wallet_1(&host);

	assert_eq!(next_ready(&mut subscription), Some(storage_item(Some(b"from before"))));
}

/// The core reads the stored session itself at boot, and a host may also ask
/// it to. Either one lets a storage call that was waiting through, to the
/// wallet the stored session names.
#[test]
fn restoring_the_stored_session_lets_a_waiting_storage_call_through() {
	let restores: [fn(&PairingHost); 2] = [
		|pairing_host| pairing_host.session().clone().start_session_store_sync(Spawner::for_test()),
		|pairing_host| {
			futures::executor::block_on(pairing_host.session().activate_stored_session())
				.expect("the stored session activates")
		},
	];
	for restore in restores {
		let stored = sso_session_info();
		let platform = Arc::new(StubPlatform {
			session_blob: Some(encode_persisted_session(&stored)),
			..Default::default()
		});
		let (host, pairing_host) =
			booting_host_with_an_unscoped_value(platform.clone(), "myapp.dot");
		let cx = CallContext::default();
		let mut read = Box::pin(LocalStorage::read(
			&host,
			&cx,
			HostLocalStorageReadRequest::V2(v02::HostLocalStorageReadRequest {
				product: None,
				key: "k".to_string(),
			}),
		));
		assert!(
			futures::FutureExt::now_or_never(&mut read).is_none(),
			"the call waits for the stored session"
		);

		restore(&pairing_host);

		let answered = finish(ANSWER_WAIT, read);
		let wallet_key = ProductStorageKey::new(
			ProductId::for_test("myapp.dot"),
			ProductStorageScope::Account(stored.public_key),
			"k",
		)
		.encode();
		assert_eq!(
			(answered, product_storage_keys(&platform)),
			(
				Ok(HostLocalStorageReadResponse::V2(v01::HostLocalStorageReadResponse {
					value: Some(b"from before".to_vec())
				})),
				vec![wallet_key]
			)
		);
	}
}

/// The owner of unscoped product storage values `platform` records.
fn recorded_unscoped_storage_owner(platform: &StubPlatform) -> Option<ProductStorageScope> {
	let stored = futures::executor::block_on(
		platform.read_core_storage(CoreStorageKey::UnscopedProductStorageOwner),
	)
	.expect("the stub reads its core storage");
	stored.map(|owner| {
		ProductStorageScope::decode(&mut owner.as_slice()).expect("the core records a scope")
	})
}

/// What `platform` stores, without a stored session, as a pairing host finds
/// it at the next boot after signing out.
fn next_boot_after_sign_out(platform: &StubPlatform) -> Arc<StubPlatform> {
	let next_boot = Arc::new(StubPlatform::default());
	*next_boot.local_storage.lock().expect("mutex") =
		platform.local_storage.lock().expect("mutex").clone();
	next_boot
}

/// The wallet signed in when the update landed is the best guess of whose the
/// old values are. Leaving the choice to the first product that reads them
/// would hand them to the signed-out state, or to the next wallet on a shared
/// device, if that wallet signs out first.
#[test]
fn unscoped_values_stay_with_the_restored_wallet_when_it_signs_out_before_a_product_reads_them() {
	let stored = sso_session_info();
	let platform = Arc::new(StubPlatform {
		session_blob: Some(encode_persisted_session(&stored)),
		..Default::default()
	});
	let (host, pairing_host) = booting_host_with_an_unscoped_value(platform.clone(), "myapp.dot");
	run_boot_restore(&host, &pairing_host);
	futures::executor::block_on(host.disconnect());

	let (host, pairing_host) =
		booting_host_with_an_unscoped_value(next_boot_after_sign_out(&platform), "myapp.dot");
	run_boot_restore(&host, &pairing_host);
	let signed_out = read_own_storage(&host, "k");
	let sessions = host.test_session_state();
	sessions.set_session(wallet_session(2));
	let next_wallet = read_own_storage(&host, "k");
	sessions.set_session(stored);
	let restored_wallet = read_own_storage(&host, "k");

	assert_eq!(
		(signed_out, next_wallet, restored_wallet),
		(None, None, Some(b"from before".to_vec()))
	);
}

/// A way a pairing host's core installs the session `blob` holds.
type InstallSession = fn(&ProductRuntimeHost<RemoteAccountHolder>, &PairingHost, &[u8]);

/// However a pairing host's core gets a wallet's session, restored from the
/// host's store at boot or when the host asks, or handed over by a host that
/// keeps it, that wallet becomes the owner of the unscoped values.
#[test]
fn every_session_a_pairing_host_installs_records_its_wallet_as_the_owner_of_unscoped_values() {
	let stored = sso_session_info();
	let blob = encode_persisted_session(&stored);
	let installs: [InstallSession; 3] = [
		|host, pairing_host, _| run_boot_restore(host, pairing_host),
		|_, pairing_host, _| {
			futures::executor::block_on(pairing_host.session().activate_stored_session())
				.expect("the stored session activates")
		},
		|_, pairing_host, blob| {
			futures::executor::block_on(pairing_host.session().activate_external_session(blob))
				.expect("the host's session activates")
		},
	];
	let owners: Vec<Option<ProductStorageScope>> = installs
		.into_iter()
		.map(|install| {
			let platform =
				Arc::new(StubPlatform { session_blob: Some(blob.clone()), ..Default::default() });
			let (host, pairing_host) =
				booting_host_with_an_unscoped_value(platform.clone(), "myapp.dot");
			install(&host, &pairing_host, &blob);
			recorded_unscoped_storage_owner(&platform)
		})
		.collect();

	assert_eq!(owners, vec![Some(ProductStorageScope::Account(stored.public_key)); 3]);
}

/// Records every transition the worker manager requests.
#[derive(Default)]
struct DemandRecorder {
	transitions: Arc<Mutex<Vec<(String, WorkerTransition)>>>,
	attempts: Mutex<std::collections::HashMap<String, Arc<crate::WorkerAttempt>>>,
}

impl DemandRecorder {
	fn seen(&self) -> Vec<(String, WorkerTransition)> {
		self.transitions.lock().expect("demand recorder mutex poisoned").clone()
	}

	fn attempt(&self, product: &str) -> Arc<crate::WorkerAttempt> {
		self.attempts.lock().expect("demand recorder mutex poisoned")[product].clone()
	}
}

impl crate::WorkerEngine for DemandRecorder {
	fn start(&self, attempt: Arc<crate::WorkerAttempt>) -> Arc<dyn crate::WorkerLaunch> {
		let product = attempt.product().to_string();
		self.attempts.lock().unwrap().insert(product.clone(), attempt);
		let transitions = self.transitions.clone();
		transitions.lock().unwrap().push((product.clone(), WorkerTransition::Start));
		Arc::new(move || {
			transitions.lock().unwrap().push((product.clone(), WorkerTransition::Stop))
		})
	}
}

#[test]
fn theme_subscribe_maps_platform_values() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let mut subscription = futures::executor::block_on(Theme::subscribe(
		&host,
		&cx,
		truapi::versioned::theme::HostThemeSubscribeRequest::V1,
	));
	let item = futures::executor::block_on(subscription.next()).expect("theme item");
	assert_eq!(
		item,
		Ok(HostThemeSubscribeItem::V1(v01::HostThemeSubscribeItem {
			name: v01::ThemeName::Custom("midnight".to_string()),
			variant: v01::ThemeVariant::Dark,
		}))
	);
}

#[test]
fn legacy_create_transaction_rejects_raw_key_mismatch() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	let cx = CallContext::default();
	let request = LegacyAccountTxPayload::V1(v01::LegacyAccountTxPayload {
		signer: [0; 32],
		genesis_hash: [1; 32],
		call_data: vec![0],
		extensions: vec![],
		tx_ext_version: 0,
	});
	let err =
		futures::executor::block_on(host.create_transaction_with_legacy_account(&cx, request))
			.unwrap_err();
	match err {
		CallError::Domain(HostCreateTransactionWithLegacyAccountError::V1(
			v01::HostCreateTransactionError::Unknown { reason },
		)) => assert_eq!(reason, "Account can't be derived from product account id"),
		other => panic!("expected legacy signer mismatch, got {other:?}"),
	}
}

#[test]
fn legacy_create_transaction_accepts_identity_account_then_routes_legacy_request() {
	let session = sso_session_info();
	let identity = session.identity_account_id.unwrap();
	let platform = Arc::new(StubPlatform {
        create_transaction_confirmed: true,
        sso_response_script: Some(sso_success_response_script(
            &session,
            crate::host_internal::sso_messages::RemoteMessage {
                message_id: "wallet-identity-create-tx-1".to_string(),
                data: crate::host_internal::sso_messages::RemoteMessageData::V1(
                    crate::host_internal::sso_messages::v1::RemoteMessage::CreateTransactionResponse(
                        crate::host_internal::sso_messages::Response {
                            responding_to: "identity-create-tx-1".to_string(),
                            payload: Ok(vec![0xca, 0xfe]),
                        },
                    ),
                ),
            },
        )),
        ..Default::default()
    });
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	let cx = CallContext::with_request_id("identity-create-tx-1".to_string());
	let tx_payload = v01::LegacyAccountTxPayload {
		signer: identity,
		genesis_hash: [1; 32],
		call_data: vec![0],
		extensions: vec![],
		tx_ext_version: 0,
	};
	let request = LegacyAccountTxPayload::V1(tx_payload.clone());

	let response =
		futures::executor::block_on(host.create_transaction_with_legacy_account(&cx, request))
			.unwrap();

	let HostCreateTransactionWithLegacyAccountResponse::V1(inner) = response;
	assert_eq!(inner.transaction, vec![0xca, 0xfe]);
	let message = submitted_remote_message(&platform, &session);
	let crate::host_internal::sso_messages::RemoteMessageData::V1(
        crate::host_internal::sso_messages::v1::RemoteMessage::CreateTransactionWithLegacyAccountRequest(
            request,
        ),
    ) = message.data
    else {
        panic!("expected identity transaction request");
    };
	let crate::host_internal::sso_messages::CreateTransactionLegacyPayload::V1(payload) =
		request.payload;
	assert_eq!(payload.signer, identity);
	assert_eq!(
		*platform.create_transaction_reviews.lock().unwrap(),
		vec![CreateTransactionReview::LegacyAccount {
			account: LegacySigningAccount::Identity,
			payload: tx_payload,
		}]
	);
}

#[test]
fn legacy_create_transaction_accepts_derived_key_then_returns_sso_response() {
	let session = sso_session_info();
	let signer = test_product_account_public("myapp.dot", 0);
	let platform = Arc::new(StubPlatform {
        create_transaction_confirmed: true,
        sso_response_script: Some(sso_success_response_script(
            &session,
            crate::host_internal::sso_messages::RemoteMessage {
                message_id: "wallet-legacy-create-tx-1".to_string(),
                data: crate::host_internal::sso_messages::RemoteMessageData::V1(
                    crate::host_internal::sso_messages::v1::RemoteMessage::CreateTransactionResponse(
                        crate::host_internal::sso_messages::Response {
                            responding_to: "legacy-create-tx-1".to_string(),
                            payload: Ok(vec![0xca, 0xfe]),
                        },
                    ),
                ),
            },
        )),
        ..Default::default()
    });
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	let cx = CallContext::with_request_id("legacy-create-tx-1".to_string());
	let tx_payload = v01::LegacyAccountTxPayload {
		signer,
		genesis_hash: [1; 32],
		call_data: vec![0],
		extensions: vec![],
		tx_ext_version: 0,
	};
	let request = LegacyAccountTxPayload::V1(tx_payload.clone());

	let response =
		futures::executor::block_on(host.create_transaction_with_legacy_account(&cx, request))
			.unwrap();

	let HostCreateTransactionWithLegacyAccountResponse::V1(inner) = response;
	assert_eq!(inner.transaction, vec![0xca, 0xfe]);
	let message = submitted_remote_message(&platform, &session);
	let crate::host_internal::sso_messages::RemoteMessageData::V1(
		crate::host_internal::sso_messages::v1::RemoteMessage::CreateTransactionRequest(request),
	) = message.data
	else {
		panic!("expected product transaction request");
	};
	let crate::host_internal::sso_messages::CreateTransactionPayload::V1(payload) = request.payload;
	let product_account = v01::ProductAccountId {
		dot_ns_identifier: ProductId::for_test("myapp.dot"),
		derivation_index: v01::DerivationIndex::Index(0),
	};
	assert_eq!(payload.signer, product_account);
	let reviews = platform.create_transaction_reviews.lock().unwrap();
	assert!(reviews.is_empty(), "the product's own account signs without a review");
}

#[test]
fn resource_allocation_rejects_without_session() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let err = futures::executor::block_on(ResourceAllocation::request(
		&host,
		&cx,
		resource_allocation_request(),
	))
	.unwrap_err();
	match err {
		CallError::Domain(HostRequestResourceAllocationError::V1(
			v01::ResourceAllocationError::Unknown { reason },
		)) => assert_eq!(reason, "No active session"),
		other => panic!("expected no-session resource allocation error, got {other:?}"),
	}
}

#[test]
fn resource_allocation_remembers_denial_without_provisioning() {
	let platform = stub_platform();
	let host = ProductRuntimeHost::new_compat(platform.clone(), crate::Spawner::for_test());
	install_pairing_session(&host, session_info());
	futures::executor::block_on(async {
		let response = ResourceAllocation::request(
			&host,
			&CallContext::default(),
			resource_allocation_request(),
		)
		.await
		.unwrap();
		assert_eq!(
			response,
			HostRequestResourceAllocationResponse::V1(v01::HostRequestResourceAllocationResponse {
				outcomes: vec![v01::AllocationOutcome::Rejected; 2],
			},)
		);
		for _ in 0..2 {
			assert!(
				ResourceAllocation::request(
					&host,
					&CallContext::default(),
					resource_allocation_request(),
				)
				.await
				.is_err()
			);
		}
		assert_eq!(
			host.connection
				.permission_authorization_status(
					crate::platform::PermissionAuthorizationRequest::StatementStoreAllowance {
						derivation_index: None,
					},
				)
				.await
				.unwrap(),
			crate::platform::PermissionAuthorizationStatus::Denied
		);
	});
	assert_eq!(platform.resource_allocation_reviews.lock().unwrap().len(), 1);
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}

#[test]
fn resource_allocation_rejects_when_user_declines() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	let response = futures::executor::block_on(ResourceAllocation::request(
		&host,
		&cx,
		resource_allocation_request(),
	))
	.unwrap();
	assert_eq!(
		response,
		HostRequestResourceAllocationResponse::V1(v01::HostRequestResourceAllocationResponse {
			outcomes: vec![v01::AllocationOutcome::Rejected; 2],
		})
	);
}

#[test]
fn resource_allocation_maps_confirmation_failure_to_host_failure() {
	let host = ProductRuntimeHost::new_compat(
		Arc::new(StubPlatform {
			resource_allocation_error: Some("modal failed"),
			..Default::default()
		}),
		Spawner::for_test(),
	);
	install_pairing_session(&host, session_info());
	let cx = CallContext::default();
	let err = futures::executor::block_on(ResourceAllocation::request(
		&host,
		&cx,
		resource_allocation_request(),
	))
	.unwrap_err();
	std::assert_matches!(err, CallError::HostFailure { reason } if reason.contains("modal failed"));
}

#[test]
fn resource_allocation_respects_a_shorter_call_context_timeout() {
	let session = sso_session_info();
	let message_id = "allocation-timeout";
	let mut rpc_responses = sso_success_responses(
		&session,
		message_id,
		crate::host_internal::sso_messages::RemoteMessage {
			message_id: "wallet-allocation-timeout".to_string(),
			data: crate::host_internal::sso_messages::RemoteMessageData::V1(
				crate::host_internal::sso_messages::v1::RemoteMessage::ResourceAllocationResponse(
					crate::host_internal::sso_messages::Response {
						responding_to: message_id.to_string(),
						payload: Ok(vec![]),
					},
				),
			),
		},
	);
	rpc_responses.truncate(3);
	let platform = Arc::new(StubPlatform {
		resource_allocation_confirmed: true,
		rpc_responses,
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session);
	let mut cx = CallContext::with_request_id(message_id.to_string());
	// The People connection is dialled in a task of its own, so the timeout
	// leaves it time to subscribe. No allocation response is scripted, so the
	// call still ends by the timeout.
	cx.set_timeout(std::time::Duration::from_millis(500));

	let err = futures::executor::block_on(ResourceAllocation::request(
		&host,
		&cx,
		resource_allocation_request(),
	))
	.unwrap_err();

	match err {
		CallError::Domain(HostRequestResourceAllocationError::V1(
			v01::ResourceAllocationError::Unknown { reason },
		)) => {
			assert_eq!(
				reason,
				"Account authority request timed out after 500ms for allocation-timeout"
			)
		},
		other => panic!("expected resource-allocation timeout, got {other:?}"),
	}

	wait_until(
		|| recorded_rpc_method_count(&platform.sent_rpc, "statement_unsubscribeStatement") == 2,
		"timed-out resource allocation did not unsubscribe statement streams",
	);
}

#[test]
fn resource_allocation_withdrawn_at_the_prompt_is_never_requested() {
	let (_release, gate) = futures::channel::oneshot::channel();
	let platform = Arc::new(StubPlatform {
		resource_allocation_confirmed: true,
		resource_allocation_confirmation_gate: Mutex::new(Some(gate)),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("alloc-withdrawn".to_string(), cancel.clone());
	let mut call = Box::pin(ResourceAllocation::request(&host, &cx, resource_allocation_request()));
	assert!(call.as_mut().now_or_never().is_none());
	assert_eq!(platform.resource_allocation_reviews.lock().unwrap().len(), 1);

	cancel.cancel();

	let err = call
		.as_mut()
		.now_or_never()
		.expect("a withdrawn call stops waiting on the prompt")
		.unwrap_err();
	assert_eq!(
		err,
		CallError::Domain(HostRequestResourceAllocationError::V1(
			v01::ResourceAllocationError::Unknown {
				reason: "Account authority request cancelled for alloc-withdrawn".to_string(),
			}
		))
	);
	assert_eq!(recorded_rpc_method_count(&platform.sent_rpc, "statement_subscribeStatement"), 0);
}

/// The unwind grace exists for a call that already started. One whose token
/// fired before it got here must not be started just to be unwound.
#[test]
fn an_authority_call_withdrawn_before_it_starts_is_never_polled() {
	let cancel = truapi::CancellationToken::default();
	cancel.cancel();
	let cx = CallContext::with_parts("withdrawn-before-start".to_string(), cancel);
	let started = AtomicBool::new(false);
	let call = async {
		started.store(true, Ordering::SeqCst);
		Ok::<(), AuthorityError>(())
	};

	let result = remote_authority_call(&cx, call)
		.now_or_never()
		.expect("a withdrawn call settles without waiting");

	assert_eq!(
		(result, started.load(Ordering::SeqCst)),
		(
			Err(AuthorityError::Cancelled(AuthorityCancelError::new(
				"withdrawn-before-start",
				CancellationReason::Cancelled,
			))),
			false,
		)
	);
}

#[test]
fn resource_allocation_accepts_confirmation_then_returns_sso_response() {
	let session = sso_session_info();
	let slot_account_key = {
		let mini_secret = schnorrkel::MiniSecretKey::from_bytes(&[12; 32]).unwrap();
		let keypair = mini_secret.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
		keypair.secret.to_bytes().to_vec()
	};
	let platform = Arc::new(StubPlatform {
        resource_allocation_confirmed: true,
        sso_response_script: Some(sso_success_response_script(
            &session,
            crate::host_internal::sso_messages::RemoteMessage {
                message_id: "wallet-alloc-1".to_string(),
                data: crate::host_internal::sso_messages::RemoteMessageData::V1(
                    crate::host_internal::sso_messages::v1::RemoteMessage::ResourceAllocationResponse(
                        crate::host_internal::sso_messages::Response {
                            responding_to: "alloc-1".to_string(),
                            payload: Ok(vec![
                                crate::host_internal::sso_messages::SsoAllocationOutcome::Allocated(
                                    crate::host_internal::sso_messages::SsoAllocatedResource::StatementStoreAllowance {
                                        slot_account_key,
                                    },
                                ),
                                crate::host_internal::sso_messages::SsoAllocationOutcome::Rejected,
                                crate::host_internal::sso_messages::SsoAllocationOutcome::NotAvailable,
                            ]),
                        },
                    ),
                ),
            },
        )),
        ..Default::default()
    });
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	let cx = CallContext::with_request_id("alloc-1".to_string());
	let response = futures::executor::block_on(ResourceAllocation::request(
		&host,
		&cx,
		resource_allocation_request(),
	))
	.unwrap();
	let HostRequestResourceAllocationResponse::V1(inner) = response;
	assert_eq!(
		inner.outcomes,
		vec![
			v01::AllocationOutcome::Allocated,
			v01::AllocationOutcome::Rejected,
			v01::AllocationOutcome::NotAvailable,
		]
	);
	let message = submitted_remote_message(&platform, &session);
	std::assert_matches!(
		message.data,
		crate::host_internal::sso_messages::RemoteMessageData::V1(
			crate::host_internal::sso_messages::v1::RemoteMessage::ResourceAllocationRequest(_)
		)
	);
}

/// A paired host is granted nothing when its session drops while the phone is
/// asked, so the product gets `Unknown`, as for a session lost before the call,
/// and no resource reads as unavailable.
#[test]
fn a_paired_allocation_fails_when_the_session_drops_during_the_wait() {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		resource_allocation_confirmed: true,
		sso_response_script: Some(sso_peer_disconnect_response_script(&session)),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());
	install_pairing_session(&host, session);

	let response = futures::executor::block_on(ResourceAllocation::request(
		&host,
		&CallContext::with_request_id("alloc-disconnect".to_string()),
		resource_allocation_request(),
	));

	assert_eq!(
		response,
		Err(CallError::Domain(HostRequestResourceAllocationError::V1(
			v01::ResourceAllocationError::Unknown { reason: "Disconnected".to_string() }
		)))
	);
}

pub fn auto_signing_test_platform(session: &SessionInfo, request_id: &str) -> Arc<StubPlatform> {
	let entropy = RootEntropy::new([0xAB; 16]);
	let subtree = entropy
		.derive_product_subtree_keypair(&ProductId::for_test("myapp.dot"))
		.unwrap();
	Arc::new(StubPlatform {
        resource_allocation_confirmed: true,
        // A grant skips confirmation, except for a call naming contacts.
        create_transaction_confirmed: true,
        sso_response_script: Some(sso_success_response_script(
            session,
            RemoteMessage {
                message_id: format!("wallet-{request_id}"),
                data: RemoteMessageData::V1(v1::RemoteMessage::ResourceAllocationResponse(
                    crate::host_internal::sso_messages::Response {
                        responding_to: request_id.to_string(),
                        payload: Ok(vec![
                            crate::host_internal::sso_messages::SsoAllocationOutcome::Allocated(
                                crate::host_internal::sso_messages::SsoAllocatedResource::AutoSigning {
                                    product_root_private_key: subtree.secret.to_bytes(),
                                    ring_vrf_domain_entropy:
                                        entropy
                                            .derive_ring_vrf_domain_entropy(&ProductId::for_test("myapp.dot"))
                                            .unwrap(),
                                },
                            ),
                        ]),
                    },
                )),
            },
        )),
        // Transactions target this chain, which has no metadata to serve.
        unreachable_genesis: Some([1; 32]),
        ..Default::default()
    })
}

pub fn request_auto_signing(host: &ProductRuntimeHost<RemoteAccountHolder>, request_id: &str) {
	futures::executor::block_on(ResourceAllocation::request(
		host,
		&CallContext::with_request_id(request_id.to_string()),
		HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest {
			resources: vec![v01::AllocatableResource::AutoSigning],
		}),
	))
	.expect("AutoSigning allocation succeeds");
}

fn auto_signing_vrf_request() -> HostAccountSignVrfRequest {
	HostAccountSignVrfRequest::V1(v01::HostAccountSignVrfRequest {
		account: account_id("myapp.dot", 0),
		transcript_label: b"ctx".to_vec(),
		items: vec![v01::VrfTranscriptItem { label: b"round".to_vec(), value: vec![7] }],
	})
}

/// A pairing host holding an AutoSigning capability, with its SSO script
/// already spent on the allocation: anything that relays from here fails, so a
/// call that succeeds was served locally.
fn granted_pairing_host() -> (Arc<StubPlatform>, ProductRuntimeHost<RemoteAccountHolder>) {
	let session = sso_session_info();
	let platform = auto_signing_test_platform(&session, "auto-1");
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session);
	request_auto_signing(&host, "auto-1");
	(platform, host)
}

/// The product account the capability in [`granted_pairing_host`] derives.
fn granted_keypair() -> schnorrkel::Keypair {
	RootEntropy::new([0xAB; 16])
		.derive_product_keypair(&ProductId::for_test("myapp.dot"), index_bytes(0))
		.unwrap()
}

#[test]
fn auto_signing_serves_sign_raw_locally_without_prompt_or_sso() {
	let (platform, host) = granted_pairing_host();

	let HostSignRawResponse::V1(response) = futures::executor::block_on(host.sign_raw(
		&CallContext::default(),
		HostSignRawRequest::V1(v01::HostSignRawRequest {
			account: account_id("myapp.dot", 0),
			payload: v01::RawPayload::Bytes { bytes: b"hello world".to_vec() },
		}),
	))
	.expect("the capability signs locally, with no signing host to relay to");

	assert!(
		platform
			.sign_raw_reviews
			.lock()
			.expect("raw signing review list mutex poisoned")
			.is_empty(),
		"the grant waives the prompt",
	);
	let signature =
		schnorrkel::Signature::from_bytes(&response.signature).expect("64-byte signature");
	let keypair = granted_keypair();
	assert!(
		keypair
			.public
			.verify_simple(b"substrate", b"<Bytes>hello world</Bytes>", &signature)
			.is_ok(),
		"the local signature is over the watermarked bytes, by the product account",
	);
}

/// The account a picked contact resolves to, and the handle a product holds
/// for them. Minted through the real picker so the handle is keyed the way a
/// product's would be.
fn picked_contact(host: &ProductRuntimeHost<RemoteAccountHolder>) -> v01::ContactHandle {
	let HostContactsPickResponse::V1(picked) = pick(host).expect("the picker opens");
	let v01::ContactPickOutcome::Picked { handle } = picked.outcome else {
		panic!("the user picked someone");
	};
	handle
}

/// A transfer-shaped call: call index, recipient, amount.
fn transfer_naming(recipient: &[u8; 32]) -> Vec<u8> {
	let mut call = vec![0x04, 0x00];
	call.extend_from_slice(recipient);
	call.extend_from_slice(&[0x07; 8]);
	call
}

#[test]
fn a_legacy_call_with_unresolved_handles_never_reaches_the_signer() {
	const ALICE: [u8; 32] = [0xA1; 32];
	let platform =
		Arc::new(StubPlatform { create_transaction_confirmed: true, ..StubPlatform::default() });
	let host = contacts_host(
		"myapp.dot",
		platform.clone(),
		Some(StubContactsPlatform::picking(ALICE)),
		true,
	);
	cache_manifest(&platform, "other-product.dot", r#"{"myapp":["context"]}"#, 0);
	let handle = picked_contact(&host);
	assert_ne!(handle.bytes, ALICE, "the handle is not the account");
	let call = transfer_naming(&handle.bytes);

	let result = futures::executor::block_on(host.create_transaction(
		&CallContext::default(),
		ProductAccountTxPayload::V1(v01::ProductAccountTxPayload {
			signer: account_id("other-product.dot", 0),
			genesis_hash: [1; 32],
			call_data: call.clone(),
			extensions: vec![],
			tx_ext_version: 0,
			contacts: vec![handle],
		}),
	));

	assert_eq!(result, Err(CallError::Denied));
	assert!(platform.create_transaction_reviews.lock().unwrap().is_empty());
}

/// A chain the host cannot connect to may never become reachable, so even a
/// v0.2 product gets `Unknown`, not `ChainUnavailable`.
#[test]
fn a_transaction_for_a_chain_the_host_cannot_connect_to_is_unknown() {
	let (_platform, host) = granted_pairing_host();
	let payload = v01::ProductAccountTxPayload {
		signer: account_id("myapp.dot", 0),
		// The chain the fixture serves no provider for.
		genesis_hash: [1; 32],
		call_data: vec![0x00, 0x00],
		extensions: vec![],
		tx_ext_version: 0,
		contacts: vec![],
	};
	let create = |request| {
		futures::executor::block_on(host.create_transaction(&CallContext::default(), request))
			.expect_err("the chain cannot be connected")
	};

	let v2 = create(ProductAccountTxPayload::V2(payload.clone()));
	let v1 = create(ProductAccountTxPayload::V1(payload));

	let CallError::Domain(HostCreateTransactionError::V2(
		v02::HostCreateTransactionError::Unknown { reason },
	)) = v2
	else {
		panic!("a chain the host cannot connect to is not retryable, got {v2:?}");
	};
	assert_eq!(
		v1,
		CallError::Domain(HostCreateTransactionError::V1(
			v01::HostCreateTransactionError::Unknown { reason }
		))
	);
}

/// `ChainUnavailable` must reach a v0.2 product as itself. The legacy-account
/// method stays on v0.1, so it reports the same failure as `Unknown`.
#[test]
fn a_node_that_cannot_be_asked_reaches_create_transaction_as_chain_unavailable() {
	use super::{legacy_transaction_call_error, transaction_call_error};
	use crate::runtime::authority::AuthorityError;

	let reason = "cannot select a metadata block".to_string();
	let chain_unavailable = || AuthorityError::ChainUnavailable { reason: reason.clone() };

	assert_eq!(
		(
			transaction_call_error(chain_unavailable()),
			legacy_transaction_call_error(chain_unavailable()),
		),
		(
			CallError::Domain(v02::HostCreateTransactionError::ChainUnavailable {
				reason: reason.clone()
			}),
			CallError::Domain(v01::HostCreateTransactionError::Unknown { reason: reason.clone() }),
		)
	);
}

#[test]
fn auto_signing_serves_sign_payload_locally_without_prompt() {
	let (platform, host) = granted_pairing_host();
	let payload = crate::test_support::sign_payload_data();
	let preimage = crate::host_internal::transaction::extrinsic_payload_preimage(&payload)
		.expect("preimage builds");

	let HostSignPayloadResponse::V1(response) = futures::executor::block_on(host.sign_payload(
		&CallContext::default(),
		HostSignPayloadRequest::V1(v01::HostSignPayloadRequest {
			account: account_id("myapp.dot", 0),
			payload,
		}),
	))
	.expect("the capability signs the payload locally");

	assert!(
		platform
			.sign_payload_reviews
			.lock()
			.expect("sign payload review list mutex poisoned")
			.is_empty(),
		"the grant waives the prompt",
	);
	// A `MultiSignature`: the sr25519 discriminant, then the raw signature.
	assert_eq!(response.signature.len(), 65);
	assert_eq!(response.signature[0], 1);
	let signature =
		schnorrkel::Signature::from_bytes(&response.signature[1..]).expect("64-byte signature");
	assert!(
		granted_keypair()
			.public
			.verify_simple(b"substrate", &preimage, &signature)
			.is_ok(),
		"the local signature is over the payload preimage, by the product account",
	);
}

#[test]
fn auto_signing_serves_a_product_statement_proof_on_a_pairing_host() {
	// The SSO raw-signing protocol cannot carry an exact, unwatermarked
	// payload, so without a capability this role answers `UnableToSign`. The
	// capability's own key is what makes the operation available at all;
	// neither role prompts for statement proofs either way.
	let (_platform, host) = granted_pairing_host();

	let response = futures::executor::block_on(StatementStore::create_proof(
		&host,
		&CallContext::default(),
		RemoteStatementStoreCreateProofRequest::V1(
			truapi::latest::RemoteStatementStoreCreateProofRequest {
				product_account_id: account_id("myapp.dot", 0),
				statement: statement(),
			},
		),
	))
	.expect("the capability signs the statement locally");

	let RemoteStatementStoreCreateProofResponse::V1(inner) = response;
	let truapi::latest::StatementProof::Sr25519 { signer, signature } = inner.proof else {
		panic!("expected an sr25519 statement proof");
	};
	let keypair = granted_keypair();
	assert_eq!(signer, keypair.public.to_bytes(), "the product account signed it",);
	let payload = crate::host_logic::statement_store::unsigned_statement_signing_payload(
		crate::host_logic::statement_store::statement_fields_from_v01(statement()).unwrap(),
	)
	.unwrap();
	let signature = schnorrkel::Signature::from_bytes(&signature).expect("64-byte signature");
	assert!(
		keypair.public.verify_simple(b"substrate", &payload, &signature).is_ok(),
		"the signature is over the statement's signing payload",
	);
}

#[test]
fn a_broken_auto_signing_slot_fails_sign_raw_rather_than_prompting() {
	// The lookup erases a capability it cannot trust as it rejects it, so
	// falling through to a prompt here would ask the user to approve a
	// signature the host has already refused to make. This is what the grant
	// query's `Result` return is for: a `bool` predicate would answer "no
	// grant" and raise the modal.
	let session = sso_session_info();
	let platform = auto_signing_test_platform(&session, "auto-broken");
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	request_auto_signing(&host, "auto-broken");

	let expected_subtree = test_product_subtree("myapp.dot");
	let storage_key = core_storage_test_key(CoreStorageKey::AutoSigningKeys);
	{
		let mut storage = platform.local_storage.lock().expect("local storage mutex poisoned");
		let blob = storage.get_mut(&storage_key).expect("scoped AutoSigning capability persisted");
		let expected_offset = blob
			.windows(expected_subtree.len())
			.position(|window| window == expected_subtree)
			.expect("persisted expected subtree is present");
		blob[expected_offset] ^= 0x01;
	}

	let restored =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&restored, session);
	let error = futures::executor::block_on(restored.sign_raw(
		&CallContext::default(),
		HostSignRawRequest::V1(v01::HostSignRawRequest {
			account: account_id("myapp.dot", 0),
			payload: v01::RawPayload::Bytes { bytes: b"hello world".to_vec() },
		}),
	))
	.unwrap_err();

	std::assert_matches!(
		&error,
		CallError::Domain(HostSignRawError::V1(v01::HostSignPayloadError::Unknown {
			reason
		})) if reason == "AutoSigning capability is not for the current product subtree",
		"the broken capability is reported, not silently downgraded: {error:?}",
	);
	assert!(
		platform
			.sign_raw_reviews
			.lock()
			.expect("raw signing review list mutex poisoned")
			.is_empty(),
		"no prompt is raised for a capability the host just erased",
	);
}

/// The deprecated API's signatures are not domain-separated from transaction
/// signatures, so the kept key never makes one. The paired host does not ask
/// for the product's own account, and the phone reviews the request.
#[test]
fn an_unwatermarked_sign_raw_under_a_grant_goes_to_the_phone() {
	let (platform, host) = granted_pairing_host();
	let cx = CallContext::default();

	#[allow(deprecated)]
	let call = host.sign_raw_unwatermarked_deprecated(
		&cx,
		HostSignRawRequest::V1(v01::HostSignRawRequest {
			account: account_id("myapp.dot", 0),
			payload: v01::RawPayload::Bytes { bytes: b"hello world".to_vec() },
		}),
	);

	assert!(call.now_or_never().is_none(), "the kept key does not sign it");
	assert_eq!(platform.sign_raw_reviews.lock().unwrap().len(), 0);
}

#[test]
fn auto_signing_allocation_persists_and_serves_vrf_without_sso() {
	let session = sso_session_info();
	let entropy = RootEntropy::new([0xAB; 16]);
	let subtree = entropy
		.derive_product_subtree_keypair(&ProductId::for_test("myapp.dot"))
		.unwrap();
	let product_root_private_key = subtree.secret.to_bytes();
	let platform = Arc::new(StubPlatform {
        resource_allocation_confirmed: true,
        sso_response_script: Some(sso_success_response_script(
            &session,
            RemoteMessage {
                message_id: "wallet-auto-1".to_string(),
                data: RemoteMessageData::V1(v1::RemoteMessage::ResourceAllocationResponse(
                    crate::host_internal::sso_messages::Response {
                        responding_to: "auto-1".to_string(),
                        payload: Ok(vec![
                            crate::host_internal::sso_messages::SsoAllocationOutcome::Allocated(
                                crate::host_internal::sso_messages::SsoAllocatedResource::AutoSigning {
                                    product_root_private_key,
                                    ring_vrf_domain_entropy:
                                        entropy
                                            .derive_ring_vrf_domain_entropy(&ProductId::for_test("myapp.dot"))
                                            .unwrap(),
                                },
                            ),
                        ]),
                    },
                )),
            },
        )),
        ..Default::default()
    });
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	let allocation =
		HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest {
			resources: vec![v01::AllocatableResource::AutoSigning],
		});
	futures::executor::block_on(ResourceAllocation::request(
		&host,
		&CallContext::with_request_id("auto-1".to_string()),
		allocation,
	))
	.expect("AutoSigning allocation succeeds");

	let restored =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	restored.test_session_state().set_session(session);
	let request = v01::HostAccountSignVrfRequest {
		account: account_id("myapp.dot", 0),
		transcript_label: b"ctx".to_vec(),
		items: vec![v01::VrfTranscriptItem { label: b"round".to_vec(), value: vec![7] }],
	};
	let response = futures::executor::block_on(
		restored.sign_vrf(&CallContext::default(), HostAccountSignVrfRequest::V1(request)),
	)
	.expect("persisted AutoSigning key signs locally");
	let HostAccountSignVrfResponse::V1(signature) = response;
	assert!(
		platform
			.sign_vrf_reviews
			.lock()
			.expect("VRF signing review list mutex poisoned")
			.is_empty()
	);

	let keypair = entropy
		.derive_product_keypair(&ProductId::for_test("myapp.dot"), index_bytes(0))
		.unwrap();
	let mut transcript = merlin::Transcript::new(b"ctx");
	transcript.append_message(b"round", &[7]);
	let pre_output = schnorrkel::vrf::VRFPreOut::from_bytes(&signature.pre_output).unwrap();
	let proof = schnorrkel::vrf::VRFProof::from_bytes(&signature.proof).unwrap();
	keypair
		.public
		.vrf_verify(transcript, &pre_output, &proof)
		.expect("local AutoSigning VRF verifies");
}

#[test]
fn ring_vrf_sign_reports_not_connected_before_foreign_key_policy() {
	let host = ProductRuntimeHost::new(
		Arc::new(StubPlatform::default()),
		runtime_config("myapp.dot"),
		Spawner::for_test(),
	);
	let request = HostAccountRingVrfSignRequest::V1(v01::HostAccountRingVrfSignRequest {
		key_handle: account_id("other.dot", 0),
		message: b"not connected".to_vec(),
	});

	let error = futures::executor::block_on(host.ring_vrf_sign(&CallContext::default(), request))
		.unwrap_err();

	std::assert_matches!(
		error,
		CallError::Domain(HostAccountRingVrfSignError::V1(
			v01::HostAccountRingVrfSignError::NotConnected
		))
	);
}

#[test]
fn auto_signing_rejects_persisted_key_for_unexpected_product_subtree() {
	let session = sso_session_info();
	let platform = auto_signing_test_platform(&session, "auto-tamper");
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session.clone());
	request_auto_signing(&host, "auto-tamper");

	let expected_subtree = test_product_subtree("myapp.dot");
	let storage_key = core_storage_test_key(CoreStorageKey::AutoSigningKeys);
	{
		let mut storage = platform.local_storage.lock().expect("local storage mutex poisoned");
		let blob = storage.get_mut(&storage_key).expect("scoped AutoSigning capability persisted");
		let expected_offset = blob
			.windows(expected_subtree.len())
			.position(|window| window == expected_subtree)
			.expect("persisted expected subtree is present");
		blob[expected_offset] ^= 0x01;
	}

	let restored =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&restored, session);
	let err = futures::executor::block_on(
		restored.sign_vrf(&CallContext::default(), auto_signing_vrf_request()),
	)
	.unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(HostAccountSignVrfError::V1(
			v01::HostAccountSignVrfError::Unknown { reason }
		)) if reason == "AutoSigning capability is not for the current product subtree"
	);
	assert!(
		!platform
			.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.contains_key(&storage_key)
	);
}

#[test]
fn auto_signing_rejects_and_erases_legacy_unscoped_secret() {
	let session = sso_session_info();
	let subtree = RootEntropy::new([0xAB; 16])
		.derive_product_subtree_keypair(&ProductId::for_test("myapp.dot"))
		.unwrap();
	let platform = Arc::new(StubPlatform::default());
	let legacy_key =
		CoreStorageKey::AutoSigningKey { product_id: ProductId::for_test("myapp.dot") };
	platform
		.local_storage
		.lock()
		.expect("local storage mutex poisoned")
		.insert(core_storage_test_key(legacy_key.clone()), subtree.secret.to_bytes().to_vec());
	let host =
		ProductRuntimeHost::new(platform.clone(), runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, session);

	let err = futures::executor::block_on(
		host.sign_vrf(&CallContext::default(), auto_signing_vrf_request()),
	)
	.unwrap_err();

	std::assert_matches!(
		err,
		CallError::Domain(HostAccountSignVrfError::V1(
			v01::HostAccountSignVrfError::Unknown { reason }
		)) if reason == "legacy unscoped AutoSigning capability was rejected"
	);
	assert!(
		!platform
			.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.contains_key(&core_storage_test_key(legacy_key))
	);
}

#[test]
fn external_session_activation_is_memory_only_and_rejects_trailing_bytes() {
	let platform = Arc::new(StubPlatform::default());
	let (host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());
	let session = sso_session_info();
	let blob = crate::host_logic::session::encode_persisted_session(&session);

	futures::executor::block_on(pairing_host.session().activate_external_session(&blob))
		.expect("valid external session activates");

	assert_eq!(host.test_session_state().current(), Some(session.clone()));
	assert!(
		platform
			.session_writes
			.lock()
			.expect("session write list mutex poisoned")
			.is_empty(),
		"external activation must not copy the blob into core storage"
	);

	let invalid =
		futures::executor::block_on(pairing_host.session().activate_external_session(&[0xff]))
			.expect_err("invalid bytes are rejected");
	assert!(invalid.starts_with("invalid session blob:"));

	let mut trailing = blob;
	trailing.push(0);
	let error =
		futures::executor::block_on(pairing_host.session().activate_external_session(&trailing))
			.expect_err("trailing bytes are rejected");
	assert_eq!(error, "invalid session blob: trailing bytes");
	assert_eq!(
		host.test_session_state().current(),
		Some(session),
		"invalid replacement preserves the active external session"
	);
}

#[test]
fn external_session_activation_reports_its_outcome_when_the_blob_is_corrupt() {
	let platform = Arc::new(StubPlatform::default());
	let (_host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());

	futures::executor::block_on(pairing_host.session().activate_external_session(&[0xff]))
		.expect_err("invalid bytes are rejected");

	// The decode fails before any transition can run, so without an
	// explicit announcement a host that holds its own session and boots on
	// a corrupt blob would hear nothing at all.
	assert_eq!(
		*platform.auth_states.lock().expect("auth state list mutex poisoned"),
		vec![AuthState::Disconnected],
		"an activation that failed must still tell the host where it stands"
	);
}

#[test]
fn resetting_session_state_reports_its_outcome_when_nothing_was_active() {
	let platform = Arc::new(StubPlatform::default());
	let (_host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());

	futures::executor::block_on(pairing_host.session().reset_session_state());

	// Clearing an already-signed-out state changes nothing, so without an
	// explicit announcement this is the silent case a host cannot tell
	// apart from having had no answer yet.
	assert_eq!(
		*platform.auth_states.lock().expect("auth state list mutex poisoned"),
		vec![AuthState::Disconnected],
		"a reset must still tell the host where it stands"
	);
}

/// Ending the paired session reaches the host that keeps its grants, which
/// forgets what was allowed once, as a wallet change does on a signing host.
#[test]
fn a_paired_disconnect_forgets_allow_once() {
	let platform = Arc::new(StubPlatform {
		permission_confirmation_decisions: Mutex::new(
			[
				crate::platform::PermissionDecision::AllowOnce,
				crate::platform::PermissionDecision::Deny,
			]
			.into(),
		),
		..Default::default()
	});
	let (host, pairing) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());
	let sso = pairing.session().clone();
	let get_other_account = || {
		let session = sso_session_info();
		install_pairing_session(&host, session.clone());
		cache_test_product_subtree(&host, &session, "other.dot");
		let request = HostAccountGetRequest::V1(v01::HostAccountGetRequest {
			product_account_id: account_id("other.dot", 0),
		});
		futures::executor::block_on(host.get_account(&CallContext::default(), request)).is_ok()
	};
	let first = get_other_account();

	futures::executor::block_on(HostSession::disconnect(sso.as_ref()));
	let after_disconnect = get_other_account();

	assert_eq!(
		(first, after_disconnect, platform.account_access_reviews.lock().unwrap().len()),
		(true, false, 2),
	);
}

#[test]
fn external_session_activation_replaces_and_fences_the_previous_session() {
	let (host, pairing_host) = ProductRuntimeHost::new_compat_with_pairing(
		Arc::new(StubPlatform::default()),
		Spawner::for_test(),
	);
	let first = sso_session_info();
	let mut replacement = first.clone();
	replacement.public_key = [0x44; 32];
	replacement.identity_account_id = Some([0x55; 32]);
	replacement.sso.as_mut().expect("fixture has SSO").identity_account_id = [0x55; 32];

	futures::executor::block_on(
		pairing_host.session().activate_external_session(
			&crate::host_logic::session::encode_persisted_session(&first),
		),
	)
	.expect("first external session activates");
	futures::executor::block_on(pairing_host.session().activate_external_session(
		&crate::host_logic::session::encode_persisted_session(&replacement),
	))
	.expect("replacement external session activates");

	assert_eq!(host.test_session_state().current(), Some(replacement));
}

#[test]
fn stored_session_activation_resolves_after_connected_installation() {
	let stored = sso_session_info();
	let platform = Arc::new(StubPlatform {
		session_blob: Some(encode_persisted_session(&stored)),
		..Default::default()
	});
	let (host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());

	futures::executor::block_on(pairing_host.session().activate_stored_session())
		.expect("valid stored session activates");

	assert_eq!(host.test_session_state().current(), Some(stored.clone()));
	assert_eq!(
		*platform.auth_states.lock().expect("auth state list mutex poisoned"),
		vec![AuthState::Connected(Box::new(SsoRequestService::session_ui_info(&stored)))]
	);
}

#[test]
fn stored_session_activation_rejects_invalid_blob_and_disconnects() {
	let session_clears = Arc::new(Mutex::new(0));
	let platform = Arc::new(StubPlatform {
		session_blob: Some(vec![0xff]),
		session_clears: session_clears.clone(),
		..Default::default()
	});
	let (host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform, Spawner::for_test());
	install_pairing_session(&host, sso_session_info());

	let error = futures::executor::block_on(pairing_host.session().activate_stored_session())
		.expect_err("invalid stored session is rejected");

	assert!(error.starts_with("invalid stored auth session:"));
	assert!(host.test_session_state().current().is_none());
	assert_eq!(*session_clears.lock().expect("session clear counter mutex poisoned"), 1);
}

/// An untagged blob restores, and the lookup that follows rewrites the slot in
/// the written form, so a host upgrades its stored session by activating once
/// rather than by pairing again. `SessionInfo::encode` is the untagged
/// eight-field layout; the canary in `host_logic::session` is what keeps that
/// true.
#[test]
fn an_untagged_stored_session_restores_and_is_rewritten_once_its_usernames_are_read() {
	let stored = SessionInfo {
		identity_account_id: Some(DOTNS_NAMED_ACCOUNT),
		lite_username: None,
		full_username: None,
		..sso_session_info()
	};
	let untagged = stored.encode();
	assert_ne!(
		untagged,
		encode_persisted_session(&stored),
		"the fixture must not already be in the written form, or this proves nothing"
	);
	let platform = Arc::new(StubPlatform {
		session_blob: Some(untagged),
		rpc_responder: Some(dotns_usernames_responder()),
		..Default::default()
	});
	let (host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());

	futures::executor::block_on(pairing_host.session().activate_stored_session())
		.expect("an untagged stored session activates");

	let named = SessionInfo {
		lite_username: Some("alice.01".to_string()),
		full_username: Some("myproject".to_string()),
		..stored
	};
	let written = encode_persisted_session(&named);
	let rewritten = || {
		let writes = platform.session_writes.lock().expect("session write list mutex poisoned");
		writes.last() == Some(&written)
	};
	wait_until(
		rewritten,
		"the slot still holds the untagged blob, so it is re-read on every start",
	);
	assert_eq!(host.test_session_state().current(), Some(named));
}

#[test]
fn disconnect_submits_disconnected_message_best_effort() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	let session = sso_session_info();
	install_pairing_session(&host, session.clone());

	futures::executor::block_on(host.disconnect());

	assert!(host.test_session_state().current().is_none());
	assert_eq!(*platform.session_clears.lock().expect("session clear counter mutex poisoned"), 1);
	let message = submitted_remote_message(&platform, &session);
	assert_eq!(message.message_id.len(), 8, "opaque nanoid message id");
	std::assert_matches!(message.data, RemoteMessageData::V1(v1::RemoteMessage::Disconnected));
}

#[test]
fn pairing_logout_clears_session_and_bootstrap_identity() {
	let platform = Arc::new(StubPlatform::default());
	let (host, pairing_host) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	{
		let mut storage = platform.local_storage.lock().expect("local storage mutex poisoned");
		storage.insert(core_storage_test_key(CoreStorageKey::PairingDeviceIdentity), vec![1, 2, 3]);
		storage.insert(
			core_storage_test_key(CoreStorageKey::LastProcessedPairingStatement),
			vec![4, 5, 6],
		);
	}

	futures::executor::block_on(pairing_host.logout_and_reset_pairing()).unwrap();

	assert!(host.test_session_state().current().is_none());
	let storage = platform.local_storage.lock().expect("local storage mutex poisoned");
	assert!(!storage.contains_key(&core_storage_test_key(CoreStorageKey::PairingDeviceIdentity)));
	assert!(
		!storage
			.contains_key(&core_storage_test_key(CoreStorageKey::LastProcessedPairingStatement))
	);
}

#[test]
fn disconnect_clears_session_store_and_broadcasts_disconnected() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	platform
		.local_storage
		.lock()
		.expect("local storage mutex poisoned")
		.insert(core_storage_test_key(CoreStorageKey::PairingDeviceIdentity), vec![1, 2, 3]);
	let mut statuses = host.test_session_state().subscribe();
	assert_eq!(
		futures::executor::block_on(statuses.next()).unwrap(),
		HostAccountConnectionStatusSubscribeItem::V1(
			v01::HostAccountConnectionStatusSubscribeItem::Connected
		)
	);

	futures::executor::block_on(host.disconnect());

	assert!(host.test_session_state().current().is_none());
	assert_eq!(*platform.session_clears.lock().expect("session clear counter mutex poisoned"), 1);
	assert!(
		platform
			.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.contains_key(&core_storage_test_key(CoreStorageKey::PairingDeviceIdentity)),
		"logout may leave the old pairing identity in storage; the next login rotates it before presenting QR"
	);
	assert_eq!(
		futures::executor::block_on(statuses.next()).unwrap(),
		HostAccountConnectionStatusSubscribeItem::V1(
			v01::HostAccountConnectionStatusSubscribeItem::Disconnected
		)
	);
	// `set_session` bypasses the auth state cell, so the cell never left
	// `Disconnected` and the logout emits nothing new. Only a session
	// activation announces an unchanged state.
	assert!(platform.auth_states.lock().expect("auth state list mutex poisoned").is_empty());
}

#[test]
fn disconnect_tolerates_repeated_logout_when_already_disconnected() {
	let platform = Arc::new(StubPlatform::default());
	let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());

	futures::executor::block_on(host.disconnect());
	futures::executor::block_on(host.disconnect());

	assert!(host.test_session_state().current().is_none());
	assert_eq!(*platform.session_clears.lock().expect("session clear counter mutex poisoned"), 2);
	assert!(platform.sent_rpc.lock().unwrap().is_empty());
}

#[test]
fn permissions_grants_and_caches() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let request = HostDevicePermissionRequest::V1(v01::HostDevicePermissionRequest::Camera);
	let response =
		futures::executor::block_on(host.request_device_permission(&cx, request)).unwrap();
	let HostDevicePermissionResponse::V1(inner) = response;
	assert!(inner.granted);
}

#[test]
fn feature_supported_encodes_response_to_known_bytes() {
	let host = ProductRuntimeHost::new_compat(stub_platform(), Spawner::for_test());
	let cx = CallContext::default();
	let request = HostFeatureSupportedRequest::V1(v01::HostFeatureSupportedRequest::Chain {
		genesis_hash: vec![0u8; 32],
	});
	let response = futures::executor::block_on(host.feature_supported(&cx, request)).unwrap();
	// [V1 variant=0][supported=1]
	assert_eq!(response.encode(), vec![0x00, 0x01]);
}

mod nft_purse;
mod product_call;
mod signing;

/// A pairing host's `HostAccounts` holds a grantee's proof context to the same
/// rule as a signing host: a third product's context needs that product's own
/// `context` grant.
///
/// Driven at the pairing host's `HostAccounts`. The admitted case is
/// asserted as "not refused by the gate", since the stub has no AutoSigning key
/// or ring to finish the proof with; what it pins is that the context guard
/// let it through.
#[test]
fn the_pairing_authority_admits_a_context_only_its_product_granted() {
	let prove_in = |context_grants: &str| {
		let (host_config, product) = runtime_config("dim2next.dot");
		let platform = stub_platform();
		cache_manifest(&platform, "peopl.dot", r#"{"dim2next":["context"]}"#, 0);
		cache_manifest(&platform, "dim2.dot", context_grants, 0);
		let platform: Arc<dyn Platform> = platform;
		let services = RuntimeServices::new(
			platform.clone(),
			host_config.host.host_info.clone(),
			host_config.stack.clone(),
			Spawner::for_test(),
		);
		let pairing_host = PairingHost::new(services.clone(), host_config);
		let adapters = crate::host_core::ConnectionAdapters::from_services(&services);
		let host = ProductRuntimeHost::from_services(
			services,
			adapters,
			pairing_host.accounts().clone(),
			pairing_host.session().clone(),
			product,
		);
		install_pairing_session(&host, session_info());
		let session = pairing_host
			.accounts()
			.current_session()
			.expect("the pairing host has an active session");
		let mut cx = CallContext::default();
		cx.set_timeout(Duration::from_millis(200));
		futures::executor::block_on(pairing_host.accounts().create_proof(
			&session,
			&cx,
			&ProductContext::new(ProductId::for_test("dim2next.dot")),
			served(v01::HostAccountCreateProofRequest {
				key_handle: v01::ProductAccountId {
					dot_ns_identifier: ProductId::for_test("peopl.dot"),
					derivation_index: v01::DerivationIndex::Index(0),
				},
				context: v01::ProductProofContext {
					product_id: ProductId::for_test("dim2.dot"),
					suffix: v01::DerivationIndex::Index(0),
				},
				ring_location: ring_location_fixture(),
				message: b"prove me".to_vec(),
			}),
		))
	};

	assert_ne!(
		prove_in(r#"{"dim2next":["context"]}"#).err(),
		Some(RingVrfError::NotAllowlisted),
		"the context product's grant admits its context"
	);
	assert_eq!(
		prove_in(r#"{"other":["context"]}"#).err(),
		Some(RingVrfError::NotAllowlisted),
		"a grant to another product admits nothing"
	);
}

/// The grant lookup obeys the caller's deadline.
///
/// It can reach dotNS on the Asset Hub, which is several sequential chain
/// operations each bounded only by `OPERATION_TIMEOUT` (10s). Run before
/// `remote_authority_call` that cost sat outside the caller's deadline and
/// ignored a cancel, so a product asking for a short timeout could wait far
/// longer with no way to stop it. This pins that it now returns on the deadline:
/// the stub answers no RPC, so an unscoped lookup would stall for the full
/// operation timeout instead.
#[test]
fn a_grant_lookup_obeys_the_callers_deadline() {
	let (host_config, product) = runtime_config("dim2.dot");
	let (host, _pairing_host) = ProductRuntimeHost::new_pairing_for_tests(
		stub_platform(),
		host_config,
		product,
		Spawner::for_test(),
	);
	install_pairing_session(&host, session_info());

	let mut cx = CallContext::default();
	cx.set_timeout(Duration::from_millis(1));
	let started = std::time::Instant::now();
	let result = futures::executor::block_on(
		host.create_account_proof(&cx, create_proof_request("peopl.dot")),
	);
	let elapsed = started.elapsed();

	// The uniform refusal, not a transport error carrying a reason. Left to
	// `remote_authority_call`, a deadline that expires during the lookup answers
	// `Unknown { reason }` while an already-cached target that grants nothing
	// answers `NotAllowlisted` at once, so the error tag alone would tell a
	// caller which targets this device has resolved before, which is the
	// enumeration the denial read was moved after the manifest to prevent.
	std::assert_matches!(
		result.as_ref().err(),
		Some(CallError::Domain(HostAccountCreateProofError::V1(
			v01::HostAccountCreateProofError::NotAllowlisted
		))),
		"a lookup that runs out of time must answer the uniform refusal, got {:?}",
		result.as_ref().err()
	);
	assert!(
		elapsed < Duration::from_secs(5),
		"the grant lookup must be bounded by the caller's deadline, not by the \
         dotNS operation timeout; took {elapsed:?}"
	);
}

/// A proof or signature the host accounts refuse reaches the host log.
///
/// A local product call meets the manifest check there first, and a call it
/// refuses never reaches the account holder, so the holder cannot be the one
/// to say why.
#[test]
fn a_manifest_refusal_tells_the_host_what_it_judged_by() {
	let platform = Arc::new(StubPlatform {
		chain_connect_error: Some("fixture serves no chain"),
		..StubPlatform::default()
	});
	let host = dim2_with_a_pairing_session(platform);
	let cx = CallContext::default();
	let mut refusals = None;
	let lines = crate::logging::testing::host_sink_lines(|| {
		refusals = Some((
			futures::executor::block_on(
				host.create_account_proof(&cx, create_proof_request("peopl.dot")),
			)
			.err(),
			futures::executor::block_on(
				host.ring_vrf_sign(&cx, ring_vrf_sign_request("peopl.dot")),
			)
			.err(),
		));
	});
	let reason = r#"Asset Hub connection: legacy_connection: remote_chain_connect: Host { reason: "fixture serves no chain" }"#;
	let lookup_failed = format!(
		"truapi.tracing.warn truapi::runtime::product_manifest: root manifest lookup failed \
		 {{target=peopl.dot, reason={reason}}}"
	);
	let lookup_unopened = format!(
		"truapi.tracing.warn truapi::dotns: the dotNS lookup could not open at a best Asset Hub \
		 block; every grant behind it is refused {{reason={reason}}}"
	);
	let refusal =
		manifest_refusal_line("manifest unavailable", &format!("dotNS lookup failed: {reason}"));
	assert_eq!(
		(refusals, lines),
		(
			Some((
				Some(CallError::Domain(HostAccountCreateProofError::V1(
					v01::HostAccountCreateProofError::NotAllowlisted
				))),
				Some(CallError::Domain(HostAccountRingVrfSignError::V1(
					v01::HostAccountRingVrfSignError::NotAllowlisted
				))),
			)),
			vec![
				lookup_unopened.clone(),
				lookup_failed.clone(),
				refusal.clone(),
				lookup_unopened,
				lookup_failed,
				refusal
			],
		)
	);
}

/// A manifest lookup cut short by the deadline of the call is a refusal the
/// host hears about. One the product withdrew is not, since nobody waits for
/// its answer.
#[test]
fn a_manifest_lookup_past_its_deadline_tells_the_host_it_timed_out() {
	let proof_and_signature_lines = |cx: CallContext| {
		let platform =
			Arc::new(StubPlatform { chain_connect_pending: true, ..StubPlatform::default() });
		let host = dim2_with_a_pairing_session(platform);
		crate::logging::testing::host_sink_lines(|| {
			let _ = futures::executor::block_on(
				host.create_account_proof(&cx, create_proof_request("peopl.dot")),
			);
			let _ = futures::executor::block_on(
				host.ring_vrf_sign(&cx, ring_vrf_sign_request("peopl.dot")),
			);
		})
	};
	let mut timed_out = CallContext::default();
	timed_out.set_timeout(Duration::from_millis(10));
	let withdrawn = CallContext::default();
	withdrawn.cancel().cancel();
	let gave_up = "truapi.tracing.warn truapi::runtime::product_manifest: manifest resolution \
	               gave up {ceiling_secs=0}"
		.to_string();
	let refusal = manifest_refusal_line("manifest unavailable", "dotNS lookup timed out");
	assert_eq!(
		(proof_and_signature_lines(timed_out), proof_and_signature_lines(withdrawn)),
		(vec![gave_up.clone(), refusal.clone(), gave_up, refusal], Vec::new())
	);
}

/// A call the key check admits and the context check refuses is warned once.
#[test]
fn a_refusal_past_the_key_check_is_warned_once() {
	let platform = stub_platform();
	cache_manifest(&platform, "peopl.dot", r#"{"dim2":["context"]}"#, 0);
	let host = dim2_with_a_pairing_session(platform);
	let HostAccountCreateProofRequest::V1(mut request) = create_proof_request("peopl.dot");
	request.context.product_id = ProductId::for_test("localhost:3000");
	let lines = crate::logging::testing::host_sink_lines(|| {
		let _ = futures::executor::block_on(host.create_account_proof(
			&CallContext::default(),
			HostAccountCreateProofRequest::V1(request),
		));
	});
	assert_eq!(
		lines,
		vec![
			"truapi.tracing.warn truapi::runtime::product_manifest: ring-VRF access refused \
			 {because=context on another network, entry=dim2, caller=dim2.dot, \
			 owner=peopl.dot, context=localhost:3000, scopes=None}"
		]
	);
}

/// `dim2.dot` with a live pairing session.
fn dim2_with_a_pairing_session(
	platform: Arc<StubPlatform>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, product) = runtime_config("dim2.dot");
	let services = RuntimeServices::new(
		platform,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());
	host
}

/// Ring-VRF signature request with the key of `product_id`.
fn ring_vrf_sign_request(product_id: &str) -> HostAccountRingVrfSignRequest {
	HostAccountRingVrfSignRequest::V1(v01::HostAccountRingVrfSignRequest {
		key_handle: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test(product_id),
			derivation_index: v01::DerivationIndex::Index(0),
		},
		message: b"sign me".to_vec(),
	})
}

/// The host log line of the host accounts of `dim2.dot` refusing the key of
/// `peopl.dot` with no manifest read.
fn manifest_refusal_line(because: &str, source: &str) -> String {
	format!(
		"truapi.tracing.warn truapi::runtime::product_manifest: ring-VRF access refused \
		 {{because={because}, entry=dim2, caller=dim2.dot, owner=peopl.dot, source={source}, \
		 scopes=None}}"
	)
}

/// Subnames of one product share one cached manifest, because they are one
/// dotNS node holding one document.
///
/// The cache used to be keyed by the full product id while the document is
/// resolved by the bare label, so `app.peopl.dot` and `worker.peopl.dot` each
/// drove a fresh chain resolution and a fresh durable write for a document the
/// host already held, with nothing bounding how many spellings a caller could
/// name. On the pairing wire that id comes from the peer.
#[test]
fn subnames_of_one_product_share_one_cached_manifest() {
	let platform = stub_platform();
	cache_manifest(&platform, "peopl.dot", r#"{"unknown":["storage"]}"#, 0);
	seed_owner_value(&platform, "peopl.dot");
	let host = ProductRuntimeHost::new_compat(platform, Spawner::for_test());

	// Seeded once under `peopl.dot`; every executable beneath it reads it.
	for spelling in ["peopl.dot", "app.peopl.dot", "worker.peopl.dot"] {
		assert!(
			read_storage(&host, Some(spelling), "k").is_ok(),
			"{spelling} must resolve the one manifest cached for its product"
		);
	}
}

/// A cancellation the host raised itself must never reach the wire as
/// `CallError::Cancelled`.
///
/// That variant is appended last in `CallError`, so a product built before it
/// existed cannot decode it. It is reserved for a call the peer withdrew with
/// a `Cancel` frame, because a peer that never sends one never has to decode
/// the answer. An internal timeout is not that: it has always reported through
/// the method's own error type and has to keep doing so.
///
/// Every mapper that turns an [`AuthorityError`] into a `CallError` is checked
/// here, because the tempting simplification is to map `Cancelled` to the new
/// variant in one of them and leave the rest alone.
#[test]
fn an_internal_cancellation_never_becomes_the_cancelled_variant() {
	use super::{
		account_get_authority_error, legacy_transaction_call_error, signing_call_error,
		transaction_call_error, vrf_call_error,
	};
	use crate::runtime::authority::{AuthorityCancelError, AuthorityError};
	use truapi::CancellationReason;

	fn assert_domain<E: core::fmt::Debug>(mapper: &str, reason: &str, err: CallError<E>) {
		std::assert_matches!(
			err,
			CallError::Domain(_),
			"{mapper} must report an internal cancellation ({reason}) through its own \
             domain error, got {err:?}"
		);
	}

	let reasons = [
		("explicit", CancellationReason::Cancelled),
		("timeout", CancellationReason::TimedOut { timeout: core::time::Duration::from_secs(30) }),
	];

	for (reason_name, reason) in reasons {
		let cancelled =
			|| AuthorityError::Cancelled(AuthorityCancelError::new("p:1", reason.clone()));

		assert_domain("vrf_call_error", reason_name, vrf_call_error(cancelled()));
		assert_domain(
			"account_get_authority_error",
			reason_name,
			account_get_authority_error(cancelled()),
		);
		assert_domain("signing_call_error", reason_name, signing_call_error(cancelled()));
		assert_domain("transaction_call_error", reason_name, transaction_call_error(cancelled()));
		assert_domain(
			"legacy_transaction_call_error",
			reason_name,
			legacy_transaction_call_error(cancelled()),
		);
	}
}

/// A scanner whose answer is fixed, recording each product and request it is
/// asked for. A parked one never answers, standing in for a user who has not
/// scanned yet, and records when the core stops waiting on it.
struct StubScannerPlatform {
	answer: HostScan,
	park: bool,
	asked: Mutex<Vec<(String, truapi::latest::HostScannerScanRequest)>>,
	abandoned: Arc<AtomicBool>,
}

impl StubScannerPlatform {
	fn answering(answer: HostScan) -> Arc<Self> {
		Arc::new(Self {
			answer,
			park: false,
			asked: Mutex::new(Vec::new()),
			abandoned: Arc::default(),
		})
	}

	fn parked() -> Arc<Self> {
		let mut stub = Arc::into_inner(Self::answering(HostScan::Dismissed)).unwrap();
		stub.park = true;
		Arc::new(stub)
	}

	fn asked(&self) -> Vec<(String, truapi::latest::HostScannerScanRequest)> {
		self.asked.lock().unwrap().clone()
	}
}

/// Sets its flag when dropped, which is how a parked scan sees the core stop
/// waiting.
struct SetOnDrop(Arc<AtomicBool>);

impl Drop for SetOnDrop {
	fn drop(&mut self) {
		self.0.store(true, Ordering::SeqCst);
	}
}

#[async_trait::async_trait]
impl crate::platform::ScannerPlatform for StubScannerPlatform {
	async fn scan_code(
		&self,
		product: &crate::platform::ProductContext,
		request: &truapi::latest::HostScannerScanRequest,
	) -> Result<HostScan, truapi::latest::GenericError> {
		self.asked
			.lock()
			.unwrap()
			.push((product.product_id.to_string(), request.clone()));
		if self.park {
			let _abandoned = SetOnDrop(self.abandoned.clone());
			core::future::pending::<()>().await;
		}
		Ok(self.answer.clone())
	}
}

/// A runtime for `greenmarket.dot` with no session, and `scanner` installed
/// when given.
fn scanner_host(
	scanner: Option<Arc<StubScannerPlatform>>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	scanner_host_for(ExecutableKind::App, scanner)
}

/// [`scanner_host`] for an execution of `kind`.
fn scanner_host_for(
	kind: ExecutableKind,
	scanner: Option<Arc<StubScannerPlatform>>,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, mut product) = runtime_config("greenmarket.dot");
	product.execution_kind = kind;
	let services = RuntimeServices::new(
		stub_platform() as Arc<dyn Platform>,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	if let Some(scanner) = scanner {
		services.install_scanner_platform(scanner);
	}
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	)
}

fn receipt_request() -> truapi::latest::HostScannerScanRequest {
	truapi::latest::HostScannerScanRequest {
		formats: vec![v01::CodeFormat::Qr],
		prefix: Some("https://greenmarket.example/r/".into()),
		hint: Some("Point at the receipt's QR code".into()),
	}
}

fn unwrap_scan(
	result: Result<HostScannerScanResponse, CallError<HostScannerScanError>>,
) -> Result<v01::ScanOutcome, CallError<v01::HostScannerScanError>> {
	match result {
		Ok(HostScannerScanResponse::V1(response)) => Ok(response.outcome),
		Err(CallError::Domain(HostScannerScanError::V1(error))) => Err(CallError::Domain(error)),
		Err(CallError::Unsupported) => Err(CallError::Unsupported),
		Err(other) => panic!("unexpected scanner error: {other:?}"),
	}
}

fn scan(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<v01::ScanOutcome, CallError<v01::HostScannerScanError>> {
	unwrap_scan(futures::executor::block_on(Scanner::scan(
		host,
		&CallContext::default(),
		HostScannerScanRequest::V1(receipt_request()),
	)))
}

/// The user tapping a button on the product's card face.
fn card_tap() -> truapi::versioned::renderer::HostRendererActionSubscribeItem {
	truapi::versioned::renderer::HostRendererActionSubscribeItem::V1(
		v01::HostRendererActionSubscribeItem {
			context: v01::RenderContext::PocketCard { card_id: "receipts".into() },
			action_id: "scan".into(),
			payload: vec![],
		},
	)
}

fn scanned(text: &str, format: v01::CodeFormat) -> HostScan {
	HostScan::Scanned { text: text.into(), format }
}

#[test]
fn a_worker_scans_only_shortly_after_the_user_taps_its_card() {
	// A Worker has no screen of its own. Without a recent tap, the viewfinder
	// would open over whatever the user is doing.
	let scanner = StubScannerPlatform::answering(HostScan::Dismissed);
	let host = scanner_host_for(ExecutableKind::Worker, Some(scanner.clone()));
	let not_visible = Err(CallError::Domain(v01::HostScannerScanError::NotVisible));
	assert_eq!(scan(&host), not_visible);

	host.connection
		.renderer
		.note_published_at(crate::unix_time::current_unix_secs() - super::USER_TAP_WINDOW_SECS - 1);
	assert_eq!(scan(&host), not_visible);
	assert!(scanner.asked().is_empty());

	host.connection.publish_renderer_action(card_tap()).unwrap();
	assert_eq!(scan(&host), Ok(v01::ScanOutcome::Dismissed));
}

/// A product connection that ends leaves the failures reported after it for
/// the execution's next connection, as it leaves the user's taps.
#[test]
fn a_detached_connection_leaves_later_failures_for_the_next_one() {
	let host = scanner_host_for(ExecutableKind::Worker, None);
	let failures = &host.connection.renderer_failures;
	let _first = failures.subscribe::<truapi::latest::GenericError>(host.connection.core_instance);
	let failure = truapi::latest::HostRendererFailureSubscribeItem {
		context: truapi::latest::RenderContext::PocketCard { card_id: "card".into() },
		node: 0,
		material: None,
		reason: truapi::latest::MaterialFailure::NotFound,
	};

	host.connection.detach_renderer();
	failures.publish(failure.clone()).unwrap();
	let mut second =
		failures.subscribe::<truapi::latest::GenericError>(host.connection.core_instance);

	let delivered = crate::test_support::next(&mut second).expect("a failure").unwrap();
	assert_eq!(delivered, failure);
}

#[test]
fn a_product_that_draws_no_bodies_hears_no_renderer_actions_or_failures() {
	// Only a Worker draws bodies, so only a Worker hears the presses on them and
	// the materials that fell back in them. Any other product reads why.
	let app = scanner_host_for(ExecutableKind::App, None);
	let mut actions = futures::executor::block_on(truapi::api::Renderer::action_subscribe(
		&app,
		&CallContext::default(),
		truapi::versioned::renderer::HostRendererActionSubscribeRequest::V1,
	));
	let mut failures = futures::executor::block_on(truapi::api::Renderer::failure_subscribe(
		&app,
		&CallContext::default(),
		truapi::versioned::renderer::HostRendererFailureSubscribeRequest::V1,
	));

	let mut cx = core::task::Context::from_waker(futures::task::noop_waker_ref());
	assert_eq!(
		actions.poll_next_unpin(&mut cx),
		core::task::Poll::Ready(Some(Err(CallError::Denied)))
	);
	assert_eq!(
		failures.poll_next_unpin(&mut cx),
		core::task::Poll::Ready(Some(Err(CallError::Denied)))
	);
}

#[test]
fn a_product_hears_the_renderer_actions_and_failures_published_before_it_subscribed() {
	// The user can tap a card drawn from a cached tree, and a body can fall
	// back, before the product listens, so the connection keeps both until the
	// product subscribes.
	let host = scanner_host_for(ExecutableKind::Worker, None);
	let failure = truapi::versioned::renderer::HostRendererFailureSubscribeItem::V1(
		v01::HostRendererFailureSubscribeItem {
			context: v01::RenderContext::PocketCard { card_id: "receipts".into() },
			node: 0,
			material: None,
			reason: v01::MaterialFailure::NotFound,
		},
	);

	// When
	host.connection.publish_renderer_action(card_tap()).unwrap();
	host.connection.publish_renderer_failure(failure.clone()).unwrap();
	let mut actions = futures::executor::block_on(truapi::api::Renderer::action_subscribe(
		&host,
		&CallContext::default(),
		truapi::versioned::renderer::HostRendererActionSubscribeRequest::V1,
	));
	let mut failures = futures::executor::block_on(truapi::api::Renderer::failure_subscribe(
		&host,
		&CallContext::default(),
		truapi::versioned::renderer::HostRendererFailureSubscribeRequest::V1,
	));

	// Then
	let mut cx = core::task::Context::from_waker(futures::task::noop_waker_ref());
	assert_eq!(actions.poll_next_unpin(&mut cx), core::task::Poll::Ready(Some(Ok(card_tap()))));
	assert_eq!(failures.poll_next_unpin(&mut cx), core::task::Poll::Ready(Some(Ok(failure))));
}

#[test]
fn each_host_answer_reaches_the_product_as_its_own_result() {
	// `Unsupported` tells a product to use its own camera code, a dismissal is
	// worth offering again, and a code the request does not accept never
	// reaches the product, even from a buggy host.
	use v01::HostScannerScanError::{CameraUnavailable, NotVisible};
	let receipt = "https://greenmarket.example/r/BAG6";
	assert_eq!(scan(&scanner_host(None)), Err(CallError::Unsupported));
	for (answer, expected) in [
		(
			scanned(receipt, v01::CodeFormat::Qr),
			Ok(v01::ScanOutcome::Scanned { text: receipt.into(), format: v01::CodeFormat::Qr }),
		),
		(HostScan::Dismissed, Ok(v01::ScanOutcome::Dismissed)),
		(HostScan::CameraUnavailable, Err(CallError::Domain(CameraUnavailable))),
		(HostScan::NotVisible, Err(CallError::Domain(NotVisible))),
	] {
		assert_eq!(scan(&scanner_host(Some(StubScannerPlatform::answering(answer)))), expected);
	}
	for refused in [
		scanned("polkadotapp://pair?handshake=00", v01::CodeFormat::Qr),
		scanned(receipt, v01::CodeFormat::Code128),
	] {
		let host = scanner_host(Some(StubScannerPlatform::answering(refused)));
		std::assert_matches!(
			scan(&host),
			Err(CallError::Domain(v01::HostScannerScanError::Unknown { .. }))
		);
	}
}

#[test]
fn the_host_is_told_the_product_and_never_sees_an_invalid_request() {
	// The host titles the viewfinder with the product id, and no session is
	// needed. A request the product could not make never opens a viewfinder.
	let scanner = StubScannerPlatform::answering(HostScan::Dismissed);
	let host = scanner_host(Some(scanner.clone()));
	let mut invalid = receipt_request();
	invalid.hint = Some("Scan the code on your computer\nto sign in".into());
	let result = unwrap_scan(futures::executor::block_on(Scanner::scan(
		&host,
		&CallContext::default(),
		HostScannerScanRequest::V1(invalid),
	)));
	std::assert_matches!(
		result,
		Err(CallError::Domain(v01::HostScannerScanError::InvalidRequest { .. }))
	);
	assert_eq!(scan(&host), Ok(v01::ScanOutcome::Dismissed));
	assert_eq!(scanner.asked(), vec![("greenmarket.dot".to_owned(), receipt_request())]);
}

#[test]
fn a_second_scan_waits_its_turn_and_a_cancel_frees_the_viewfinder() {
	// The device has one viewfinder. Cancelling the open scan must close it,
	// which the host sees as its wait being dropped, and let the next one in.
	let scanner = StubScannerPlatform::parked();
	let host = scanner_host(Some(scanner.clone()));
	let cancel = truapi::CancellationToken::default();
	let first_cx = CallContext::with_parts("scan-first".into(), cancel.clone());
	let mut first =
		Box::pin(Scanner::scan(&host, &first_cx, HostScannerScanRequest::V1(receipt_request())));
	assert!(futures::FutureExt::now_or_never(&mut first).is_none());

	assert_eq!(scan(&host), Err(CallError::Domain(v01::HostScannerScanError::Busy)));

	cancel.cancel();
	// The handler reports its own error; the dispatcher answers `Cancelled`
	// only when the product sent a Cancel frame.
	std::assert_matches!(
		unwrap_scan(futures::executor::block_on(first)),
		Err(CallError::Domain(v01::HostScannerScanError::Unknown { .. }))
	);
	assert!(scanner.abandoned.load(Ordering::SeqCst));

	let next_cx = CallContext::default();
	let mut next =
		Box::pin(Scanner::scan(&host, &next_cx, HostScannerScanRequest::V1(receipt_request())));
	assert!(futures::FutureExt::now_or_never(&mut next).is_none());
	assert_eq!(scanner.asked().len(), 2);
}

/// A contacts host that never answers a pick or a usernames read, and records
/// when the core stops waiting on it.
struct ParkedContactsPlatform {
	abandoned: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl crate::platform::ContactsPlatform for ParkedContactsPlatform {
	async fn pick_contact(
		&self,
		_product: &ProductContext,
	) -> Result<crate::platform::HostContactPick, truapi::latest::GenericError> {
		let _abandoned = SetOnDrop(self.abandoned.clone());
		core::future::pending().await
	}

	async fn contact_usernames(
		&self,
		_product: &ProductContext,
	) -> Result<crate::platform::HostContactUsernames, truapi::latest::GenericError> {
		let _abandoned = SetOnDrop(self.abandoned.clone());
		core::future::pending().await
	}
}

#[test]
fn cancelling_a_contact_pick_stops_waiting_on_the_picker() {
	// The host closes its picker when the core drops the wait. Without that, a
	// withdrawn pick leaves the picker on screen until the user acts.
	let abandoned = Arc::new(AtomicBool::new(false));
	let host = host_with_contacts(
		"voting.dot",
		Arc::new(ParkedContactsPlatform { abandoned: abandoned.clone() }),
	);
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("pick-withdrawn".into(), cancel.clone());
	let mut pick = Box::pin(Contacts::pick(
		&host,
		&cx,
		HostContactsPickRequest::V1(v01::HostContactsPickRequest {}),
	));
	assert!(futures::FutureExt::now_or_never(&mut pick).is_none());

	cancel.cancel();

	// The handler reports its own error; the dispatcher answers `Cancelled`
	// only when the product sent a Cancel frame.
	std::assert_matches!(
		futures::executor::block_on(pick),
		Err(CallError::Domain(HostContactsPickError::V1(
			v01::HostContactsPickError::Unknown { .. }
		)))
	);
	assert!(abandoned.load(Ordering::SeqCst));
}

#[test]
fn cancelling_contacts_usernames_stops_waiting_on_the_host() {
	// Given
	let abandoned = Arc::new(AtomicBool::new(false));
	let host = host_with_contacts(
		"dim2.dot",
		Arc::new(ParkedContactsPlatform { abandoned: abandoned.clone() }),
	);
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("usernames-withdrawn".into(), cancel.clone());
	let mut read = Box::pin(Contacts::usernames(
		&host,
		&cx,
		HostContactsUsernamesRequest::V1(v01::HostContactsUsernamesRequest {}),
	));
	assert!(futures::FutureExt::now_or_never(&mut read).is_none());

	// When
	cancel.cancel();

	// Then
	assert_eq!(
		(futures::FutureExt::now_or_never(&mut read), abandoned.load(Ordering::SeqCst)),
		(
			Some(Err(CallError::Domain(HostContactsUsernamesError::V1(v01::GenericError {
				reason: "Account authority request cancelled for usernames-withdrawn".to_string(),
			})))),
			true
		)
	);
}

fn payment_services() -> Arc<RuntimeServices> {
	payment_services_over(stub_platform())
}

fn payment_services_over(platform: Arc<dyn Platform>) -> Arc<RuntimeServices> {
	let (host_config, _) = runtime_config("payments.dot");
	RuntimeServices::new(
		platform,
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	)
}

fn payment_host(
	services: &Arc<RuntimeServices>,
	product_id: &str,
	with_session: bool,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, product) = runtime_config(product_id);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let host = ProductRuntimeHost::from_services(
		services.clone(),
		crate::host_core::ConnectionAdapters::from_services(services),
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	if with_session {
		install_pairing_session(&host, session_info());
	}
	host
}

/// A Worker manifest serving card payments in and crypto in and out.
const RAMP_MANIFEST: &str = r#"{"$v":1,"appVersion":[1,0,0],"kind":"worker","entrypoint":"index.js","includes":{"funding":{"routes":[{"mode":"CARD","directions":["In"],"assets":["EUR"]},{"mode":"CRYPTO","directions":["In","Out"],"assets":["USDT"]}]}}}"#;

/// Offer `provider_id` as a funding provider publishing `manifest`.
fn offer_provider(services: &Arc<RuntimeServices>, provider_id: &str, manifest: &str) {
	services.set_funding_providers(vec![
		crate::host_logic::funding_providers::FundingProviderEntry {
			product_id: ProductId::for_test(provider_id),
			worker_manifest: Some(manifest.to_string()),
		},
	]);
}

/// A provider's worker connection, signed in.
fn provider_worker(
	services: &Arc<RuntimeServices>,
	provider_id: &str,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let host = signed_out_provider_worker(services, provider_id);
	install_pairing_session(&host, session_info());
	host
}

/// As [`provider_worker`], before the user signs in.
fn signed_out_provider_worker(
	services: &Arc<RuntimeServices>,
	provider_id: &str,
) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host_config, _) = runtime_config(provider_id);
	let product = ProductContext::new_with_execution(
		ProductId::for_test(provider_id),
		crate::platform::ExecutableKind::Worker,
	);
	let pairing_host = PairingHost::new(services.clone(), host_config);
	ProductRuntimeHost::from_services(
		services.clone(),
		crate::host_core::ConnectionAdapters::from_services(services),
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	)
}

/// Ask for chain submission and a faucet domain on behalf of `host`.
fn request_top_up_permissions(host: &ProductRuntimeHost<RemoteAccountHolder>) {
	for permission in [
		v01::RemotePermission::ChainSubmit,
		v01::RemotePermission::Remote { domains: vec!["faucet.example.com".to_string()] },
	] {
		futures::executor::block_on(host.request_remote_permission(
			&CallContext::default(),
			truapi::versioned::permissions::RemotePermissionRequest::V1(
				v01::RemotePermissionRequest { permission },
			),
		))
		.expect("the remote permission resolves");
	}
}

/// The products the host was asked about, in order.
fn prompted_products(platform: &StubPlatform) -> Vec<String> {
	platform
		.permission_prompt_products
		.lock()
		.unwrap()
		.iter()
		.map(|product| product.product_id.as_str().to_string())
		.collect()
}

// A provider the host lists reaches what a top-up needs without a prompt, as
// the user already picked it from the host's own list. That holds only while
// the host lists it: once its configuration drops the provider, it is asked
// like a product the host never listed.
#[test]
fn a_listed_funding_provider_gets_remote_permissions_without_a_prompt_while_listed() {
	let platform = stub_platform();
	let services = funding_services_over(platform.clone());
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let ramp = signed_out_provider_worker(&services, "ramp.dot");
	let unlisted = signed_out_provider_worker(&services, "other.dot");

	request_top_up_permissions(&ramp);
	request_top_up_permissions(&unlisted);
	let while_listed = prompted_products(&platform);
	services.set_funding_providers(Vec::new());
	request_top_up_permissions(&ramp);

	assert_eq!(
		(while_listed, prompted_products(&platform)),
		(
			vec!["other.dot".to_string(); 2],
			vec![
				"other.dot".to_string(),
				"other.dot".to_string(),
				"ramp.dot".to_string(),
				"ramp.dot".to_string(),
			]
		)
	);
}

// Listing a provider trusts it with remote permissions alone. The host's
// remote configuration can change the list, so a listed provider is not part
// of the host: it is asked before using another product's accounts, and a
// `Context` grant does not override the user's refusal, as it would for a
// privileged product.
#[test]
fn a_listed_funding_provider_is_not_first_party() {
	let platform = stub_platform();
	let services = funding_services_over(platform.clone());
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	cache_manifest(&platform, "wallet.dot", r#"{"ramp":["context"],"peopl":["context"]}"#, 0);
	// The user refused each of them `wallet.dot`'s accounts.
	let worker = |product_id: &str| {
		let host = signed_out_provider_worker(&services, product_id);
		futures::executor::block_on(crate::host_internal::permissions::set_authorization_status(
			platform.as_ref(),
			CoreStorageKey::product_account_access_authorization(
				&ProductId::for_test(product_id),
				&ProductId::for_test("wallet.dot"),
			),
			PermissionAuthorizationStatus::Denied,
		))
		.unwrap();
		host
	};
	let (ramp, peopl) = (worker("ramp.dot"), worker("peopl.dot"));
	let consents = |host: &ProductRuntimeHost<RemoteAccountHolder>| {
		futures::executor::block_on(host.accounts.consent().account_access(
			host.connection.product_id(),
			&ProductId::for_test("other.dot"),
			platform.as_ref(),
			|| true,
		))
		.expect("the stub answers every prompt");
		platform.account_access_reviews.lock().unwrap().len()
	};

	assert_eq!(
		(
			(consents(&ramp), may_use_account_of(&ramp, "wallet.dot")),
			(consents(&peopl), may_use_account_of(&peopl, "wallet.dot")),
		),
		((1, false), (1, true))
	);
}

/// A call a provider's worker received from the core.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ProviderCallSeen {
	Assign(Box<v01::FundingAssignment>),
	Cancel(String),
	Settle(String, v01::FundingCancelDecision),
}

/// A provider's worker as the core calls it: it records every call, takes
/// every session and decision, and answers cancels with the answers queued
/// for them, in order.
#[derive(Default)]
struct ScriptedProviderLink {
	calls: Mutex<Vec<ProviderCallSeen>>,
	/// What every quote ask is answered with, how many were asked, and the
	/// asks.
	quote_answer: Mutex<Option<v01::FundingQuoteAnswer>>,
	quotes: Arc<Mutex<usize>>,
	asks: Mutex<Vec<v01::FundingQuoteAsk>>,
	cancel_answers: Mutex<std::collections::VecDeque<v01::FundingCancelAnswer>>,
}

impl ScriptedProviderLink {
	fn answer_cancels(&self, answers: impl IntoIterator<Item = v01::FundingCancelAnswer>) {
		self.cancel_answers.lock().expect("answers mutex poisoned").extend(answers);
	}

	fn seen(&self, call: ProviderCallSeen) {
		self.calls.lock().expect("calls mutex poisoned").push(call);
	}

	/// The calls received, once there are at least `count`.
	fn calls(&self, count: usize) -> Vec<ProviderCallSeen> {
		for _ in 0..200 {
			let calls = self.calls.lock().expect("calls mutex poisoned").clone();
			if calls.len() >= count {
				return calls;
			}
			std::thread::sleep(Duration::from_millis(10));
		}
		self.calls.lock().expect("calls mutex poisoned").clone()
	}
}

impl crate::runtime::FundingProviderLink for ScriptedProviderLink {
	fn quote(
		&self,
		ask: v01::FundingQuoteAsk,
	) -> futures::future::BoxFuture<'static, Option<v01::FundingQuoteAnswer>> {
		*self.quotes.lock().expect("quotes mutex poisoned") += 1;
		self.asks.lock().expect("asks mutex poisoned").push(ask);
		let answer = self.quote_answer.lock().expect("answer mutex poisoned").clone();
		Box::pin(async move { answer })
	}

	fn assign(&self, session: v01::FundingAssignment) -> futures::future::BoxFuture<'static, bool> {
		self.seen(ProviderCallSeen::Assign(Box::new(session)));
		Box::pin(async { true })
	}

	fn cancel(
		&self,
		intent: String,
	) -> futures::future::BoxFuture<'static, Option<v01::FundingCancelAnswer>> {
		self.seen(ProviderCallSeen::Cancel(intent));
		let answer = self.cancel_answers.lock().expect("answers mutex poisoned").pop_front();
		Box::pin(async move { answer })
	}

	fn settle_cancel(
		&self,
		intent: String,
		decision: v01::FundingCancelDecision,
	) -> futures::future::BoxFuture<'static, bool> {
		self.seen(ProviderCallSeen::Settle(intent, decision));
		Box::pin(async { true })
	}
}

/// Connect a scripted worker for `provider_id`, as its handshake does.
fn connect_provider(
	services: &Arc<RuntimeServices>,
	provider_id: &str,
) -> Arc<ScriptedProviderLink> {
	let link = Arc::new(ScriptedProviderLink::default());
	services.funding().link(&ProductId::for_test(provider_id), link.clone());
	services.funding().connected(&ProductId::for_test(provider_id));
	link
}

/// Wait until session `intent` satisfies `done`, then return it.
fn wait_for_session(
	services: &RuntimeServices,
	intent: &str,
	done: impl Fn(&crate::host_logic::funding::FundingSession) -> bool,
) -> Option<crate::host_logic::funding::FundingSession> {
	for _ in 0..200 {
		let session = services.funding().get(intent)?;
		if done(&session) {
			return Some(session);
		}
		std::thread::sleep(Duration::from_millis(10));
	}
	services.funding().get(intent)
}

fn report_funding(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	intent: &str,
	update: v01::FundingUpdate,
) -> Result<(), CallError<truapi::versioned::funding_provider::HostFundingReportError>> {
	futures::executor::block_on(truapi::api::FundingProvider::report(
		host,
		&CallContext::default(),
		truapi::versioned::funding_provider::HostFundingReportRequest::V1(
			v01::HostFundingReportRequest { intent: intent.to_string(), update },
		),
	))
	.map(|_| ())
}

fn wait_for_stage(
	services: &RuntimeServices,
	intent: &str,
) -> Option<v01::HostFundingStatusSubscribeItem> {
	for _ in 0..200 {
		if let Some(ended) = services.funding().ended(intent) {
			return Some(ended);
		}
		services.funding().get(intent)?;
		std::thread::sleep(Duration::from_millis(10));
	}
	None
}

// When funding resumes, the host hears of each session a provider still
// works on and that one still does, so it keeps what it draws and its
// launch marker without asking.
#[test]
fn funding_resumes_by_telling_the_host_what_a_provider_still_works_on() {
	let db = crate::store::open_memory_core_db();
	let before = funding_services_on(&db, Spawner::for_test());
	assert!(before.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	offer_provider(&before, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(before.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(before.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&before, &intent, "ramp.dot")
		))
		.expect("selected")
	);

	let relaunched = funding_services_on(&db, Spawner::for_test());
	let host = RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(relaunched.funding().install_feed(host.clone()));
	assert!(relaunched.install_funding_platform(host.clone()));
	wait_until(
		|| !host.in_progress.lock().expect("in-progress mutex poisoned").is_empty(),
		"funding resumed",
	);

	assert_eq!(
		(
			host.announced.lock().expect("announced mutex poisoned").clone(),
			host.in_progress.lock().expect("in-progress mutex poisoned").clone(),
		),
		(vec![intent], vec![true])
	);
}

// The provider's worker takes a session from assignment to delivered, and a
// restart in between loses nothing: the restarted worker is assigned the
// session again with its last step when it connects, and the host still
// decides delivery from the claim of the top-up the provider named.
#[test]
fn a_provider_worker_delivers_a_session_across_a_restart() {
	let db = crate::store::open_memory_core_db();
	// The host's engine outlives the app, so it still knows the top-up after
	// the restart.
	let engine = Arc::new(RecordingTopUpPlatform::default());
	let start = |db: &crate::store::Db| {
		let services = funding_services_on(db, Spawner::for_test());
		assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
			crate::platform::FundingPresentOutcome::Started,
		)));
		assert!(services.install_top_up_platform(engine.clone()));
		services.resume_funding();
		services
	};
	let before = start(&db);
	offer_provider(&before, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(before.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	let unassigned_in_progress = before.funding().is_in_progress();
	assert!(
		futures::executor::block_on(before.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&before, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let assigned_in_progress = before.funding().is_in_progress();
	let worker = provider_worker(&before, "ramp.dot");
	let assigned = connect_provider(&before, "ramp.dot").calls(1).into_iter().next();
	let assigned_at = before.funding().get(&intent).expect("kept").assigned_at_ms;
	let crediting = v01::FundingUpdate::In(v01::FundingInboundUpdate::Crediting {
		top_up_id: [7; 32],
		amount: 1_000,
	});
	report_funding(&worker, &intent, v01::FundingUpdate::In(v01::FundingInboundUpdate::Converting))
		.expect("converting");
	fund_top_up(&worker, &intent, 1_000).expect("top-up accepted");
	report_funding(&worker, &intent, crediting.clone()).expect("crediting");
	let details =
		v01::FundingUpdate::Details { transaction_id: Some("tx-1".into()), reference: None };
	report_funding(&worker, &intent, details).expect("details while crediting");

	let after = start(&db);
	let restarted = provider_worker(&after, "ramp.dot");
	let replayed = connect_provider(&after, "ramp.dot").calls(1).into_iter().next();
	let restarted_in_progress = after.funding().is_in_progress();
	report_funding(
		&restarted,
		&intent,
		v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered),
	)
	.expect("delivered");

	let assignment = |expires_at, last_update| {
		Some(ProviderCallSeen::Assign(Box::new(v01::FundingAssignment {
			intent: intent.clone(),
			direction: v01::FundingDirection::In,
			amount: Some(1_000),
			expires_at,
			last_update,
			quote: Some(v01::FundingQuote {
				quote_id: "q-test".to_string(),
				send_amount: 1_002,
				receive_amount: 1_000,
				provider_fee: 2,
				network_fee: 0,
				eta_secs: None,
				expires_at: None,
				asset_decimals: 2,
			}),
		})))
	};
	let delivered = wait_for_stage(&after, &intent);
	assert_eq!(
		(
			unassigned_in_progress,
			assigned_in_progress,
			restarted_in_progress,
			after.funding().is_in_progress()
		),
		(false, true, true, false)
	);
	const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
	assert_eq!(
		(assigned, replayed, delivered),
		(
			assignment(assigned_at.map(|at| at + WEEK_MS), None),
			assignment(None, Some(crediting)),
			Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 1_000 }),
		)
	);
}

// A provider closes the screen it showed for a session it serves, so the
// host shows the session in its place; a session it does not serve is
// `NotFound` and the host hears nothing.
#[test]
fn a_provider_closes_its_screen_for_a_session_it_serves() {
	let services = funding_services();
	let host = RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(host.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let worker = provider_worker(&services, "ramp.dot");
	let close = |intent: &str| {
		futures::executor::block_on(truapi::api::FundingProvider::close_frame(
			&worker,
			&CallContext::default(),
			truapi::versioned::funding_provider::HostFundingCloseFrameRequest::V1(
				v01::HostFundingCloseFrameRequest { intent: intent.to_string() },
			),
		))
		.map(|_| ())
	};

	let served = close(&intent);
	let unserved = close("fs_someone_else");

	assert_eq!(
		(served, unserved, host.closed.lock().expect("closed mutex poisoned").clone()),
		(
			Ok(()),
			Err(CallError::Domain(
				truapi::versioned::funding_provider::HostFundingCloseFrameError::V1(
					v01::HostFundingCloseFrameError::NotFound
				)
			)),
			vec![intent]
		)
	);
}

// A provider's worker that crashes mid-session is started again while the
// session still holds it, and the restarted worker is handed the session
// once it connects.
#[test]
fn a_provider_worker_that_crashes_mid_session_is_started_and_assigned_again() {
	use WorkerTransition::Start;
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let workers = Arc::new(DemandRecorder::default());
	assert!(
		services.workers().install_engine(workers.clone()),
		"a host installs its worker engine once"
	);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let crashed = connect_provider(&services, "ramp.dot");
	let assigned = crashed.calls(1);
	let crashed: Arc<dyn crate::runtime::FundingProviderLink> = crashed;
	services.funding().unlink(&ProductId::for_test("ramp.dot"), &crashed);
	let before_crash = workers.seen().len();

	workers.attempt("ramp.dot").failed("provider exited");
	let restarted = connect_provider(&services, "ramp.dot").calls(1);

	assert_eq!(
		(workers.seen().split_off(before_crash), restarted),
		(
			vec![("ramp.dot".to_string(), WorkerTransition::Stop), ("ramp.dot".to_string(), Start)],
			assigned
		)
	);
}

// The core follows a provider's top-up under the id the host received it
// with, so delivery is decided from the top-up the provider actually started.
#[test]
fn a_session_settles_from_the_top_up_the_provider_started() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let engine = Arc::new(RecordingTopUpPlatform::default());
	assert!(services.install_top_up_platform(engine.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let worker = provider_worker(&services, "ramp.dot");
	fund_top_up(&worker, &intent, 1_000).expect("top-up accepted");
	report_funding(
		&worker,
		&intent,
		v01::FundingUpdate::In(v01::FundingInboundUpdate::Crediting {
			top_up_id: [7; 32],
			amount: 1_000,
		}),
	)
	.expect("crediting");
	report_funding(&worker, &intent, v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered))
		.expect("delivered");

	let stage = wait_for_stage(&services, &intent);
	let started_id = engine.started.lock().expect("started mutex poisoned")[0].1.id;
	assert_eq!(
		(stage, engine.followed.lock().expect("followed mutex poisoned").clone()),
		(
			Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 1_000 }),
			vec![("ramp.dot".to_string(), started_id)],
		)
	);
}

// The host opens a provider's page in its own frame, so the core refuses one
// that is not plain https before the host sees it.
#[test]
fn a_provider_frame_opens_only_https_pages() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	platform.open_frames_of(&services);
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let worker = provider_worker(&services, "ramp.dot");
	let present = |url: &str| {
		futures::executor::block_on(truapi::api::FundingProvider::present_frame(
			&worker,
			&CallContext::default(),
			truapi::versioned::funding_provider::HostFundingPresentFrameRequest::V1(
				v01::HostFundingPresentFrameRequest {
					intent: intent.clone(),
					target: v01::FundingFrameTarget::Page {
						url: url.to_string(),
						return_url: None,
					},
				},
			),
		))
	};

	let refused = present("http://widget.example.com/");
	let shown = present("https://widget.example.com/buy");

	assert_eq!(
		(
			refused.map(|_| ()),
			shown.map(|_| ()),
			platform.framed.lock().expect("framed mutex poisoned").clone(),
		),
		(
			Err(CallError::Domain(
				truapi::versioned::funding_provider::HostFundingPresentFrameError::V1(
					v01::HostFundingPresentFrameError::InvalidUrl
				)
			)),
			Ok(()),
			vec![v01::FundingFrameTarget::Page {
				url: "https://widget.example.com/buy".to_string(),
				return_url: None,
			}],
		)
	);
}

// A provider's frame closes
// once the session's payment moved, and stays open for a session the core
// does not hold.
#[test]
fn a_provider_frame_closes_once_the_payment_moved() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let worker = provider_worker(&services, "ramp.dot");
	let provider = ProductContext::new(ProductId::for_test("ramp.dot"));
	let mut frame = services.funding().request_frame(
		&intent,
		provider.clone(),
		crate::runtime::funding_telemetry::FrameTarget::Page,
	);
	let mut unknown = services.funding().request_frame(
		"fs_unknown",
		provider,
		crate::runtime::funding_telemetry::FrameTarget::Page,
	);
	for (frame, intent) in [(&mut frame, intent.as_str()), (&mut unknown, "fs_unknown")] {
		assert!(services.funding().open_frame(intent));
		assert_eq!(futures::executor::block_on(frame.opened()), None);
	}
	let closed = || platform.closed.lock().expect("closed mutex poisoned").clone();
	report_funding(
		&worker,
		&intent,
		v01::FundingUpdate::In(v01::FundingInboundUpdate::AwaitingPayment),
	)
	.expect("awaiting");
	let before = closed();
	report_funding(
		&worker,
		&intent,
		v01::FundingUpdate::In(v01::FundingInboundUpdate::PaymentReceived {
			finalized: false,
			mismatch: None,
		}),
	)
	.expect("received");

	assert_eq!(
		(
			before,
			eventually(5, || closed() == vec![intent.clone()]),
			services.funding().frame_done("fs_unknown")
		),
		(Vec::<String>::new(), true, false)
	);
}

// A provider dotNS lists no App for shows external pages only, so the core
// refuses an App route of its before the host sees it.
#[test]
fn a_provider_without_an_app_opens_only_pages() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	platform.open_frames_of(&services);
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let worker = provider_worker(&services, "ramp.dot");
	let present = |target: v01::FundingFrameTarget| {
		futures::executor::block_on(truapi::api::FundingProvider::present_frame(
			&worker,
			&CallContext::default(),
			truapi::versioned::funding_provider::HostFundingPresentFrameRequest::V1(
				v01::HostFundingPresentFrameRequest { intent: intent.clone(), target },
			),
		))
	};
	let page = v01::FundingFrameTarget::Page {
		url: "https://widget.example.com/buy".to_string(),
		return_url: None,
	};

	let route = present(v01::FundingFrameTarget::App { route: "/card".to_string() });
	let shown = present(page.clone());

	assert_eq!(
		(
			route.map(|_| ()),
			shown.map(|_| ()),
			platform.framed.lock().expect("framed mutex poisoned").clone(),
		),
		(
			Err(CallError::Domain(
				truapi::versioned::funding_provider::HostFundingPresentFrameError::V1(
					v01::HostFundingPresentFrameError::NoApp
				)
			)),
			Ok(()),
			vec![page],
		)
	);
}

/// A started session served by ramp.dot, whose host opens no provider frame
/// on its own: the services, the host, the session and the provider's
/// worker.
fn framing_session() -> (
	Arc<RuntimeServices>,
	Arc<RecordingFundingPlatform>,
	String,
	ProductRuntimeHost<RemoteAccountHolder>,
) {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let worker = provider_worker(&services, "ramp.dot");
	(services, platform, intent, worker)
}

fn widget_page(path: &str) -> v01::FundingFrameTarget {
	v01::FundingFrameTarget::Page {
		url: format!("https://widget.example.com/{path}"),
		return_url: None,
	}
}

/// What `worker`'s `present_frame` answered, as the outcome.
type FrameAnswer = Result<
	v01::FundingFrameOutcome,
	CallError<truapi::versioned::funding_provider::HostFundingPresentFrameError>,
>;

fn present_frame(
	worker: &ProductRuntimeHost<RemoteAccountHolder>,
	intent: &str,
	target: v01::FundingFrameTarget,
) -> impl core::future::Future<Output = FrameAnswer> {
	use truapi::versioned::funding_provider::HostFundingPresentFrameResponse;
	let request = truapi::versioned::funding_provider::HostFundingPresentFrameRequest::V1(
		v01::HostFundingPresentFrameRequest { intent: intent.to_string(), target },
	);
	async move {
		truapi::api::FundingProvider::present_frame(worker, &CallContext::default(), request)
			.await
			.map(|response| match response {
				HostFundingPresentFrameResponse::V1(response) => response.outcome,
			})
	}
}

fn framed(platform: &RecordingFundingPlatform) -> Vec<v01::FundingFrameTarget> {
	platform.framed.lock().expect("framed mutex poisoned").clone()
}

fn announced(platform: &RecordingFundingPlatform) -> usize {
	platform.announced.lock().expect("announced mutex poisoned").len()
}

// A worker never puts a screen in front of the user on its own: the core
// holds it and tells the host, which opens it.
#[test]
fn a_provider_frame_waits_until_the_host_opens_it() {
	let (services, platform, intent, worker) = framing_session();

	let answer = futures::executor::block_on(async {
		let mut frame = Box::pin(present_frame(&worker, &intent, widget_page("buy")));
		assert!(futures::poll!(&mut frame).is_pending());
		assert_eq!(
			*platform.requested.lock().expect("requested mutex poisoned"),
			vec![intent.clone()]
		);
		assert!(services.funding().frame_waiting(&intent));
		assert_eq!(framed(&platform), Vec::new());

		assert!(services.funding().open_frame(&intent));
		frame.await
	});

	assert_eq!(answer, Ok(v01::FundingFrameOutcome::Closed));
	assert_eq!(framed(&platform), vec![widget_page("buy")]);
	assert!(!services.funding().frame_waiting(&intent));
}

// Opening the screen tells the host the session changed, so it takes its
// notice down.
#[test]
fn opening_a_provider_frame_announces_the_session() {
	let (services, platform, intent, worker) = framing_session();

	let (before, after) = futures::executor::block_on(async {
		let mut frame = Box::pin(present_frame(&worker, &intent, widget_page("buy")));
		assert!(futures::poll!(&mut frame).is_pending());
		let before = announced(&platform);
		assert!(services.funding().open_frame(&intent));
		let after = announced(&platform);
		frame.await.expect("presented");
		(before, after)
	});

	assert_eq!(after, before + 1);
}

// A worker that stops waiting leaves no screen behind: the host hears the
// session changed and finds nothing to open.
#[test]
fn a_worker_that_stops_waiting_leaves_no_provider_frame() {
	let (services, platform, intent, worker) = framing_session();

	let (before, after) = futures::executor::block_on(async {
		let mut frame = Box::pin(present_frame(&worker, &intent, widget_page("buy")));
		assert!(futures::poll!(&mut frame).is_pending());
		let before = announced(&platform);
		drop(frame);
		(before, announced(&platform))
	});

	assert_eq!(after, before + 1);
	assert!(!services.funding().frame_waiting(&intent));
	assert!(!services.funding().open_frame(&intent));
	assert_eq!(framed(&platform), Vec::new());
}

// A session that ends after the host opened its provider's screen but before
// the worker ran again shows nothing.
#[test]
fn a_session_ending_before_an_opened_frame_shows_drops_it() {
	let (services, platform, intent, worker) = framing_session();

	let answer = futures::executor::block_on(async {
		let mut frame = Box::pin(present_frame(&worker, &intent, widget_page("buy")));
		assert!(futures::poll!(&mut frame).is_pending());
		assert!(services.funding().open_frame(&intent));
		let declined = crate::host_logic::funding::FundingStage::Failed {
			reason: v01::FundingFailure::Declined,
			settled_at_ms: crate::current_unix_millis(),
		};
		assert!(services.settle_funding_for_test(&intent, declined).await.expect("ended"));
		frame.await
	});

	assert_eq!(answer, Ok(v01::FundingFrameOutcome::Closed));
	assert_eq!(framed(&platform), Vec::new());
	assert!(!services.funding().frame_open(&intent));
}

// One screen waits per session: a newer request replaces it, and the one it
// replaced is told the user never saw it.
#[test]
fn a_new_provider_frame_replaces_the_waiting_one() {
	let (services, platform, intent, worker) = framing_session();

	let (first, second) = futures::executor::block_on(async {
		let mut first = Box::pin(present_frame(&worker, &intent, widget_page("kyc")));
		assert!(futures::poll!(&mut first).is_pending());
		let mut second = Box::pin(present_frame(&worker, &intent, widget_page("buy")));
		assert!(futures::poll!(&mut second).is_pending());
		let first = first.await;
		assert!(services.funding().open_frame(&intent));
		(first, second.await)
	});

	assert_eq!(
		(first, second, platform.framed.lock().expect("framed mutex poisoned").clone()),
		(
			Ok(v01::FundingFrameOutcome::Dismissed),
			Ok(v01::FundingFrameOutcome::Closed),
			vec![widget_page("buy")],
		)
	);
}

// A provider that closes its screen before the user opened it drops it; the
// host had nothing on screen to close.
#[test]
fn closing_a_waiting_provider_frame_drops_it() {
	let (services, platform, intent, worker) = framing_session();

	let answer = futures::executor::block_on(async {
		let mut frame = Box::pin(present_frame(&worker, &intent, widget_page("buy")));
		assert!(futures::poll!(&mut frame).is_pending());
		truapi::api::FundingProvider::close_frame(
			&worker,
			&CallContext::default(),
			truapi::versioned::funding_provider::HostFundingCloseFrameRequest::V1(
				v01::HostFundingCloseFrameRequest { intent: intent.clone() },
			),
		)
		.await
		.expect("closed");
		frame.await
	});

	assert_eq!(
		(
			answer,
			services.funding().frame_waiting(&intent),
			services.funding().open_frame(&intent),
			platform.framed.lock().expect("framed mutex poisoned").len(),
			platform.closed.lock().expect("closed mutex poisoned").clone(),
		),
		(Ok(v01::FundingFrameOutcome::Closed), false, false, 0, Vec::<String>::new())
	);
}

// A session that ends while its provider's screen waits drops the screen.
#[test]
fn a_session_ending_drops_its_waiting_provider_frame() {
	let (services, platform, intent, worker) = framing_session();

	let answer = futures::executor::block_on(async {
		let mut frame = Box::pin(present_frame(&worker, &intent, widget_page("buy")));
		assert!(futures::poll!(&mut frame).is_pending());
		let declined = crate::host_logic::funding::FundingStage::Failed {
			reason: v01::FundingFailure::Declined,
			settled_at_ms: crate::current_unix_millis(),
		};
		assert!(services.settle_funding_for_test(&intent, declined).await.expect("ended"));
		frame.await
	});

	assert_eq!(
		(
			answer,
			services.funding().frame_waiting(&intent),
			platform.framed.lock().expect("framed mutex poisoned").len(),
		),
		(Ok(v01::FundingFrameOutcome::Closed), false, 0)
	);
}

// Opening when no provider asked for a screen does nothing.
#[test]
fn opening_with_no_provider_frame_waiting_does_nothing() {
	let (services, platform, intent, _worker) = framing_session();

	assert_eq!(
		(
			services.funding().open_frame(&intent),
			services.funding().open_frame("fs_unknown"),
			platform.framed.lock().expect("framed mutex poisoned").len(),
		),
		(false, false, 0)
	);
}

// Only the assigned provider's worker may serve or report on a session.
#[test]
fn only_the_assigned_provider_worker_reports() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(&services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	let app = funding_host(&services, "ramp.dot", true);
	let other = provider_worker(&services, "other.dot");

	std::assert_matches!(
		(
			report_funding(
				&app,
				&intent,
				v01::FundingUpdate::In(v01::FundingInboundUpdate::AwaitingPayment)
			),
			report_funding(
				&other,
				&intent,
				v01::FundingUpdate::In(v01::FundingInboundUpdate::AwaitingPayment)
			),
		),
		(
			Err(CallError::Denied),
			Err(CallError::Domain(
				truapi::versioned::funding_provider::HostFundingReportError::V1(
					v01::HostFundingReportError::NotFound
				)
			)),
		)
	);
}

// A session goes only to a funding provider the core knows of, on a quote it
// offered. Its routes do not narrow the choice: one whose manifest declares
// only inbound card can be handed a withdrawal it quoted, since the quote was
// asked in that direction.
#[test]
fn a_session_is_handed_only_to_a_known_funding_provider() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let card_in_only = RAMP_MANIFEST
		.replace(r#",{"mode":"CRYPTO","directions":["In","Out"],"assets":["USDT"]}"#, "");
	offer_provider(&services, "ramp.dot", &card_in_only);
	let open = |direction| {
		futures::executor::block_on(services.open_funding(None, new_intent(), direction, None))
			.expect("opened")
			.intent
	};
	let (inbound, outbound) = (open(v01::FundingDirection::In), open(v01::FundingDirection::Out));
	let select = |intent: &str, provider: &str| {
		futures::executor::block_on(services.select_funding_provider(
			intent,
			&ProductId::for_test(provider),
			&offer_test_quote(&services, intent, provider),
		))
		.is_ok()
	};

	assert_eq!(
		(
			select(&inbound, "unknown.dot"),
			select(&outbound, "ramp.dot"),
			select(&inbound, "ramp.dot"),
		),
		(false, true, true)
	);
}

/// Answer every quote ask `provider_id`'s workers receive with `quote`,
/// on a thread of its own, as the provider's worker would.
fn answer_quotes(
	services: &Arc<RuntimeServices>,
	provider_id: &str,
	quote: v01::FundingQuote,
) -> Arc<Mutex<usize>> {
	answer_asks(services, provider_id, v01::FundingQuoteAnswer::Quoted { quote })
}

/// Ask for quotes for `ask` in session `intent`, each provider given
/// `deadline` and no new round during a test, and wait until every provider
/// answered: the rows the host was then shown.
fn answered_quotes(
	services: &Arc<RuntimeServices>,
	intent: &str,
	ask: v01::FundingQuoteAsk,
	deadline: Duration,
) -> Vec<crate::platform::FundingQuoteRow> {
	services.request_funding_quotes_within(intent, ask, deadline, Duration::from_mins(10));
	shown_when(services, intent, |rows| {
		!rows.is_empty() &&
			rows.iter().all(|row| row.state != crate::platform::FundingQuoteState::Pending)
	})
}

/// The rows session `intent`'s host is shown, once `ready` holds of them.
fn shown_when(
	services: &Arc<RuntimeServices>,
	intent: &str,
	ready: impl Fn(&[crate::platform::FundingQuoteRow]) -> bool,
) -> Vec<crate::platform::FundingQuoteRow> {
	let shown = || services.funding_quotes().shown(intent).filter(|rows| ready(rows));
	assert!(eventually(10, || shown().is_some()), "quotes never shown as expected");
	shown().expect("shown")
}

/// Connect a worker for `provider_id` that answers every quote ask with
/// `answer`, and count the asks.
fn answer_asks(
	services: &Arc<RuntimeServices>,
	provider_id: &str,
	answer: v01::FundingQuoteAnswer,
) -> Arc<Mutex<usize>> {
	let link = Arc::new(ScriptedProviderLink::default());
	*link.quote_answer.lock().expect("answer mutex poisoned") = Some(answer);
	services.funding().link(&ProductId::for_test(provider_id), link.clone());
	services.funding().connected(&ProductId::for_test(provider_id));
	link.quotes.clone()
}

fn card_quote(quote_id: &str) -> v01::FundingQuote {
	v01::FundingQuote {
		quote_id: quote_id.to_string(),
		send_amount: 1_020,
		receive_amount: 1_000,
		provider_fee: 15,
		network_fee: 5,
		eta_secs: Some(60),
		expires_at: None,
		asset_decimals: 2,
	}
}

fn card_ask(country: Option<&str>) -> v01::FundingQuoteAsk {
	v01::FundingQuoteAsk {
		direction: v01::FundingDirection::In,
		rail: v01::FundingRail::Card,
		asset: "EUR".to_string(),
		network: None,
		amount: 1_000,
		country: country.map(str::to_string),
	}
}

// Each provider's row resolves on its own: a provider that answers is
// quoted, one that stays silent becomes unavailable at the deadline instead
// of holding the list, and the user can only pick a quote the core offered.
#[test]
fn quotes_resolve_row_by_row_and_a_silent_provider_times_out() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	services.set_funding_providers(
		["ramp.dot", "slow.dot"]
			.map(|product_id| crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: ProductId::for_test(product_id),
				worker_manifest: Some(RAMP_MANIFEST.to_string()),
			})
			.to_vec(),
	);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	answer_quotes(&services, "ramp.dot", card_quote("q1"));

	let rows = answered_quotes(&services, &intent, card_ask(None), Duration::from_millis(300));
	let select = |quote_id| {
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			quote_id,
		))
	};
	let unknown = select("q-never");
	let chosen = select("q1");
	let offered_after_assign = services.funding_quotes().offered(
		&intent,
		&ProductId::for_test("ramp.dot"),
		"q1",
		crate::current_unix_millis(),
	);

	use crate::platform::{FundingQuoteState, FundingQuoteUnavailable};
	let state = |provider: &str| {
		rows.iter().find(|row| row.provider_id == provider).map(|row| row.state.clone())
	};
	assert_eq!(
		(
			platform
				.quote_lists(&intent)
				.first()
				.map(|list| { list.rows.iter().map(|row| row.state.clone()).collect::<Vec<_>>() }),
			state("ramp.dot"),
			state("slow.dot"),
			unknown.is_err(),
			chosen,
			services.funding().get(&intent).and_then(|session| session.choice),
			offered_after_assign,
		),
		(
			Some(vec![FundingQuoteState::Pending, FundingQuoteState::Pending]),
			Some(FundingQuoteState::Quoted { quote: card_quote("q1") }),
			Some(FundingQuoteState::Unavailable { reason: FundingQuoteUnavailable::Timeout }),
			true,
			Ok(true),
			Some(crate::host_logic::funding::FundingChoice {
				quote: card_quote("q1"),
				rail: v01::FundingRail::Card,
				asset: "EUR".into(),
				network: None,
			}),
			None,
		)
	);
}

// Quotes go by the country the host detected until the user picks one, so
// the first list already fits where the user is.
#[test]
fn an_ask_without_a_country_takes_the_detected_one() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::in_country("pt")));
	services.set_funding_providers(vec![
		crate::host_logic::funding_providers::FundingProviderEntry {
			product_id: ProductId::for_test("ramp.dot"),
			worker_manifest: Some(RAMP_MANIFEST.to_string()),
		},
	]);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	let link = Arc::new(ScriptedProviderLink::default());
	*link.quote_answer.lock().expect("answer mutex poisoned") =
		Some(v01::FundingQuoteAnswer::Quoted { quote: card_quote("q-1") });
	services.funding().link(&ProductId::for_test("ramp.dot"), link.clone());
	services.funding().connected(&ProductId::for_test("ramp.dot"));
	let quote = |country: Option<&str>| {
		answered_quotes(&services, &intent, card_ask(country), Duration::from_secs(5))
	};
	quote(None);
	quote(Some("DE"));

	assert_eq!(
		(
			link.asks
				.lock()
				.expect("asks mutex poisoned")
				.iter()
				.map(|ask| ask.country.clone())
				.collect::<Vec<_>>(),
			futures::executor::block_on(services.detected_funding_country()),
		),
		(vec![Some("PT".to_string()), Some("DE".to_string())], Some("PT".to_string()))
	);
}

// The host's list marks the best quote and is asked for again each round
// while the user has not chosen, each row keeping its answer meanwhile;
// once they have, it stops.
#[test]
fn the_quote_list_marks_the_best_and_refreshes_until_a_provider_is_chosen() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	services.set_funding_providers(
		["ramp.dot", "cheap.dot"]
			.map(|product_id| crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: ProductId::for_test(product_id),
				worker_manifest: Some(RAMP_MANIFEST.to_string()),
			})
			.to_vec(),
	);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	answer_quotes(
		&services,
		"cheap.dot",
		v01::FundingQuote { send_amount: 1_010, ..card_quote("q2") },
	);
	use crate::platform::FundingQuoteState;
	services.request_funding_quotes_within(
		&intent,
		card_ask(None),
		Duration::from_secs(5),
		Duration::from_millis(300),
	);
	let rounds = || {
		let mut lists = platform.quote_lists(&intent);
		lists.dedup_by_key(|list| list.refresh_at_ms);
		lists
	};
	assert!(eventually(5, || rounds().len() >= 3), "three rounds");
	let lists = platform.quote_lists(&intent);
	let resolved = |list: &&crate::platform::FundingQuoteList| {
		list.rows.iter().all(|row| row.state != FundingQuoteState::Pending)
	};
	let first = lists.iter().find(resolved).expect("first round answered").clone();
	let second = rounds()[1].clone();
	futures::executor::block_on(services.select_funding_provider(
		&intent,
		&ProductId::for_test("cheap.dot"),
		"q2",
	))
	.expect("chosen");
	// A list already on its way when the user chose may still land.
	std::thread::sleep(Duration::from_millis(100));
	let chosen = platform.quote_lists(&intent).len();
	std::thread::sleep(Duration::from_secs(1));

	assert_eq!(
		(
			lists[0].rows.iter().map(|row| row.provider_id.as_str()).collect::<Vec<_>>(),
			first.best.as_ref().map(ProductId::as_str),
			resolved(&&second),
			second.best.as_ref().map(ProductId::as_str),
			second.refresh_at_ms > first.refresh_at_ms,
			platform.quote_lists(&intent).len() - chosen,
		),
		(vec!["ramp.dot", "cheap.dot"], Some("cheap.dot"), true, Some("cheap.dot"), true, 0)
	);
}

// A manifest read whose task is dropped before it ends, as when the runtime
// shuts its tasks down, must not leave the provider marked as being read, or
// no later refresh would read it again.
#[test]
fn a_dropped_manifest_read_lets_the_next_refresh_read_again() {
	let tasks = HeldTasks::default();
	let services = funding_services_with(
		stub_platform(),
		&crate::store::open_memory_core_db(),
		tasks.spawner(),
	);
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let reading = tasks.take();
	services.refresh_funding_providers();
	let while_reading = tasks.take().len();
	drop(reading);
	services.refresh_funding_providers();
	let after_drop = tasks.take().len();

	// Each refresh also loads what earlier quotes showed: one task more.
	assert_eq!((while_reading, after_drop), (1, 2));
}

// A provider the host lists after the overlay asked, or one dotNS answers
// for meanwhile, is asked at once rather than at the next round, so it shows
// while the user is still choosing.
#[test]
fn a_provider_listed_while_quotes_are_watched_is_asked_at_once() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	services.request_funding_quotes_within(
		&intent,
		card_ask(None),
		Duration::from_secs(5),
		Duration::from_mins(10),
	);
	assert!(
		eventually(5, || services
			.funding_quotes()
			.shown(&intent)
			.is_some_and(|rows| rows.is_empty())),
		"no provider listed yet"
	);
	services.set_funding_providers(vec![
		crate::host_logic::funding_providers::FundingProviderEntry {
			product_id: ProductId::for_test("ramp.dot"),
			worker_manifest: Some(RAMP_MANIFEST.to_string()),
		},
	]);

	let rows = shown_when(&services, &intent, |rows| {
		rows.iter()
			.any(|row| matches!(row.state, crate::platform::FundingQuoteState::Quoted { .. }))
	});

	assert_eq!(
		rows.iter().map(|row| row.provider_id.as_str()).collect::<Vec<_>>(),
		vec!["ramp.dot"]
	);
}

// Each request's lists carry its id, and a request the host replaced stops
// at once, mid round too: a late answer for an amount the user already
// changed never reaches the host.
#[test]
fn a_replaced_quote_request_stops_mid_round() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	))
	.expect("opened")
	.intent;
	let request = || {
		services.request_funding_quotes_within(
			&intent,
			card_ask(None),
			Duration::from_secs(5),
			Duration::from_mins(1),
		)
	};
	let first_id = request();
	assert!(eventually(5, || !platform.quote_lists(&intent).is_empty()), "first list");

	let second_id = request();
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	shown_when(&services, &intent, |rows| {
		rows.iter()
			.any(|row| matches!(row.state, crate::platform::FundingQuoteState::Quoted { .. }))
	});
	let ids: Vec<u64> = platform.quote_lists(&intent).iter().map(|list| list.request_id).collect();

	assert_eq!(
		(second_id > first_id, ids.iter().filter(|id| **id == first_id).count(), ids.last()),
		(true, 1, Some(&second_id))
	);
}

/// A session open on `ramp.dot`, which quotes `q1`, and `slow.dot`, which
/// never answers, with `platform` as its overlay and feed.
fn auto_start_session() -> (Arc<RuntimeServices>, Arc<RecordingFundingPlatform>, String) {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_feed(platform.clone()));
	assert!(services.funding().install_platform(platform.clone()));
	services.set_funding_providers(
		["ramp.dot", "slow.dot"]
			.map(|product_id| crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: ProductId::for_test(product_id),
				worker_manifest: Some(RAMP_MANIFEST.to_string()),
			})
			.to_vec(),
	);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	(services, platform, intent)
}

/// Ask `services` for card quotes in session `intent`, a silent provider
/// timing out after `deadline`. Returns the request id.
fn request_card_quotes(services: &Arc<RuntimeServices>, intent: &str, deadline: Duration) -> u64 {
	services.request_funding_quotes_within(
		intent,
		card_ask(None),
		deadline,
		Duration::from_mins(10),
	)
}

/// Wait until every provider answered session `intent`'s request.
fn all_answered(services: &Arc<RuntimeServices>, intent: &str) {
	shown_when(services, intent, |rows| {
		!rows.is_empty() &&
			rows.iter().all(|row| row.state != crate::platform::FundingQuoteState::Pending)
	});
}

/// The provider session `intent` was handed to.
fn started_with(services: &Arc<RuntimeServices>, intent: &str) -> Option<ProductId> {
	services.funding().get(intent).and_then(|session| session.provider_id)
}

// A user who continues before every quote is in starts on the best one once
// the last provider answered, not before; an armed request that already
// answered starts at once.
#[test]
fn a_session_starts_on_the_best_quote_once_every_row_answered() {
	let (services, _, intent) = auto_start_session();
	let request = request_card_quotes(&services, &intent, Duration::from_secs(1));
	services.start_funding_when_quoted(&intent, request + 1);
	services.start_funding_when_quoted(&intent, request);
	shown_when(&services, &intent, |rows| {
		rows.iter()
			.any(|row| matches!(row.state, crate::platform::FundingQuoteState::Quoted { .. }))
	});
	let while_one_pending = started_with(&services, &intent);
	let started = eventually(5, || started_with(&services, &intent).is_some());

	let (quoted, _, quoted_intent) = auto_start_session();
	let request = request_card_quotes(&quoted, &quoted_intent, Duration::from_millis(100));
	all_answered(&quoted, &quoted_intent);
	quoted.start_funding_when_quoted(&quoted_intent, request);

	assert_eq!(
		(
			while_one_pending,
			started,
			services
				.funding()
				.get(&intent)
				.and_then(|session| session.choice)
				.map(|choice| choice.quote.quote_id),
			eventually(5, || started_with(&quoted, &quoted_intent).is_some()),
		),
		(None, true, Some("q1".to_string()), true)
	);
}

// A new ask, a selection, or the user going back disarms the start, so a
// top-up never starts on its own once the user left the quotes.
#[test]
fn a_new_ask_a_selection_or_going_back_disarms_the_start() {
	let started_after = |disarm: &dyn Fn(&Arc<RuntimeServices>, &str)| {
		let (services, _, intent) = auto_start_session();
		let request = request_card_quotes(&services, &intent, Duration::from_millis(300));
		services.start_funding_when_quoted(&intent, request);
		disarm(&services, &intent);
		all_answered(&services, &intent);
		std::thread::sleep(Duration::from_millis(200));
		started_with(&services, &intent)
	};
	let same_card = crate::host_logic::funding_providers::FundingSelection {
		rail: v01::FundingRail::Card,
		asset: Some("EUR".to_string()),
		network: None,
		country: None,
		currency: None,
	};

	assert_eq!(
		(
			started_after(&|services, intent| {
				request_card_quotes(services, intent, Duration::from_millis(300));
			}),
			started_after(&|services, intent| {
				services.select_funding_options(intent, same_card.clone())
			}),
			started_after(&|services, intent| services.cancel_funding_auto_start(intent)),
		),
		(None, None, None)
	);
}

// A selection naming another route withdraws the quotes of the old one, so
// its rows stop coming back; one the ask already matches keeps them.
#[test]
fn a_selection_on_another_route_withdraws_the_quotes() {
	let (services, platform, intent) = auto_start_session();
	request_card_quotes(&services, &intent, Duration::from_millis(100));
	all_answered(&services, &intent);
	let select = |rail, asset: &str| {
		services.select_funding_options(
			&intent,
			crate::host_logic::funding_providers::FundingSelection {
				rail,
				asset: Some(asset.to_string()),
				network: None,
				country: None,
				currency: None,
			},
		);
		(
			services.funding_quotes().shown(&intent).is_some(),
			services.funding_quotes().list(&intent).is_some(),
			platform.withdrawn.lock().expect("withdrawn mutex poisoned").clone(),
		)
	};

	assert_eq!(
		(select(v01::FundingRail::Card, "EUR"), select(v01::FundingRail::Crypto, "USDC")),
		((true, true, vec![]), (false, false, vec![intent.clone()]))
	);
}

// The host asks why an amount cannot go ahead by session alone: the core
// reads the direction, the limits and the quote list it holds itself.
#[test]
fn an_amount_issue_is_read_by_session() {
	let (services, _, intent) = auto_start_session();
	let floor = crate::host_logic::funding_providers::FUNDING_MIN_AMOUNT;
	assert_eq!(
		(
			services.funding_amount_issue(&intent, floor - 1, None),
			services.funding_amount_issue(&intent, floor, None),
			services.funding_amount_issue("fs_unknown", 1, None),
		),
		(Some(crate::platform::FundingAmountIssue::BelowMinimum { min: floor }), None, None)
	);
}

// A selection is compared with the ask it would make, so reporting the
// same card selection again with a network keeps the running request, and a
// currency that changes the resolved fiat asset withdraws it.
#[test]
fn a_reselection_is_compared_as_the_ask_it_makes() {
	let (services, platform, intent) = auto_start_session();
	request_card_quotes(&services, &intent, Duration::from_millis(100));
	let card = |asset: Option<&str>, network: Option<&str>| {
		crate::host_logic::funding_providers::FundingSelection {
			rail: v01::FundingRail::Card,
			asset: asset.map(str::to_string),
			network: network.map(str::to_string),
			country: None,
			currency: None,
		}
	};
	let running =
		|services: &Arc<RuntimeServices>| services.funding_quotes().asked(&intent).is_some();
	services.select_funding_options(&intent, card(Some("EUR"), Some("polkadot")));
	let with_network = running(&services);
	services.select_funding_options(&intent, card(Some("USD"), None));
	let other_asset = running(&services);

	assert_eq!(
		(
			with_network,
			other_asset,
			platform.withdrawn.lock().expect("withdrawn mutex poisoned").len()
		),
		(true, false, 1)
	);
}

// The host asks for an amount only: the core builds the ask from the user's
// selection, an unchanged ask keeps its running request, and a new one
// replaces the list the old one left, so the list read back is always the
// current request's.
#[test]
fn quotes_are_asked_from_the_selection_and_only_the_current_list_is_read() {
	let services = funding_services();
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	let (answer, answered) = futures::channel::oneshot::channel();
	let platform = GatedFundingPlatform::new(&services, Some(answered));
	assert!(services.funding().install_feed(platform.clone()));
	assert!(services.funding().install_platform(platform.clone()));
	let opening = std::thread::spawn({
		let services = services.clone();
		move || {
			futures::executor::block_on(services.open_funding(
				None,
				new_intent(),
				v01::FundingDirection::In,
				Some(1_000),
			))
		}
	});
	let pushes = || platform.options.lock().expect("options mutex poisoned").clone();
	wait_until(|| !pushes().is_empty(), "options before the overlay");
	let intent = pushes()[0].0.clone();
	let unselected = services.request_selected_quotes(&intent, 1_000);
	services.select_funding_options(
		&intent,
		crate::host_logic::funding_providers::FundingSelection {
			rail: v01::FundingRail::Card,
			asset: Some("EUR".to_string()),
			network: Some("polkadot".to_string()),
			country: Some("DE".to_string()),
			currency: None,
		},
	);
	let zero = services.request_selected_quotes(&intent, 0);
	let first = services.request_selected_quotes(&intent, 1_000).expect("asked");
	let asked = services.funding_quotes().asked(&intent);
	let unchanged = services.request_selected_quotes(&intent, 1_000);
	shown_when(&services, &intent, |rows| {
		rows.iter()
			.any(|row| matches!(row.state, crate::platform::FundingQuoteState::Quoted { .. }))
	});
	let listed = services.funding_quotes().list(&intent).map(|list| list.request_id);
	let second = services.request_selected_quotes(&intent, 2_000).expect("asked");
	let after = services.funding_quotes().list(&intent).map(|list| list.request_id);
	answer
		.send(crate::platform::FundingPresentOutcome::Dismissed)
		.expect("overlay waiting");
	let _ = opening.join().expect("opening thread");

	assert_eq!(
		(unselected, zero, asked, unchanged, listed, second != first, after != Some(first)),
		(
			None,
			None,
			Some(v01::FundingQuoteAsk { country: Some("DE".to_string()), ..card_ask(None) }),
			Some(first),
			Some(first),
			true,
			true,
		)
	);
}

// A list says whether every provider answered.
#[test]
fn a_quote_list_is_complete_once_every_row_answered() {
	let (services, _, intent) = auto_start_session();
	request_card_quotes(&services, &intent, Duration::from_millis(200));
	shown_when(&services, &intent, |rows| {
		rows.iter()
			.any(|row| matches!(row.state, crate::platform::FundingQuoteState::Quoted { .. }))
	});
	let partial = services.funding_quotes().list(&intent).map(|list| list.complete);
	all_answered(&services, &intent);
	let full =
		eventually(5, || services.funding_quotes().list(&intent).is_some_and(|list| list.complete));
	assert_eq!((partial, full), (Some(false), true));
}

// The provider is handed the session's amount and the quote together, so a
// quote priced for another amount would leave it two answers to what the
// user pays. A session opened without an amount takes the one the user chose.
#[test]
fn a_quote_must_price_the_sessions_amount() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	let quoted_session = |amount| {
		let intent = futures::executor::block_on(services.open_funding(
			None,
			new_intent(),
			v01::FundingDirection::In,
			amount,
		))
		.expect("opened")
		.intent;
		answered_quotes(&services, &intent, card_ask(None), Duration::from_secs(5));
		let selected = futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			"q1",
		));
		(selected, services.funding().get(&intent).and_then(|session| session.amount))
	};

	assert_eq!(
		(quoted_session(Some(900)), quoted_session(None)),
		(
			(
				Err(crate::host_logic::funding::FundingSessionError::QuoteAmountMismatch {
					quote_id: "q1".to_string(),
					priced: 1_000,
					amount: 900,
				}),
				Some(900),
			),
			(Ok(true), Some(1_000)),
		)
	);
}

// A host that closes the quote list while a provider is still pricing ends
// its quotes mid ask. The worker must not stay held for it.
#[test]
fn ending_quotes_mid_ask_releases_the_worker() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	let ramp = ProductId::for_test("ramp.dot");
	services.request_funding_quotes_within(
		&intent,
		card_ask(None),
		Duration::from_mins(1),
		Duration::from_mins(10),
	);
	let mid_ask = eventually(5, || services.workers().count(&ramp) == 1);
	let pending = services
		.funding_quotes()
		.shown(&intent)
		.map(|rows| rows.into_iter().map(|row| row.state).collect::<Vec<_>>());

	services.funding_quotes().end(&intent);

	assert_eq!(
		(pending, mid_ask, eventually(5, || services.workers().count(&ramp) == 0)),
		(Some(vec![crate::platform::FundingQuoteState::Pending]), true, true)
	);
}

// Once a provider takes the session the others' answers can no longer be
// used, so the quotes still asked of them end and their workers are let go.
#[test]
fn quotes_in_flight_end_once_a_provider_takes_the_session() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let entry = |provider_id: &str| crate::host_logic::funding_providers::FundingProviderEntry {
		product_id: ProductId::for_test(provider_id),
		worker_manifest: Some(RAMP_MANIFEST.to_string()),
	};
	services.set_funding_providers(vec![entry("ramp.dot"), entry("other.dot")]);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	let other = ProductId::for_test("other.dot");
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	services.request_funding_quotes_within(
		&intent,
		card_ask(None),
		Duration::from_mins(1),
		Duration::from_mins(10),
	);
	shown_when(&services, &intent, |rows| {
		rows.iter()
			.any(|row| matches!(row.state, crate::platform::FundingQuoteState::Quoted { .. }))
	});
	let before_taken = services.workers().count(&other);

	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			"q1",
		))
		.expect("selected")
	);

	assert_eq!((before_taken, eventually(5, || services.workers().count(&other) == 0)), (1, true));
}

// Only providers whose routes carry the ask's rail are asked, and what their
// answers show is kept: one that refuses the user's country is marked
// unsupported there, and that survives a restart. A provider routing only
// crypto is not asked for a card quote.
#[test]
fn quotes_ask_providers_routing_the_rail_and_learn_what_they_serve() {
	let storage = stub_platform();
	let start = || {
		let services = funding_services_over(storage.clone());
		assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
			crate::platform::FundingPresentOutcome::Started,
		)));
		let feed = GatedFundingPlatform::new(&services, None);
		assert!(services.funding().install_feed(feed.clone()));
		let germany_only = RAMP_MANIFEST
			.replace(r#""assets":["EUR"]}"#, r#""assets":["EUR"],"countries":["DE"]}"#);
		let crypto_only =
			RAMP_MANIFEST.replace(r#"{"mode":"CARD","directions":["In"],"assets":["EUR"]},"#, "");
		services.set_funding_providers(vec![
			crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: ProductId::for_test("ramp.dot"),
				worker_manifest: Some(germany_only),
			},
			crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: ProductId::for_test("chain.dot"),
				worker_manifest: Some(crypto_only),
			},
		]);
		let intent = futures::executor::block_on(services.open_funding(
			None,
			new_intent(),
			v01::FundingDirection::In,
			Some(1_000),
		))
		.expect("opened")
		.intent;
		(services, feed, intent)
	};
	let first = start();
	let (services, intent) = (&first.0, &first.2);
	let refused = answer_asks(
		services,
		"ramp.dot",
		v01::FundingQuoteAnswer::Refused { reason: v01::FundingQuoteRefusal::CountryUnsupported },
	);
	let quoted = answer_quotes(services, "chain.dot", card_quote("q1"));
	answered_quotes(services, intent, card_ask(Some("US")), Duration::from_secs(5));
	// The candidates the overlay is handed in the session's options.
	type Started = (Arc<RuntimeServices>, Arc<GatedFundingPlatform>, String);
	let candidate = |(services, feed, intent): &Started, provider: &str| {
		services.send_funding_options(intent);
		let pushed = feed.options.lock().expect("options mutex poisoned").last().cloned();
		pushed.and_then(|(_, options)| {
			options
				.candidates
				.into_iter()
				.find(|candidate| candidate.provider_id == provider)
		})
	};
	let serves_card_eur = |started: &Started| {
		candidate(started, "chain.dot").is_some_and(|candidate| {
			candidate.routes.iter().any(|route| {
				route.rail == v01::FundingRail::Card && route.assets.contains(&"EUR".to_string())
			})
		})
	};
	let us_unsupported = |started: &Started| {
		candidate(started, "ramp.dot").is_some_and(|candidate| {
			candidate.unsupported ==
				vec![crate::host_logic::funding_providers::FundingUnsupported {
					rail: v01::FundingRail::Card,
					asset: "EUR".to_string(),
					country: Some("US".to_string()),
				}]
		})
	};
	let before_restart = (serves_card_eur(&first), us_unsupported(&first));
	// What the answers showed is saved in the background, and a restart reads
	// the saved records only once, so both have to be stored before it.
	for _ in 0..200 {
		let stored = futures::executor::block_on(
			storage.read_core_storage(CoreStorageKey::FundingSupport),
		)
		.ok()
		.flatten()
		.and_then(|bytes| {
			<Vec<crate::host_logic::funding_providers::LearnedSupport> as parity_scale_codec::Decode>::decode(
				&mut bytes.as_slice(),
			)
			.ok()
		});
		if stored.is_some_and(|records| records.len() == 1) {
			break;
		}
		std::thread::sleep(Duration::from_millis(10));
	}
	let restarted = start();
	let mut after_restart = (false, false);
	for _ in 0..200 {
		after_restart = (serves_card_eur(&restarted), us_unsupported(&restarted));
		if after_restart.1 {
			break;
		}
		std::thread::sleep(Duration::from_millis(10));
	}

	assert_eq!(
		(
			*refused.lock().expect("asks mutex poisoned"),
			*quoted.lock().expect("asks mutex poisoned"),
			before_restart,
			after_restart,
		),
		(1, 0, (false, true), (false, true))
	);
}

// What a provider's answer shows is written alongside what earlier runs
// stored, never over records the core has not read yet.
#[test]
fn learning_before_the_stored_records_load_keeps_them() {
	use crate::host_logic::funding_providers::LearnedSupport;
	let storage = stub_platform();
	let support = |provider_id: &str| LearnedSupport {
		provider_id: ProductId::for_test(provider_id),
		direction: v01::FundingDirection::In,
		rail: v01::FundingRail::Card,
		asset: "EUR".to_string(),
		network: None,
		country: None,
		asked: 1_000,
		supported: true,
		min: None,
		max: None,
		learned_at_ms: crate::unix_time::current_unix_millis(),
	};
	futures::executor::block_on(storage.write_core_storage(
		CoreStorageKey::FundingSupport,
		parity_scale_codec::Encode::encode(&vec![support("earlier.dot")]),
	))
	.expect("stored");
	let services = funding_services_over(storage.clone());

	services.learn_funding_support(support("now.dot"));

	let mut stored = Vec::new();
	for _ in 0..200 {
		stored =
			futures::executor::block_on(storage.read_core_storage(CoreStorageKey::FundingSupport))
				.ok()
				.flatten()
				.and_then(|bytes| {
					<Vec<LearnedSupport> as parity_scale_codec::Decode>::decode(
						&mut bytes.as_slice(),
					)
					.ok()
				})
				.unwrap_or_default()
				.into_iter()
				.map(|record| record.provider_id)
				.collect::<Vec<_>>();
		if stored.len() == 2 {
			break;
		}
		std::thread::sleep(Duration::from_millis(10));
	}
	stored.sort();
	assert_eq!(stored, ["earlier.dot", "now.dot"].map(ProductId::for_test));
}

/// Open an inbound session for `amount` and hand it to `ramp.dot`.
fn served_session(services: &Arc<RuntimeServices>, amount: u128) -> String {
	offer_provider(services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(amount),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&offer_test_quote(services, &intent, "ramp.dot")
		))
		.expect("selected")
	);
	intent
}

fn crediting(
	worker: &ProductRuntimeHost<RemoteAccountHolder>,
	intent: &str,
	top_up_id: [u8; 32],
	amount: u128,
) -> Result<(), CallError<truapi::versioned::funding_provider::HostFundingReportError>> {
	report_funding(
		worker,
		intent,
		v01::FundingUpdate::In(v01::FundingInboundUpdate::Crediting { top_up_id, amount }),
	)
}

fn not_started() -> CallError<truapi::versioned::funding_provider::HostFundingReportError> {
	CallError::Domain(truapi::versioned::funding_provider::HostFundingReportError::V1(
		v01::HostFundingReportError::NotStarted,
	))
}

// The core settles from the top-ups it saw the provider's worker start, so a
// worker cannot credit more than it started, or replay a top-up that settled
// an earlier session.
#[test]
fn a_provider_credits_only_what_it_started_for_the_session() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(services.install_top_up_platform(Arc::new(RecordingTopUpPlatform::default())));
	let earlier = served_session(&services, 600);
	let worker = provider_worker(&services, "ramp.dot");
	fund_top_up(&worker, &earlier, 600).expect("top-up accepted");
	let inflated = crediting(&worker, &earlier, [7; 32], 1_000);
	crediting(&worker, &earlier, [7; 32], 600).expect("crediting");
	report_funding(&worker, &earlier, v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered))
		.expect("delivered");
	let earlier_stage = wait_for_stage(&services, &earlier);
	let later = served_session(&services, 600);

	assert_eq!(
		(inflated, earlier_stage, crediting(&worker, &later, [7; 32], 600)),
		(
			Err(not_started()),
			Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 600 }),
			Err(not_started()),
		)
	);
}

// A user who cancels a bank top-up after sending the transfer still gets the
// money: the provider's top-up lands on the cancelled session, which opens
// again and is delivered from the claim like any other.
#[test]
fn a_transfer_that_arrives_after_a_cancel_is_still_delivered() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(services.install_top_up_platform(Arc::new(RecordingTopUpPlatform::default())));
	let intent = served_session(&services, 500);
	let worker = provider_worker(&services, "ramp.dot");
	for _ in 0..2 {
		futures::executor::block_on(services.cancel_funding(&intent)).expect("cancel");
	}
	let cancelled = services.funding().get(&intent).map(|session| session.wire_item());

	fund_top_up(&worker, &intent, 500).expect("top-up accepted");
	crediting(&worker, &intent, [7; 32], 500).expect("crediting");
	report_funding(&worker, &intent, v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered))
		.expect("delivered");

	assert_eq!(
		(cancelled, wait_for_stage(&services, &intent)),
		(
			Some(v01::HostFundingStatusSubscribeItem::Failed {
				reason: v01::FundingFailure::Cancelled
			}),
			Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 500 }),
		)
	);
}

// A provider cannot settle a session with a top-up that already settled
// another: starting it again under the same id is refused by the host, and
// the core keeps no record of it for the later session, whatever amount it
// asks, so naming it there is refused and nothing settles.
#[test]
fn a_settled_top_up_started_again_settles_nothing() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(services.install_top_up_platform(Arc::new(RecordingTopUpPlatform::default())));
	let earlier = served_session(&services, 1);
	let worker = provider_worker(&services, "ramp.dot");
	fund_top_up(&worker, &earlier, 1).expect("top-up accepted");
	crediting(&worker, &earlier, [7; 32], 1).expect("crediting");
	report_funding(&worker, &earlier, v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered))
		.expect("delivered");
	let earlier_stage = wait_for_stage(&services, &earlier);
	let later = served_session(&services, 1_000);

	let restarted = fund_top_up(&worker, &later, 1_000);
	let named = crediting(&worker, &later, [7; 32], 1_000);

	assert_eq!(
		(
			earlier_stage,
			restarted,
			named,
			services.funding().get(&later).map(|session| session.started),
			services.funding().get(&later).map(|session| session.is_terminal()),
		),
		(
			Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 1 }),
			Err(CallError::Domain(truapi::versioned::payment::HostPaymentTopUpError::V2(
				truapi::latest::HostPaymentTopUpError::AlreadyExists
			))),
			Err(not_started()),
			Some(Vec::new()),
			Some(false),
		)
	);
}

/// A top-up engine that does not know a top-up on the first read, as one
/// still catching up would, and reports it claimed after.
#[derive(Default)]
struct LateTopUpPlatform {
	reads: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl crate::platform::TopUpPlatform for LateTopUpPlatform {
	async fn top_up(
		&self,
		_product: &ProductContext,
		_request: truapi::latest::HostPaymentTopUpRequest,
	) -> Result<(), truapi::latest::HostPaymentTopUpError> {
		Ok(())
	}

	fn subscribe_top_up_status(
		&self,
		_product: &ProductContext,
		_id: crate::Bytes32,
	) -> futures::stream::BoxStream<
		'static,
		Result<
			truapi::latest::HostPaymentTopUpStatusSubscribeItem,
			truapi::latest::HostPaymentTopUpStatusSubscribeError,
		>,
	> {
		// The first read is the core checking the id is free before the
		// top-up starts; the second is the first read after it was named.
		let status = match self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
			0 | 1 => Err(v01::HostPaymentTopUpStatusSubscribeError::TopUpNotFound),
			_ => Ok(v01::HostPaymentTopUpStatusSubscribeItem::Claimed { finalized: true }),
		};
		Box::pin(futures::stream::iter([status]))
	}
}

// A top-up the host does not know right after the provider named it may
// only be slow to appear, so the core reads it again rather than failing a
// session whose funds are on their way.
#[test]
fn a_top_up_unknown_at_first_still_settles_once_claimed() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(services.install_top_up_platform(Arc::new(LateTopUpPlatform::default())));
	let intent = served_session(&services, 500);
	let worker = provider_worker(&services, "ramp.dot");
	fund_top_up(&worker, &intent, 500).expect("top-up accepted");
	crediting(&worker, &intent, [7; 32], 500).expect("crediting");
	report_funding(&worker, &intent, v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered))
		.expect("delivered");

	let mut stage = None;
	for _ in 0..300 {
		stage = services.funding().ended(&intent);
		if stage.is_some() {
			break;
		}
		std::thread::sleep(Duration::from_millis(10));
	}

	assert_eq!(stage, Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 500 }));
}

// A provider that never answers a cancel would hold the session and keep its
// worker running; the user asking again ends the session and lets the
// worker go.
#[test]
fn a_second_cancel_ends_the_session_and_releases_the_worker() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = served_session(&services, 500);
	let cancel = || futures::executor::block_on(services.cancel_funding(&intent)).expect("cancel");
	let held_count = |count| {
		eventually(5, || services.workers().count(&ProductId::for_test("ramp.dot")) == count)
	};
	let held = held_count(1);

	let first = cancel();
	let held_after_first = held_count(1);
	let second = cancel();

	assert_eq!(
		(
			held,
			first,
			held_after_first,
			second,
			held_count(0),
			services.funding().get(&intent).map(|session| session.wire_item()),
		),
		(
			true,
			CancelOutcome::Requested,
			true,
			CancelOutcome::Cancelled,
			true,
			Some(v01::HostFundingStatusSubscribeItem::Failed {
				reason: v01::FundingFailure::Cancelled
			}),
		)
	);
}

// Once money moved, the user's cancel travels to the provider and back: the
// provider answers with terms, the user accepts them in the host, the
// provider hears so, settles and ends the session, and its worker is let go.
// A second offer that lapses at once is declined on the core's clock, and the
// provider hears that too.
#[test]
fn a_cancel_after_money_moved_is_negotiated_with_the_provider() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let accepted = served_session(&services, 500);
	let lapsing = served_session(&services, 300);
	let worker = provider_worker(&services, "ramp.dot");
	let link = connect_provider(&services, "ramp.dot");
	link.answer_cancels([
		v01::FundingCancelAnswer::Offer { fee: 10, refund: 490, expires_at: None },
		v01::FundingCancelAnswer::Offer { fee: 0, refund: 300, expires_at: Some(1) },
	]);
	let assigned = link.calls(2).len();
	let cancel = |intent: &str| {
		futures::executor::block_on(services.cancel_funding(intent)).expect("cancel")
	};
	let received = v01::FundingUpdate::In(v01::FundingInboundUpdate::PaymentReceived {
		finalized: true,
		mismatch: None,
	});
	report_funding(&worker, &accepted, received.clone()).expect("received");
	report_funding(&worker, &lapsing, received).expect("received");

	let asked = cancel(&accepted);
	let offered = wait_for_session(&services, &accepted, |session| {
		matches!(session.cancel, Some(FundingCancel::Offered { .. }))
	})
	.and_then(|session| session.cancel);
	let answer = futures::executor::block_on(services.confirm_funding_cancel(
		&accepted,
		Some(crate::host_logic::funding::CancelTerms { fee: 10, refund: 490 }),
	))
	.expect("confirm");
	link.calls(4);
	report_funding(
		&worker,
		&accepted,
		v01::FundingUpdate::Failed { reason: v01::FundingFailure::Refunded },
	)
	.expect("settled");

	cancel(&lapsing);
	let calls = link.calls(6);
	let lapsed = wait_for_session(&services, &lapsing, |session| session.cancel.is_none())
		.map(|session| session.cancel);

	assert_eq!(
		(
			assigned,
			asked,
			offered,
			answer,
			calls[2..].to_vec(),
			services.funding().ended(&accepted),
			lapsed,
			futures::executor::block_on(services.confirm_funding_cancel(&lapsing, None))
				.expect("confirm"),
			services.workers().count(&ProductId::for_test("ramp.dot")),
		),
		(
			2,
			CancelOutcome::Requested,
			Some(FundingCancel::Offered { fee: 10, refund: 490, expires_at: None }),
			CancelConfirmation::Accepted,
			vec![
				ProviderCallSeen::Cancel(accepted.clone()),
				ProviderCallSeen::Settle(
					accepted.clone(),
					v01::FundingCancelDecision::Accepted { fee: 10, refund: 490 },
				),
				ProviderCallSeen::Cancel(lapsing.clone()),
				ProviderCallSeen::Settle(lapsing.clone(), v01::FundingCancelDecision::Declined),
			],
			Some(v01::HostFundingStatusSubscribeItem::Failed {
				reason: v01::FundingFailure::Refunded
			}),
			Some(None),
			CancelConfirmation::NoOffer,
			1,
		)
	);
}

// Before money moved the provider stops, and the core ends the session. A
// cancel asked while no worker was connected reaches the worker when it
// connects, after the session it is about.
#[test]
fn a_cancel_waits_for_the_provider_to_connect() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = served_session(&services, 500);
	let asked = futures::executor::block_on(services.cancel_funding(&intent)).expect("cancel");
	let link = Arc::new(ScriptedProviderLink::default());
	link.answer_cancels([v01::FundingCancelAnswer::Stopped]);
	services.funding().link(&ProductId::for_test("ramp.dot"), link.clone());
	services.funding().connected(&ProductId::for_test("ramp.dot"));

	let calls = link.calls(2);
	let ended = wait_for_session(&services, &intent, |session| session.is_terminal())
		.map(|session| session.wire_item());

	assert_eq!(
		(
			asked,
			calls
				.into_iter()
				.map(|call| matches!(call, ProviderCallSeen::Assign(_)))
				.collect::<Vec<_>>(),
			ended
		),
		(
			CancelOutcome::Requested,
			vec![true, false],
			Some(v01::HostFundingStatusSubscribeItem::Failed {
				reason: v01::FundingFailure::Cancelled
			}),
		)
	);
}

/// An overlay in which the user picks `ramp.dot` and then closes without
/// starting.
struct SelectThenCloseFundingPlatform {
	services: std::sync::OnceLock<std::sync::Weak<RuntimeServices>>,
	db: crate::store::Db,
	/// Whether the session was stored while the overlay was still up.
	stored_while_up: Mutex<Option<bool>>,
}

#[async_trait::async_trait]
impl crate::platform::FundingPlatform for SelectThenCloseFundingPlatform {
	async fn present_funding(
		&self,
		_product: Option<&ProductContext>,
		session: crate::platform::FundingPresentation,
	) -> Result<crate::platform::FundingPresentOutcome, truapi::latest::GenericError> {
		let services = self.services.get().and_then(std::sync::Weak::upgrade).expect("services");
		assert!(
			services
				.select_funding_provider(
					&session.intent,
					&ProductId::for_test("ramp.dot"),
					&offer_test_quote(&services, &session.intent, "ramp.dot"),
				)
				.await
				.expect("selected")
		);
		let stored = super::funding::stored_sessions(&self.db)
			.await
			.iter()
			.any(|stored| stored.intent == session.intent);
		*self.stored_while_up.lock().expect("stored mutex poisoned") = Some(stored);
		Ok(crate::platform::FundingPresentOutcome::Dismissed)
	}

	async fn present_provider_frame(
		&self,
		_provider: &ProductContext,
		_intent: String,
		_target: truapi::latest::FundingFrameTarget,
	) -> Result<truapi::latest::FundingFrameOutcome, truapi::latest::GenericError> {
		Ok(truapi::latest::FundingFrameOutcome::Closed)
	}

	fn close_provider_frame(&self, _provider: &ProductContext, _intent: String) {}

	fn provider_frame_requested(&self, _provider: &ProductContext, _intent: String) {}
}

// A provider chosen in the overlay may start work before the overlay closes,
// so closing it does not drop the session from under the provider: the
// session is stored from the choice on, runs as started, and the provider is
// asked to stop.
#[test]
fn closing_the_overlay_after_choosing_a_provider_keeps_the_session_and_asks_it_to_stop() {
	let db = crate::store::open_memory_core_db();
	let services = funding_services_on(&db, Spawner::for_test());
	let platform = Arc::new(SelectThenCloseFundingPlatform {
		services: std::sync::OnceLock::new(),
		db,
		stored_while_up: Mutex::new(None),
	});
	assert!(platform.services.set(Arc::downgrade(&services)).is_ok());
	assert!(services.funding().install_platform(platform.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);

	let opened = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		None,
	))
	.map(|session| session.intent);
	let kept = opened.as_ref().ok().and_then(|intent| services.funding().get(intent));

	assert_eq!(
		(
			*platform.stored_while_up.lock().expect("stored mutex poisoned"),
			kept.as_ref().map(|session| (session.is_terminal(), session.cancel.clone())),
		),
		(Some(true), Some((false, Some(FundingCancel::Requested))))
	);
}

#[derive(Default)]
struct RecordingTopUpPlatform {
	started: Mutex<Vec<(String, truapi::latest::HostPaymentTopUpRequest)>>,
	followed: Mutex<Vec<(String, [u8; 32])>>,
}

#[async_trait::async_trait]
impl crate::platform::TopUpPlatform for RecordingTopUpPlatform {
	async fn top_up(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostPaymentTopUpRequest,
	) -> Result<(), truapi::latest::HostPaymentTopUpError> {
		let mut started = self.started.lock().expect("started mutex poisoned");
		if started.iter().any(|(_, held)| held.id == request.id) {
			return Err(truapi::latest::HostPaymentTopUpError::AlreadyExists);
		}
		started.push((product.product_id.to_string(), request));
		Ok(())
	}

	fn subscribe_top_up_status(
		&self,
		product: &ProductContext,
		id: crate::Bytes32,
	) -> futures::stream::BoxStream<
		'static,
		Result<
			truapi::latest::HostPaymentTopUpStatusSubscribeItem,
			truapi::latest::HostPaymentTopUpStatusSubscribeError,
		>,
	> {
		let started = self
			.started
			.lock()
			.expect("started mutex poisoned")
			.iter()
			.any(|(_, held)| held.id == id);
		if !started {
			return Box::pin(futures::stream::iter([Err(
				v01::HostPaymentTopUpStatusSubscribeError::TopUpNotFound,
			)]));
		}
		self.followed
			.lock()
			.expect("followed mutex poisoned")
			.push((product.product_id.to_string(), id));
		Box::pin(futures::stream::iter([
			Ok(v01::HostPaymentTopUpStatusSubscribeItem::Claiming),
			Ok(v01::HostPaymentTopUpStatusSubscribeItem::Claimed { finalized: true }),
		]))
	}
}

fn top_up(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	amount: u128,
	source: v01::PaymentTopUpSource,
) -> Result<
	truapi::versioned::payment::HostPaymentTopUpResponse,
	CallError<truapi::versioned::payment::HostPaymentTopUpError>,
> {
	futures::executor::block_on(truapi::api::Payment::top_up(
		host,
		&CallContext::default(),
		truapi::versioned::payment::HostPaymentTopUpRequest::V2(
			truapi::latest::HostPaymentTopUpRequest {
				into: None,
				amount,
				source,
				id: [7; 32],
				funding: None,
			},
		),
	))
}

/// A provider's worker starting a top-up under id `[7; 32]` for funding
/// session `intent`.
fn fund_top_up(
	worker: &ProductRuntimeHost<RemoteAccountHolder>,
	intent: &str,
	amount: u128,
) -> Result<
	truapi::versioned::payment::HostPaymentTopUpResponse,
	CallError<truapi::versioned::payment::HostPaymentTopUpError>,
> {
	futures::executor::block_on(truapi::api::Payment::top_up(
		worker,
		&CallContext::default(),
		truapi::versioned::payment::HostPaymentTopUpRequest::V2(
			truapi::latest::HostPaymentTopUpRequest {
				into: None,
				amount,
				source: product_account_source(),
				id: [7; 32],
				funding: Some(intent.to_string()),
			},
		),
	))
}

fn product_account_source() -> v01::PaymentTopUpSource {
	v01::PaymentTopUpSource::ProductAccount { derivation_index: v01::DerivationIndex::Index(0) }
}

fn paired_top_up_host(
	result: crate::host_internal::sso_messages::PaymentTopUpResponse,
) -> (ProductRuntimeHost<RemoteAccountHolder>, Arc<StubPlatform>) {
	let session = sso_session_info();
	let platform = Arc::new(StubPlatform {
		sso_response_script: Some(sso_success_response_script(
			&session,
			RemoteMessage {
				message_id: "wallet-top-up".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::PaymentTopUpResponse(Response {
					responding_to: "top-up".to_string(),
					payload: result,
				})),
			},
		)),
		..Default::default()
	});
	let host = ProductRuntimeHost::new(
		platform.clone(),
		runtime_config("wallet.dot"),
		crate::Spawner::for_test(),
	);
	install_pairing_session(&host, session);
	(host, platform)
}

/// A paired wallet may predate v0.2, so without a funding session the
/// authority receives the v0.1 request every wallet decodes.
#[test]
fn a_top_up_without_an_installed_engine_reaches_the_paired_authority() {
	let (host, platform) = paired_top_up_host(Ok(()));
	top_up(&host, 1_000, product_account_source()).expect("top-up accepted");
	let message = submitted_remote_message(&platform, &sso_session_info());
	let RemoteMessageData::V1(v1::RemoteMessage::PaymentTopUpRequest(request)) = message.data
	else {
		panic!("expected authority top-up request");
	};
	assert_eq!(request.calling_product_id, ProductId::for_test("wallet.dot"));
	let truapi::versioned::payment::HostPaymentTopUpRequest::V1(payload) = &request.payload else {
		panic!("a paired wallet must receive the v0.1 request");
	};
	assert_eq!(payload.amount, 1_000);
	assert_eq!(payload.id, [7; 32]);
	assert_eq!(payload.source, product_account_source());
}

// Without an installed engine, source validation belongs to the funding
// authority. Its typed refusal survives the paired boundary.
#[test]
fn a_top_up_preserves_the_authoritys_invalid_source_refusal() {
	let sources = [
		v01::PaymentTopUpSource::Coins { sr25519_secret_keys: Vec::new() },
		v01::PaymentTopUpSource::PrivateKey { sr25519_secret_key: [0xff; 64] },
		v01::PaymentTopUpSource::Coins { sr25519_secret_keys: vec![[0xff; 64]] },
	];
	let refused = sources.map(|source| {
		let (host, _) =
			paired_top_up_host(Err(crate::host_internal::sso_messages::PaymentTopUpError(
				v01::HostPaymentTopUpError::InvalidSource,
			)));
		top_up(&host, 1_000, source)
	});
	let invalid = || {
		Err(CallError::Domain(truapi::versioned::payment::HostPaymentTopUpError::V2(
			truapi::latest::HostPaymentTopUpError::InvalidSource,
		)))
	};
	assert_eq!(refused, [invalid(), invalid(), invalid()]);
}

#[test]
fn a_top_up_reaches_the_host_engine_scoped_to_its_product() {
	let services = payment_services();
	let engine = Arc::new(RecordingTopUpPlatform::default());
	assert!(services.install_top_up_platform(engine.clone()));
	top_up(&payment_host(&services, "wallet.dot", true), 1_000, product_account_source())
		.expect("top-up accepted");
	let started = engine.started.lock().expect("started mutex poisoned").clone();
	let host_id = started[0].1.id;
	assert_ne!(host_id, [7; 32]);
	assert_eq!(
		started.as_slice(),
		[(
			"wallet.dot".to_string(),
			truapi::latest::HostPaymentTopUpRequest {
				into: None,
				amount: 1_000,
				source: product_account_source(),
				id: host_id,
				funding: None,
			},
		)]
	);
}

#[test]
fn a_top_up_from_an_unusable_source_is_refused_before_the_host_sees_it() {
	let services = payment_services();
	let engine = Arc::new(RecordingTopUpPlatform::default());
	assert!(services.install_top_up_platform(engine.clone()));
	let host = payment_host(&services, "wallet.dot", true);
	let sources = [
		v01::PaymentTopUpSource::Coins { sr25519_secret_keys: Vec::new() },
		v01::PaymentTopUpSource::PrivateKey { sr25519_secret_key: [0xff; 64] },
		v01::PaymentTopUpSource::Coins { sr25519_secret_keys: vec![[0xff; 64]] },
	];
	let refused = sources.map(|source| top_up(&host, 1_000, source));
	let invalid = || {
		Err(CallError::Domain(truapi::versioned::payment::HostPaymentTopUpError::V2(
			truapi::latest::HostPaymentTopUpError::InvalidSource,
		)))
	};
	assert_eq!(
		(refused, engine.started.lock().expect("started mutex poisoned").len()),
		([invalid(), invalid(), invalid()], 0),
	);
}

#[test]
fn top_up_status_is_forwarded_from_the_host_engine() {
	let services = payment_services();
	let engine = Arc::new(RecordingTopUpPlatform::default());
	assert!(services.install_top_up_platform(engine.clone()));
	let host = payment_host(&services, "wallet.dot", true);
	top_up(&host, 1_000, product_account_source()).expect("top-up accepted");
	let host_id = engine.started.lock().expect("started mutex poisoned")[0].1.id;

	let statuses = futures::executor::block_on(
		futures::executor::block_on(truapi::api::Payment::top_up_status_subscribe(
			&host,
			&CallContext::default(),
			truapi::versioned::payment::HostPaymentTopUpStatusSubscribeRequest::V1(
				v01::HostPaymentTopUpStatusSubscribeRequest { id: [7; 32] },
			),
		))
		.collect::<Vec<_>>(),
	);

	assert_eq!(
		(statuses, engine.followed.lock().expect("followed mutex poisoned").clone()),
		(
			vec![
				Ok(truapi::versioned::payment::HostPaymentTopUpStatusSubscribeItem::V1(
					v01::HostPaymentTopUpStatusSubscribeItem::Claiming
				)),
				Ok(truapi::versioned::payment::HostPaymentTopUpStatusSubscribeItem::V1(
					v01::HostPaymentTopUpStatusSubscribeItem::Claimed { finalized: true }
				)),
			],
			vec![("wallet.dot".to_string(), host_id)]
		)
	);
}

#[test]
fn a_top_up_needs_a_session() {
	let services = payment_services();
	assert!(services.install_top_up_platform(Arc::new(RecordingTopUpPlatform::default())));

	assert_eq!(
		top_up(&payment_host(&services, "wallet.dot", false), 1_000, product_account_source()),
		Err(CallError::Denied)
	);
}

#[derive(Default)]
struct RecordingPaymentPlatform {
	requested: Mutex<Vec<(String, truapi::latest::HostPaymentRequest)>>,
	followed: Mutex<Vec<(String, [u8; 32])>>,
}

#[async_trait::async_trait]
impl crate::platform::PaymentPlatform for RecordingPaymentPlatform {
	async fn request_payment(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostPaymentRequest,
	) -> Result<(), truapi::latest::HostPaymentError> {
		self.requested
			.lock()
			.expect("requested mutex poisoned")
			.push((product.product_id.to_string(), request));
		Ok(())
	}

	fn subscribe_payment_status(
		&self,
		product: &ProductContext,
		id: crate::Bytes32,
	) -> futures::stream::BoxStream<
		'static,
		Result<
			truapi::latest::HostPaymentStatusSubscribeItem,
			truapi::latest::HostPaymentStatusSubscribeError,
		>,
	> {
		self.followed
			.lock()
			.expect("followed mutex poisoned")
			.push((product.product_id.to_string(), id));
		Box::pin(futures::stream::iter([
			Ok(v01::HostPaymentStatusSubscribeItem::Processing),
			Ok(v01::HostPaymentStatusSubscribeItem::ClaimedPartially { actual_claimed: 600 }),
		]))
	}
}

fn payment_request() -> truapi::latest::HostPaymentRequest {
	truapi::latest::HostPaymentRequest {
		from: None,
		amount: 1_000,
		destination: [3; 32],
		id: [9; 32],
		funding: None,
	}
}

fn request_payment(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Result<
	truapi::versioned::payment::HostPaymentResponse,
	CallError<truapi::versioned::payment::HostPaymentError>,
> {
	futures::executor::block_on(truapi::api::Payment::request(
		host,
		&CallContext::default(),
		truapi::versioned::payment::HostPaymentRequest::V2(payment_request()),
	))
}

fn follow_payment(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Vec<
	Result<
		truapi::versioned::payment::HostPaymentStatusSubscribeItem,
		CallError<truapi::versioned::payment::HostPaymentStatusSubscribeError>,
	>,
> {
	futures::executor::block_on(
		futures::executor::block_on(truapi::api::Payment::status_subscribe(
			host,
			&CallContext::default(),
			truapi::versioned::payment::HostPaymentStatusSubscribeRequest::V1(
				v01::HostPaymentStatusSubscribeRequest { id: [9; 32] },
			),
		))
		.collect::<Vec<_>>(),
	)
}

// The host owns the approval sheet and the transfer; core hands it the
// request under the id the host sees for it, follows the payment under that
// same id, and relays the status the host reports, a partial payment included.
#[test]
fn a_payment_reaches_the_host_engine_and_its_status_is_relayed() {
	let services = payment_services();
	let engine = Arc::new(RecordingPaymentPlatform::default());
	assert!(services.install_payment_platform(engine.clone()));
	let host = payment_host(&services, "wallet.dot", true);

	let requested = request_payment(&host);
	let statuses = follow_payment(&host);
	let followed = engine.followed.lock().expect("followed mutex poisoned").clone();
	let host_id = followed[0].1;
	assert_ne!(host_id, payment_request().id);
	assert_eq!(
		(
			requested,
			statuses,
			engine.requested.lock().expect("requested mutex poisoned").clone(),
			followed,
		),
		(
			Ok(truapi::versioned::payment::HostPaymentResponse::V2),
			vec![
				Ok(truapi::versioned::payment::HostPaymentStatusSubscribeItem::V1(
					v01::HostPaymentStatusSubscribeItem::Processing
				)),
				Ok(truapi::versioned::payment::HostPaymentStatusSubscribeItem::V1(
					v01::HostPaymentStatusSubscribeItem::ClaimedPartially { actual_claimed: 600 }
				)),
			],
			vec![(
				"wallet.dot".to_string(),
				truapi::latest::HostPaymentRequest { id: host_id, ..payment_request() }
			)],
			vec![("wallet.dot".to_string(), host_id)],
		)
	);
}

// A host cannot mix up two products' payments, even when both chose the
// same id: each reaches the host under its own.
#[test]
fn two_products_naming_one_id_reach_the_host_under_different_ids() {
	let services = payment_services();
	let engine = Arc::new(RecordingPaymentPlatform::default());
	assert!(services.install_payment_platform(engine.clone()));
	follow_payment(&payment_host(&services, "wallet.dot", true));
	follow_payment(&payment_host(&services, "shop.dot", true));

	let followed = engine.followed.lock().expect("followed mutex poisoned").clone();
	assert_ne!(followed[0].1, followed[1].1);
}

// Payments move the user's balance, so a product without a session cannot
// reach the host's payments.
#[test]
fn no_product_pays_or_follows_payments_without_a_session() {
	let services = payment_services();
	let engine = Arc::new(RecordingPaymentPlatform::default());
	assert!(services.install_payment_platform(engine.clone()));
	let signed_out = payment_host(&services, "wallet.dot", false);

	assert_eq!(
		(
			request_payment(&signed_out),
			follow_payment(&signed_out),
			engine.requested.lock().expect("requested mutex poisoned").len(),
			engine.followed.lock().expect("followed mutex poisoned").len(),
		),
		(Err(CallError::Denied), vec![Err(CallError::Denied)], 0, 0)
	);
}

/// A balance view sharing one balance with every product but `private.dot`,
/// and the products it was asked for.
#[derive(Default)]
struct RecordingBalancePlatform {
	asked: Mutex<Vec<(String, Option<u32>)>>,
}

impl crate::platform::BalancePlatform for RecordingBalancePlatform {
	fn subscribe_balance(
		&self,
		product: &crate::platform::ProductContext,
		purse: Option<u32>,
	) -> futures::stream::BoxStream<
		'static,
		Result<v01::HostPaymentBalanceSubscribeItem, v01::HostPaymentBalanceSubscribeError>,
	> {
		self.asked
			.lock()
			.expect("asked mutex poisoned")
			.push((product.product_id.to_string(), purse));
		let shared = if product.product_id.as_str() == "private.dot" {
			Err(v01::HostPaymentBalanceSubscribeError::PermissionDenied)
		} else {
			Ok(v01::HostPaymentBalanceSubscribeItem { available: 4_000_000 })
		};
		futures::stream::iter([shared]).boxed()
	}
}

fn first_balance(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Option<
	Result<
		v01::HostPaymentBalanceSubscribeItem,
		CallError<truapi::versioned::payment::HostPaymentBalanceSubscribeError>,
	>,
> {
	futures::executor::block_on(
		futures::executor::block_on(truapi::api::Payment::balance_subscribe(
			host,
			&CallContext::default(),
			truapi::versioned::payment::HostPaymentBalanceSubscribeRequest::V1(
				v01::HostPaymentBalanceSubscribeRequest { purse: None },
			),
		))
		.next(),
	)
	.map(|item| {
		item.map(|truapi::versioned::payment::HostPaymentBalanceSubscribeItem::V1(item)| item)
	})
}

// A product sees the balance the host shares with it, the host can refuse
// one product, a product without a session is refused before the host is
// asked, and a host with no balance view answers Unsupported.
#[test]
fn the_balance_comes_from_the_host_for_each_product() {
	let services = payment_services();
	let unsupported = first_balance(&payment_host(&services, "wallet.dot", true));
	let platform = Arc::new(RecordingBalancePlatform::default());
	assert!(services.install_balance_platform(platform.clone()));
	let shared = first_balance(&payment_host(&services, "wallet.dot", true));
	let refused = first_balance(&payment_host(&services, "private.dot", true));
	let no_session = first_balance(&payment_host(&services, "wallet.dot", false));

	let denied = |error| {
		CallError::Domain(truapi::versioned::payment::HostPaymentBalanceSubscribeError::V1(error))
	};
	assert_eq!(
		(
			unsupported,
			shared,
			refused,
			no_session,
			platform.asked.lock().expect("asked mutex poisoned").clone()
		),
		(
			Some(Err(CallError::Unsupported)),
			Some(Ok(v01::HostPaymentBalanceSubscribeItem { available: 4_000_000 })),
			Some(Err(denied(v01::HostPaymentBalanceSubscribeError::PermissionDenied))),
			Some(Err(CallError::Denied)),
			vec![("wallet.dot".to_string(), None), ("private.dot".to_string(), None)],
		)
	);
}

// A product sees the balance only once the user lets it: a refusal answers
// PermissionDenied, and the host's balance view is never asked.
#[test]
fn the_balance_needs_the_users_permission_before_the_host_is_asked() {
	let platform = Arc::new(crate::test_support::StubPlatform {
		remote_permission_denied: true,
		..Default::default()
	});
	let services = payment_services_over(platform.clone());
	let balance = Arc::new(RecordingBalancePlatform::default());
	assert!(services.install_balance_platform(balance.clone()));

	let refused = first_balance(&payment_host(&services, "wallet.dot", true));

	assert_eq!(
		(
			refused,
			balance.asked.lock().expect("asked mutex poisoned").len(),
			platform
				.remote_permission_requests
				.lock()
				.expect("requests mutex poisoned")
				.clone(),
		),
		(
			Some(Err(CallError::Domain(
				truapi::versioned::payment::HostPaymentBalanceSubscribeError::V1(
					v01::HostPaymentBalanceSubscribeError::PermissionDenied,
				),
			))),
			0,
			vec![v01::RemotePermissionRequest { permission: v01::RemotePermission::BalanceAccess }],
		)
	);
}

/// A balance view whose pushes the test drives.
struct PushedBalancePlatform(
	Mutex<
		Option<
			futures::channel::mpsc::UnboundedReceiver<
				Result<v01::HostPaymentBalanceSubscribeItem, v01::HostPaymentBalanceSubscribeError>,
			>,
		>,
	>,
);

impl crate::platform::BalancePlatform for PushedBalancePlatform {
	fn subscribe_balance(
		&self,
		_product: &crate::platform::ProductContext,
		_purse: Option<u32>,
	) -> futures::stream::BoxStream<
		'static,
		Result<v01::HostPaymentBalanceSubscribeItem, v01::HostPaymentBalanceSubscribeError>,
	> {
		self.0
			.lock()
			.expect("pushes mutex poisoned")
			.take()
			.expect("one subscription")
			.boxed()
	}
}

// A host pushes a purse's balance to every product following it, so the core
// checks the product's balance access again before each push: once the user
// revokes it, the stream ends with PermissionDenied and later balances never
// reach the product.
#[test]
fn a_revoked_balance_access_ends_the_balance_stream() {
	let services = payment_services();
	let (push, pushes) = futures::channel::mpsc::unbounded();
	assert!(
		services
			.install_balance_platform(Arc::new(PushedBalancePlatform(Mutex::new(Some(pushes)))))
	);
	let host = payment_host(&services, "wallet.dot", true);
	let balance_access = || {
		PermissionAuthorizationRequest::Remote(v01::RemotePermissionRequest {
			permission: v01::RemotePermission::BalanceAccess,
		})
	};
	futures::executor::block_on(host.connection.set_permission_authorization_status(
		balance_access(),
		PermissionAuthorizationStatus::Authorized,
	))
	.expect("grant stored");
	let mut balances = futures::executor::block_on(truapi::api::Payment::balance_subscribe(
		&host,
		&CallContext::default(),
		truapi::versioned::payment::HostPaymentBalanceSubscribeRequest::V1(
			v01::HostPaymentBalanceSubscribeRequest { purse: None },
		),
	));
	let mut next = || {
		futures::executor::block_on(balances.next()).map(|item| {
			item.map(|truapi::versioned::payment::HostPaymentBalanceSubscribeItem::V1(item)| {
				item.available
			})
		})
	};

	push.unbounded_send(Ok(v01::HostPaymentBalanceSubscribeItem { available: 7 }))
		.expect("pushed");
	let while_granted = next();
	futures::executor::block_on(host.connection.set_permission_authorization_status(
		balance_access(),
		PermissionAuthorizationStatus::Denied,
	))
	.expect("revocation stored");
	push.unbounded_send(Ok(v01::HostPaymentBalanceSubscribeItem { available: 8 }))
		.expect("pushed");
	push.unbounded_send(Ok(v01::HostPaymentBalanceSubscribeItem { available: 9 }))
		.expect("pushed");
	let after_revoking = next();
	let after_the_end = next();

	assert_eq!(
		(while_granted, after_revoking, after_the_end),
		(
			Some(Ok(7)),
			Some(Err(CallError::Domain(
				truapi::versioned::payment::HostPaymentBalanceSubscribeError::V1(
					v01::HostPaymentBalanceSubscribeError::PermissionDenied,
				),
			))),
			None,
		)
	);
}

/// A payment engine whose user never has enough.
struct ShortPaymentPlatform;

#[async_trait::async_trait]
impl crate::platform::PaymentPlatform for ShortPaymentPlatform {
	async fn request_payment(
		&self,
		_product: &ProductContext,
		_request: truapi::latest::HostPaymentRequest,
	) -> Result<(), truapi::latest::HostPaymentError> {
		Err(truapi::latest::HostPaymentError::InsufficientBalance)
	}

	fn subscribe_payment_status(
		&self,
		_product: &ProductContext,
		_id: crate::Bytes32,
	) -> futures::stream::BoxStream<
		'static,
		Result<
			truapi::latest::HostPaymentStatusSubscribeItem,
			truapi::latest::HostPaymentStatusSubscribeError,
		>,
	> {
		Box::pin(futures::stream::empty())
	}
}

// A short balance is the balance's business: a product that may not see the
// balance learns only that the payment was refused, and asking does not
// prompt the user.
#[test]
fn a_short_balance_reads_as_a_refusal_unless_the_product_may_see_it() {
	let platform = Arc::new(crate::test_support::StubPlatform::default());
	let services = payment_services_over(platform.clone());
	assert!(services.install_payment_platform(Arc::new(ShortPaymentPlatform)));
	let host = payment_host(&services, "wallet.dot", true);

	let without_access = request_payment(&host);
	futures::executor::block_on(host.connection.set_permission_authorization_status(
		PermissionAuthorizationRequest::Remote(v01::RemotePermissionRequest {
			permission: v01::RemotePermission::BalanceAccess,
		}),
		PermissionAuthorizationStatus::Authorized,
	))
	.expect("grant stored");
	let with_access = request_payment(&host);

	let refused =
		|error| CallError::Domain(truapi::versioned::payment::HostPaymentError::V2(error));
	assert_eq!(
		(
			without_access,
			with_access,
			platform
				.remote_permission_requests
				.lock()
				.expect("requests mutex poisoned")
				.len(),
		),
		(
			Err(refused(truapi::latest::HostPaymentError::Rejected)),
			Err(refused(truapi::latest::HostPaymentError::InsufficientBalance)),
			0,
		)
	);
}

// Nothing to claim is not a top-up: the host never sees it.
#[test]
fn a_top_up_of_nothing_is_refused_before_the_host_sees_it() {
	let services = payment_services();
	let engine = Arc::new(RecordingTopUpPlatform::default());
	assert!(services.install_top_up_platform(engine.clone()));

	let refused = top_up(&payment_host(&services, "wallet.dot", true), 0, product_account_source());

	assert_eq!(
		(refused, engine.started.lock().expect("started mutex poisoned").len()),
		(
			Err(CallError::Domain(truapi::versioned::payment::HostPaymentTopUpError::V2(
				truapi::latest::HostPaymentTopUpError::InvalidAmount,
			))),
			0,
		)
	);
}

// Paying nothing is not a payment: the user is never asked to approve it.
#[test]
fn a_payment_of_nothing_is_refused_before_the_host_sees_it() {
	let services = payment_services();
	let engine = Arc::new(RecordingPaymentPlatform::default());
	assert!(services.install_payment_platform(engine.clone()));
	let host = payment_host(&services, "wallet.dot", true);

	let refused = futures::executor::block_on(truapi::api::Payment::request(
		&host,
		&CallContext::default(),
		truapi::versioned::payment::HostPaymentRequest::V2(truapi::latest::HostPaymentRequest {
			amount: 0,
			..payment_request()
		}),
	));

	assert_eq!(
		(refused, engine.requested.lock().expect("requested mutex poisoned").len()),
		(
			Err(CallError::Domain(truapi::versioned::payment::HostPaymentError::V2(
				truapi::latest::HostPaymentError::InvalidAmount,
			))),
			0,
		)
	);
}

#[test]
fn a_docked_card_is_screened_like_a_posted_custom_message() {
	let (host_config, _) = runtime_config("chat.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let platform: Arc<dyn Platform> = stub_platform();
	let services = RuntimeServices::new(
		platform.clone(),
		host_config.host.host_info.clone(),
		host_config.stack.clone(),
		Spawner::for_test(),
	);
	let chat_platform = Arc::new(RecordingChatPlatform::default());
	let pairing_host = PairingHost::new(services.clone(), host_config);
	let mut adapters = crate::host_core::ConnectionAdapters::from_services(&services);
	adapters.chat_platform = Some(chat_platform.clone());
	let host = ProductRuntimeHost::from_services(
		services,
		adapters,
		pairing_host.accounts().clone(),
		pairing_host.session().clone(),
		product,
	);
	install_pairing_session(&host, session_info());
	let created = futures::executor::block_on(Chat::create_room(
		&host,
		&CallContext::default(),
		HostChatCreateRoomRequest::V2(v02::HostChatCreateRoomRequest {
			room_id_source: "room".to_string(),
			name: "Room".to_string(),
			icon: None,
			config: Default::default(),
		}),
	))
	.expect("create_room accepts the room");
	let HostChatCreateRoomResponse::V2(created) = created else {
		panic!("a V2 request gets a V2 answer, got {created:?}");
	};
	let dock = |message_type: &str, payload: Vec<u8>| {
		futures::executor::block_on(Chat::set_room_footer(
			&host,
			&CallContext::default(),
			HostChatSetRoomFooterRequest::V2(v02::HostChatSetRoomFooterRequest {
				room_id: created.room_id.clone(),
				footer: v02::ChatRoomFooter::Card(v01::ChatCustomMessage {
					message_type: message_type.to_string(),
					payload,
				}),
			}),
		))
	};

	// When
	let oversized = dock("register", vec![0; crate::platform::CHAT_CUSTOM_PAYLOAD_MAX_BYTES + 1]);
	dock(" register ", vec![1]).expect("set_room_footer docks the card");

	// Then
	std::assert_matches!(
		oversized,
		Err(CallError::Domain(HostChatSetRoomFooterError::V2(
			v01::HostChatSetRoomFooterError::Unknown { .. }
		)))
	);
	assert_eq!(
		*chat_platform.room_footers.lock().expect("room footers mutex poisoned"),
		[(
			created.room_id.clone(),
			v02::ChatRoomFooter::Card(v01::ChatCustomMessage {
				message_type: "register".to_string(),
				payload: vec![1],
			})
		)]
	);
}

#[test]
fn a_footer_action_never_reaches_a_product_that_subscribed_with_v1() {
	// A v0.1 product cannot decode a footer context, and only a product that
	// docked a card through v0.2 can be sent one.
	let host = scanner_host_for(ExecutableKind::Worker, None);
	let mut actions = futures::executor::block_on(truapi::api::Renderer::action_subscribe(
		&host,
		&CallContext::default(),
		truapi::versioned::renderer::HostRendererActionSubscribeRequest::V1,
	));

	// When
	host.connection.publish_renderer_action(footer_tap()).unwrap();
	host.connection.publish_renderer_action(card_tap()).unwrap();

	// Then
	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	assert_eq!(actions.poll_next_unpin(&mut cx), core::task::Poll::Ready(Some(Ok(card_tap()))));
}

#[test]
fn a_footer_action_reaches_the_product_that_subscribed_with_v2() {
	// Every button on a docked card is dead unless its press reaches a product
	// that subscribed through v0.2.
	let host = scanner_host_for(ExecutableKind::Worker, None);
	let mut actions = futures::executor::block_on(truapi::api::Renderer::action_subscribe(
		&host,
		&CallContext::default(),
		truapi::versioned::renderer::HostRendererActionSubscribeRequest::V2,
	));

	// When
	host.connection.publish_renderer_action(footer_tap()).unwrap();

	// Then
	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	assert_eq!(actions.poll_next_unpin(&mut cx), core::task::Poll::Ready(Some(Ok(footer_tap()))));
}

fn footer_tap() -> truapi::versioned::renderer::HostRendererActionSubscribeItem {
	truapi::versioned::renderer::HostRendererActionSubscribeItem::V2(
		v02::HostRendererActionSubscribeItem {
			context: v02::RenderContext::ChatRoomFooter {
				room_id: "room".into(),
				message_type: "register".into(),
			},
			action_id: "join".into(),
			payload: vec![],
		},
	)
}

/// A host engine that refuses every top-up, as one does when the user
/// declines it or its source is busy.
/// A top-up engine that answers every top-up with its error.
struct RefusingTopUpPlatform(truapi::latest::HostPaymentTopUpError);

#[async_trait::async_trait]
impl crate::platform::TopUpPlatform for RefusingTopUpPlatform {
	async fn top_up(
		&self,
		_product: &ProductContext,
		_request: truapi::latest::HostPaymentTopUpRequest,
	) -> Result<(), truapi::latest::HostPaymentTopUpError> {
		Err(self.0.clone())
	}

	fn subscribe_top_up_status(
		&self,
		_product: &ProductContext,
		_id: crate::Bytes32,
	) -> futures::stream::BoxStream<
		'static,
		Result<
			truapi::latest::HostPaymentTopUpStatusSubscribeItem,
			truapi::latest::HostPaymentTopUpStatusSubscribeError,
		>,
	> {
		Box::pin(futures::stream::empty())
	}
}

// A worker that died with a top-up pending repeats it under the same id once
// it runs again. When the host refuses the repeat, no money moved under that
// id, so the record an earlier call left behind goes too, and the session is
// not locked by funds that never started.
#[test]
fn a_refused_repeat_of_a_recorded_top_up_leaves_no_record_behind() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(services.install_top_up_platform(Arc::new(RefusingTopUpPlatform(
		truapi::latest::HostPaymentTopUpError::SourceBusy
	))));
	let intent = served_session(&services, 500);
	let worker = provider_worker(&services, "ramp.dot");
	let provider = ProductContext::new_with_execution(
		ProductId::for_test("ramp.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let host_id = crate::runtime::payment_id::host_payment_id(&provider, [7; 32]);
	let terms = sp_crypto_hashing::blake2_256(
		&(b"truapi/funding-terms", None::<u32>, &product_account_source()).encode(),
	);
	futures::executor::block_on(services.funding().record_start(
		crate::unix_time::current_unix_millis(),
		&ProductId::for_test("ramp.dot"),
		&intent,
		crate::runtime::funding::FundsAsked {
			direction: v01::FundingDirection::In,
			host_id,
			amount: 500,
			terms,
		},
	))
	.expect("recorded");

	let repeated = fund_top_up(&worker, &intent, 500);

	let session = services.funding().get(&intent).expect("kept");
	assert_eq!((repeated.is_err(), session.started.len(), session.money_moved()), (true, 0, false));
}

// A host engine that fails without saying whether it took the top-up may
// hold it, so the record stays for the reconciler to place from the engine
// rather than being forgotten.
#[test]
fn a_top_up_the_engine_is_unsure_of_keeps_its_record() {
	let (services, intent, worker) = served_with_engine(
		Arc::new(RefusingTopUpPlatform(truapi::latest::HostPaymentTopUpError::Unknown {
			reason: "engine timed out".to_string(),
		})),
		500,
	);

	let answered = fund_top_up(&worker, &intent, 500);

	let session = services.funding().get(&intent).expect("kept");
	assert_eq!((answered.is_err(), session.started.len()), (true, 1));
}

/// The terms digest the core keeps for a top-up from the product account.
fn product_account_terms() -> [u8; 32] {
	sp_crypto_hashing::blake2_256(
		&(b"truapi/funding-terms", None::<u32>, &product_account_source()).encode(),
	)
}

/// The id the host sees for `ramp.dot`'s top-up `[7; 32]`.
fn ramp_top_up_id() -> [u8; 32] {
	crate::runtime::payment_id::host_payment_id(
		&ProductContext::new_with_execution(
			ProductId::for_test("ramp.dot"),
			crate::platform::ExecutableKind::Worker,
		),
		[7; 32],
	)
}

/// A session open for `ramp.dot` on a host with a funding surface and
/// `engine` as its top-up engine.
fn served_with_engine(
	engine: Arc<dyn crate::platform::TopUpPlatform>,
	amount: u128,
) -> (Arc<RuntimeServices>, String, ProductRuntimeHost<RemoteAccountHolder>) {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(services.install_top_up_platform(engine));
	let intent = served_session(&services, amount);
	let worker = provider_worker(&services, "ramp.dot");
	(services, intent, worker)
}

fn top_up_already_exists() -> CallError<truapi::versioned::payment::HostPaymentTopUpError> {
	CallError::Domain(truapi::versioned::payment::HostPaymentTopUpError::V2(
		truapi::latest::HostPaymentTopUpError::AlreadyExists,
	))
}

/// Wait up to `seconds` for `done`.
fn eventually(seconds: u64, done: impl Fn() -> bool) -> bool {
	for _ in 0..seconds * 50 {
		if done() {
			return true;
		}
		std::thread::sleep(Duration::from_millis(20));
	}
	done()
}

// A worker that stopped after the core recorded a top-up of 1000, before the
// host took it, cannot come back and start a top-up of 1 under the same id:
// the record keeps the amount it was started with, the host is not asked,
// and no report can name funds the host never took.
#[test]
fn a_repeat_under_a_recorded_id_must_ask_the_same() {
	let engine = Arc::new(RecordingTopUpPlatform::default());
	let (services, intent, worker) = served_with_engine(engine.clone(), 1_000);
	futures::executor::block_on(services.funding().record_start(
		crate::unix_time::current_unix_millis(),
		&ProductId::for_test("ramp.dot"),
		&intent,
		crate::runtime::funding::FundsAsked {
			direction: v01::FundingDirection::In,
			host_id: ramp_top_up_id(),
			amount: 1_000,
			terms: product_account_terms(),
		},
	))
	.expect("recorded");

	let smaller = fund_top_up(&worker, &intent, 1);
	let named = crediting(&worker, &intent, [7; 32], 1_000);

	let session = services.funding().get(&intent).expect("kept");
	assert_eq!(
		(
			smaller,
			named,
			engine.started.lock().expect("started mutex poisoned").len(),
			session
				.started
				.iter()
				.map(|funds| (funds.amount, funds.accepted))
				.collect::<Vec<_>>(),
		),
		(Err(top_up_already_exists()), Err(not_started()), 0, vec![(1_000, false)])
	);
}

// The host already holds a top-up of 1 under the id from a call outside any
// session. Starting a top-up of 1000 under that id for a session is refused
// before anything is recorded, so the old top-up cannot settle the session
// as 1000.
#[test]
fn funds_the_host_already_holds_are_never_recorded_for_a_session() {
	let engine = Arc::new(RecordingTopUpPlatform::default());
	let (services, intent, worker) = served_with_engine(engine.clone(), 1_000);
	top_up(&worker, 1, product_account_source()).expect("plain top-up");

	let recorded = fund_top_up(&worker, &intent, 1_000);
	let named = crediting(&worker, &intent, [7; 32], 1_000);

	assert_eq!(
		(recorded, named, services.funding().get(&intent).expect("kept").started),
		(Err(top_up_already_exists()), Err(not_started()), Vec::new())
	);
}

/// A top-up engine that takes every top-up and reports none of them until
/// `open`, then each as claimed for good. Before that it does not know them,
/// as when the core checks an id is free.
#[derive(Default)]
struct GatedTopUpPlatform {
	open: Arc<AtomicBool>,
	started: Mutex<Vec<[u8; 32]>>,
}

#[async_trait::async_trait]
impl crate::platform::TopUpPlatform for GatedTopUpPlatform {
	async fn top_up(
		&self,
		_product: &ProductContext,
		request: truapi::latest::HostPaymentTopUpRequest,
	) -> Result<(), truapi::latest::HostPaymentTopUpError> {
		self.started.lock().expect("started mutex poisoned").push(request.id);
		Ok(())
	}

	fn subscribe_top_up_status(
		&self,
		_product: &ProductContext,
		id: crate::Bytes32,
	) -> futures::stream::BoxStream<
		'static,
		Result<
			truapi::latest::HostPaymentTopUpStatusSubscribeItem,
			truapi::latest::HostPaymentTopUpStatusSubscribeError,
		>,
	> {
		if !self.started.lock().expect("started mutex poisoned").contains(&id) {
			return Box::pin(futures::stream::iter([Err(
				v01::HostPaymentTopUpStatusSubscribeError::TopUpNotFound,
			)]));
		}
		let open = self.open.clone();
		Box::pin(futures::stream::once(async move {
			while !open.load(Ordering::SeqCst) {
				futures_timer::Delay::new(Duration::from_millis(10)).await;
			}
			Ok(v01::HostPaymentTopUpStatusSubscribeItem::Claimed { finalized: true })
		}))
	}
}

// The engine's final word arrives while storage is failing. The outcome is
// written again once storage works, instead of the session staying in
// progress with nothing left to end it.
#[test]
fn a_settlement_whose_write_failed_is_written_again() {
	let engine = Arc::new(GatedTopUpPlatform::default());
	let db = crate::store::open_memory_core_db();
	let services = funding_services_on(&db, Spawner::for_test());
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(services.install_top_up_platform(engine.clone()));
	let intent = served_session(&services, 500);
	let worker = provider_worker(&services, "ramp.dot");
	fund_top_up(&worker, &intent, 500).expect("top-up accepted");
	crediting(&worker, &intent, [7; 32], 500).expect("crediting");
	report_funding(&worker, &intent, v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered))
		.expect("delivered");

	futures::executor::block_on(super::funding::fail_writes(&db, true));
	engine.open.store(true, Ordering::SeqCst);
	std::thread::sleep(Duration::from_millis(300));
	let while_failing = services.funding().get(&intent).expect("kept").is_terminal();
	futures::executor::block_on(super::funding::fail_writes(&db, false));

	assert_eq!(
		(
			while_failing,
			eventually(10, || services.funding().ended(&intent).is_some()),
			services.funding().ended(&intent),
		),
		(false, true, Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 500 }),)
	);
}

/// A top-up engine that reports every top-up claimed for good.
struct ClaimedTopUpPlatform;

#[async_trait::async_trait]
impl crate::platform::TopUpPlatform for ClaimedTopUpPlatform {
	async fn top_up(
		&self,
		_product: &ProductContext,
		_request: truapi::latest::HostPaymentTopUpRequest,
	) -> Result<(), truapi::latest::HostPaymentTopUpError> {
		Ok(())
	}

	fn subscribe_top_up_status(
		&self,
		_product: &ProductContext,
		_id: crate::Bytes32,
	) -> futures::stream::BoxStream<
		'static,
		Result<
			truapi::latest::HostPaymentTopUpStatusSubscribeItem,
			truapi::latest::HostPaymentTopUpStatusSubscribeError,
		>,
	> {
		Box::pin(futures::stream::iter([Ok(v01::HostPaymentTopUpStatusSubscribeItem::Claimed {
			finalized: true,
		})]))
	}
}

// A host that installs the funding surface before its top-up engine resumes
// sessions before it can follow their top-ups. A session whose outcome is
// due still settles once the engine is installed.
#[test]
fn a_session_resumed_before_its_engine_settles_once_the_engine_is_installed() {
	let db = crate::store::open_memory_core_db();
	let before = funding_services_on(&db, Spawner::for_test());
	assert!(before.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	assert!(before.install_top_up_platform(Arc::new(GatedTopUpPlatform::default())));
	let intent = served_session(&before, 500);
	let worker = provider_worker(&before, "ramp.dot");
	fund_top_up(&worker, &intent, 500).expect("top-up accepted");
	crediting(&worker, &intent, [7; 32], 500).expect("crediting");
	report_funding(&worker, &intent, v01::FundingUpdate::In(v01::FundingInboundUpdate::Delivered))
		.expect("delivered");

	let after = funding_services_on(&db, Spawner::for_test());
	assert!(after.install_funding_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let resumed = eventually(5, || after.funding().get(&intent).is_some());
	std::thread::sleep(Duration::from_millis(200));
	let without_engine = after.funding().get(&intent).map(|session| session.is_terminal());
	assert!(after.install_top_up_platform(Arc::new(ClaimedTopUpPlatform)));

	assert_eq!(
		(resumed, without_engine, wait_for_stage(&after, &intent)),
		(true, Some(false), Some(v01::HostFundingStatusSubscribeItem::Delivered { credited: 500 }))
	);
}

/// A provider's worker that does not take the first `refusals` sessions it
/// is handed, then takes every one, and can hold its answers until
/// `released`. It records how many calls it had outstanding at most.
struct UnsteadyProviderLink {
	refusals: Mutex<usize>,
	released: Arc<AtomicBool>,
	assigned: Mutex<Vec<String>>,
	outstanding: Arc<std::sync::atomic::AtomicUsize>,
	most_outstanding: Arc<std::sync::atomic::AtomicUsize>,
}

impl UnsteadyProviderLink {
	fn new(refusals: usize, released: bool) -> Arc<Self> {
		Arc::new(Self {
			refusals: Mutex::new(refusals),
			released: Arc::new(AtomicBool::new(released)),
			assigned: Mutex::default(),
			outstanding: Arc::default(),
			most_outstanding: Arc::default(),
		})
	}

	fn assigned(&self) -> Vec<String> {
		self.assigned.lock().expect("assigned mutex poisoned").clone()
	}
}

impl crate::runtime::FundingProviderLink for UnsteadyProviderLink {
	fn quote(
		&self,
		_ask: v01::FundingQuoteAsk,
	) -> futures::future::BoxFuture<'static, Option<v01::FundingQuoteAnswer>> {
		Box::pin(async { None })
	}

	fn assign(&self, session: v01::FundingAssignment) -> futures::future::BoxFuture<'static, bool> {
		let refused = {
			let mut left = self.refusals.lock().expect("refusals mutex poisoned");
			let refused = *left > 0;
			*left = left.saturating_sub(1);
			refused
		};
		if !refused {
			self.assigned.lock().expect("assigned mutex poisoned").push(session.intent);
		}
		let now = self.outstanding.fetch_add(1, Ordering::SeqCst) + 1;
		self.most_outstanding.fetch_max(now, Ordering::SeqCst);
		let (released, outstanding) = (self.released.clone(), self.outstanding.clone());
		Box::pin(async move {
			while !released.load(Ordering::SeqCst) {
				futures_timer::Delay::new(Duration::from_millis(10)).await;
			}
			futures_timer::Delay::new(Duration::from_millis(1)).await;
			outstanding.fetch_sub(1, Ordering::SeqCst);
			!refused
		})
	}

	fn cancel(
		&self,
		_intent: String,
	) -> futures::future::BoxFuture<'static, Option<v01::FundingCancelAnswer>> {
		Box::pin(async { None })
	}

	fn settle_cancel(
		&self,
		_intent: String,
		_decision: v01::FundingCancelDecision,
	) -> futures::future::BoxFuture<'static, bool> {
		Box::pin(async { true })
	}
}

// A worker that did not take its session when it connected is handed it
// again, rather than being marked caught up; once it took it, checking its
// connection again hands it nothing more.
#[test]
fn a_session_a_worker_did_not_take_is_handed_over_again() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = served_session(&services, 500);
	let link = UnsteadyProviderLink::new(1, true);
	services.funding().link(&ProductId::for_test("ramp.dot"), link.clone());
	services.funding().connected(&ProductId::for_test("ramp.dot"));

	let taken = eventually(10, || link.assigned() == [intent.clone()]);
	services.funding().connected(&ProductId::for_test("ramp.dot"));
	std::thread::sleep(Duration::from_millis(200));

	assert_eq!((taken, link.assigned()), (true, vec![intent]));
}

// A call a connected worker leaves unanswered is not lost until the worker
// reconnects: the link is due to be handed its sessions again, which repeats
// it.
#[test]
fn an_unanswered_call_is_repeated_without_a_reconnect() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let link = UnsteadyProviderLink::new(1, true);
	services.funding().link(&ProductId::for_test("ramp.dot"), link.clone());
	services.funding().connected(&ProductId::for_test("ramp.dot"));
	std::thread::sleep(Duration::from_millis(200));

	let intent = served_session(&services, 500);

	assert!(eventually(10, || link.assigned() == [intent.clone()]));
}

// A link replaced while it was being handed its sessions cannot mark its
// replacement as caught up: the new worker is handed them once it connects.
#[test]
fn a_replaced_link_does_not_catch_up_its_replacement() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = served_session(&services, 500);
	let old = UnsteadyProviderLink::new(0, false);
	services.funding().link(&ProductId::for_test("ramp.dot"), old.clone());
	services.funding().connected(&ProductId::for_test("ramp.dot"));
	let old_handed = eventually(5, || old.assigned() == [intent.clone()]);
	let new = UnsteadyProviderLink::new(0, true);
	services.funding().link(&ProductId::for_test("ramp.dot"), new.clone());
	old.released.store(true, Ordering::SeqCst);
	std::thread::sleep(Duration::from_millis(200));
	services.funding().connected(&ProductId::for_test("ramp.dot"));

	assert_eq!((old_handed, eventually(5, || new.assigned() == [intent.clone()])), (true, true));
}

// A worker with many sessions to catch up on is handed them one call at a
// time, so they never pile up past what a worker buffers before its
// handlers are registered.
#[test]
fn a_worker_is_handed_its_sessions_one_call_at_a_time() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intents: Vec<String> = (0..70).map(|_| served_session(&services, 10)).collect();
	let link = UnsteadyProviderLink::new(0, true);
	services.funding().link(&ProductId::for_test("ramp.dot"), link.clone());
	services.funding().connected(&ProductId::for_test("ramp.dot"));

	let all = eventually(30, || link.assigned().len() == intents.len());

	assert_eq!((all, link.most_outstanding.load(Ordering::SeqCst)), (true, 1));
}

// Once money moved a session no longer expires, so the only deadline left
// is the provider's cancel offer. It still lapses on time.
#[test]
fn a_cancel_offer_lapses_on_time_once_money_moved() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let intent = served_session(&services, 500);
	let worker = provider_worker(&services, "ramp.dot");
	let link = connect_provider(&services, "ramp.dot");
	report_funding(
		&worker,
		&intent,
		v01::FundingUpdate::In(v01::FundingInboundUpdate::PaymentReceived {
			finalized: true,
			mismatch: None,
		}),
	)
	.expect("payment received");
	let expires_at = crate::unix_time::current_unix_millis() + 200;
	link.answer_cancels([v01::FundingCancelAnswer::Offer {
		fee: 5,
		refund: 495,
		expires_at: Some(expires_at),
	}]);
	futures::executor::block_on(services.cancel_funding(&intent)).expect("cancel");
	let offered = eventually(5, || {
		matches!(
			services.funding().get(&intent).and_then(|session| session.cancel),
			Some(FundingCancel::Offered { .. })
		)
	});

	let lapsed = eventually(5, || {
		link.calls(0).contains(&ProviderCallSeen::Settle(
			intent.clone(),
			v01::FundingCancelDecision::Declined,
		))
	});

	assert_eq!((offered, lapsed), (true, true));
}

/// A worker engine that, as `ramp.dot`'s worker starts, ends session
/// `ends`, the way a worker that calls back while starting can.
struct EndingWorkerEngine {
	services: std::sync::Weak<RuntimeServices>,
	ends: Mutex<Option<String>>,
}

impl crate::WorkerEngine for EndingWorkerEngine {
	fn start(&self, attempt: Arc<crate::WorkerAttempt>) -> Arc<dyn crate::WorkerLaunch> {
		if attempt.product().as_str() != "ramp.dot" {
			return Arc::new(|| {});
		}
		let (Some(services), Some(intent)) =
			(self.services.upgrade(), self.ends.lock().expect("ends mutex poisoned").take())
		else {
			return Arc::new(|| {});
		};
		// Ended before the callback returns, on a thread of its own as the
		// callback runs on the core's executor.
		std::thread::spawn(move || {
			futures::executor::block_on(services.settle_funding_for_test(
				&intent,
				crate::host_logic::funding::FundingStage::Failed {
					reason: v01::FundingFailure::Cancelled,
					settled_at_ms: crate::unix_time::current_unix_millis(),
				},
			))
			.expect("ended")
		})
		.join()
		.expect("ending thread");
		Arc::new(|| {})
	}
}

// A worker that starts and ends another provider's session from that
// callback cannot leave the ended session holding its worker: holds are
// taken and let go in the order the reconciler derives them.
#[test]
fn a_session_ended_while_workers_start_lets_its_worker_go() {
	let db = crate::store::open_memory_core_db();
	let before = funding_services_on(&db, Spawner::for_test());
	assert!(before.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let first = served_session(&before, 10);
	before.set_funding_providers(
		["ramp.dot", "other.dot"]
			.map(|provider| crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: ProductId::for_test(provider),
				worker_manifest: Some(RAMP_MANIFEST.to_string()),
			})
			.to_vec(),
	);
	let second = futures::executor::block_on(before.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(20),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(before.select_funding_provider(
			&second,
			&ProductId::for_test("other.dot"),
			&offer_test_quote(&before, &second, "other.dot")
		))
		.expect("selected")
	);

	let after = funding_services_on(&db, Spawner::for_test());
	let engine = Arc::new(EndingWorkerEngine {
		services: Arc::downgrade(&after),
		ends: Mutex::new(Some(second.clone())),
	});
	assert!(after.workers().install_engine(engine), "a host installs its worker engine once");
	assert!(after.install_funding_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let ended =
		eventually(5, || after.funding().get(&second).is_some_and(|session| session.is_terminal()));
	let released = eventually(5, || after.workers().count(&ProductId::for_test("other.dot")) == 0);

	assert_eq!(
		(
			after.funding().get(&first).map(|session| session.is_terminal()),
			ended,
			released,
			after.workers().count(&ProductId::for_test("ramp.dot")),
		),
		(Some(false), true, true, 1)
	);
}

// Nothing in a session changes when its provider runs past the quoted time,
// yet the host draws it as taking longer from then, so the core tells it.
#[test]
fn the_host_hears_when_a_session_starts_taking_longer() {
	let services = funding_services();
	let platform =
		RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(platform.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	answer_quotes(
		&services,
		"ramp.dot",
		v01::FundingQuote { eta_secs: Some(1), ..card_quote("q1") },
	);
	answered_quotes(&services, &intent, card_ask(None), Duration::from_millis(300));
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			"q1"
		))
		.expect("selected")
	);
	let worker = provider_worker(&services, "ramp.dot");
	report_funding(
		&worker,
		&intent,
		v01::FundingUpdate::In(v01::FundingInboundUpdate::PaymentReceived {
			finalized: false,
			mismatch: None,
		}),
	)
	.expect("reported");
	let announced = || {
		platform
			.announced
			.lock()
			.expect("announced mutex poisoned")
			.iter()
			.filter(|seen| **seen == intent)
			.count()
	};
	let before = announced();

	let told = eventually(5, || announced() > before);

	assert_eq!(
		(
			told,
			services
				.funding()
				.get(&intent)
				.map(|session| session.status(crate::current_unix_millis()))
		),
		(true, Some(crate::host_logic::funding::FundingStatus::TakingLonger))
	);
}

/// Products see only the reason, so a failed chain call must reach the host log
/// with its kind, and only once.
#[test]
fn a_failed_chain_call_warns_the_host_once() {
	// Repeats of one failing call are counted rather than reported, so this
	// starts from a connection that has not failed yet.
	super::forget_chain_failures();
	let lines = crate::logging::testing::host_sink_lines(|| {
		let _: CallError<()> = super::runtime_failure_to_call_error(
			crate::chain_runtime::RuntimeFailure::unavailable_with_reason(
				"get_head_header",
				"json-rpc connection closed",
			),
		);
	});
	assert_eq!(
		lines,
		vec![
			"truapi.tracing.warn truapi::runtime: chain call failed \
			 {kind=Unavailable, reason=get_head_header: json-rpc connection closed, seen=1}"
		]
	);
}

/// A connection that drops fails every call made over it afterwards. The first
/// two speak, then every doubling, so a long outage is a handful of lines
/// rather than one per call, and each says how many it stands for.
#[test]
fn a_sustained_chain_failure_reports_on_a_widening_schedule() {
	let reported: Vec<u64> = (1..=64).filter(|seen| crate::runtime::reports_at(*seen)).collect();

	assert_eq!(reported, vec![1, 2, 4, 8, 16, 32, 64]);
}

/// The count rides on every line it reports, so how bad an outage is reads off
/// the lines as they arrive rather than waiting for a tally at the end, which
/// an outage that stops inside the quiet period would never send.
#[test]
fn a_chain_failure_carries_how_many_it_stands_for() {
	use crate::chain_runtime::RuntimeFailureKind;
	use core::time::Duration;
	use std::{collections::BTreeMap, time::Instant};

	let quiet = Duration::from_secs(30);
	let mut reported = BTreeMap::new();
	let key = (RuntimeFailureKind::Unavailable, "chain_probe", "closed".to_string(), None);
	let now = Instant::now();

	let counts: Vec<u64> = (0..5)
		.map(|_| crate::runtime::count_failure(&mut reported, key.clone(), now, quiet))
		.collect();

	assert_eq!(counts, vec![1, 2, 3, 4, 5]);
}

/// A gap longer than the quiet period is a new episode, so a connection that
/// drops twice in a day reads as two outages rather than one that never ended.
#[test]
fn a_chain_failure_after_a_quiet_spell_starts_counting_again() {
	use crate::chain_runtime::RuntimeFailureKind;
	use core::time::Duration;
	use std::{collections::BTreeMap, time::Instant};

	let quiet = Duration::from_secs(30);
	let mut reported = BTreeMap::new();
	let key = (RuntimeFailureKind::Unavailable, "chain_probe", "closed".to_string(), None);
	let started = Instant::now();

	assert_eq!(crate::runtime::count_failure(&mut reported, key.clone(), started, quiet), 1);
	assert_eq!(crate::runtime::count_failure(&mut reported, key.clone(), started, quiet), 2);
	assert_eq!(
		crate::runtime::count_failure(&mut reported, key, started + quiet, quiet),
		1,
		"a failure after the quiet period carried on the last outage's count",
	);
}

/// Two conditions are counted apart, so a connection that drops does not stand
/// in for a payload that will not decode, and neither silences the other.
#[test]
fn chain_failures_are_counted_per_condition() {
	use crate::chain_runtime::RuntimeFailureKind;
	use core::time::Duration;
	use std::{collections::BTreeMap, time::Instant};

	let quiet = Duration::from_secs(30);
	let mut reported = BTreeMap::new();
	let now = Instant::now();
	let closed = (RuntimeFailureKind::Unavailable, "chain_probe", "closed".to_string(), None);
	let malformed = (RuntimeFailureKind::HostFailure, "chain_probe", "malformed".to_string(), None);

	assert_eq!(crate::runtime::count_failure(&mut reported, closed.clone(), now, quiet), 1);
	assert_eq!(crate::runtime::count_failure(&mut reported, closed, now, quiet), 2);
	assert_eq!(
		crate::runtime::count_failure(&mut reported, malformed, now, quiet),
		1,
		"a different condition was answered by another's count",
	);
}

/// A failing chain call names the chain it was made against. The report that
/// sent us looking at this code turned on which chain a transaction was being
/// built against, and a line that does not say is most of a diagnosis short.
#[test]
fn a_failed_chain_call_names_its_chain() {
	super::forget_chain_failures();
	let lines = crate::logging::testing::host_sink_lines(|| {
		let _: CallError<()> = super::runtime_failure_to_call_error(
			crate::chain_runtime::RuntimeFailure::unavailable_with_reason(
				"get_head_header",
				"json-rpc connection closed",
			)
			.on_chain(&[0xcc; 32]),
		);
	});

	let line = lines.first().expect("a failing chain call said nothing");
	assert!(
		line.contains(&format!("chain={}", hex::encode([0xcc; 32]))),
		"the line did not name its chain: {line}",
	);
}

/// Two chains failing the same way are counted apart, so one going quiet does
/// not stand in for another and neither hides behind the other's count.
#[test]
fn two_chains_failing_alike_are_counted_apart() {
	use crate::chain_runtime::RuntimeFailureKind;
	use core::time::Duration;
	use std::{collections::BTreeMap, time::Instant};

	let quiet = Duration::from_secs(30);
	let mut reported = BTreeMap::new();
	let now = Instant::now();
	let reason = "json-rpc connection closed".to_string();
	let people =
		(RuntimeFailureKind::Unavailable, "remote_chain_connect", reason.clone(), Some(vec![0xaa]));
	let asset_hub =
		(RuntimeFailureKind::Unavailable, "remote_chain_connect", reason, Some(vec![0xcc]));

	assert_eq!(crate::runtime::count_failure(&mut reported, people.clone(), now, quiet), 1);
	assert_eq!(crate::runtime::count_failure(&mut reported, people, now, quiet), 2);
	assert_eq!(
		crate::runtime::count_failure(&mut reported, asset_hub, now, quiet),
		1,
		"one chain's failures were answered by another chain's count",
	);
}

// A provider's own calls are refused while no user session is current, so
// a worker that handshakes before sign-in is handed its sessions only once
// one is.
#[test]
fn a_worker_handshake_waits_for_a_session_before_its_sessions_are_handed_over() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let provider_id = "ramp.dot";
	offer_provider(&services, provider_id, RAMP_MANIFEST);
	let host = signed_out_provider_worker(&services, provider_id);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test(provider_id),
			&offer_test_quote(&services, &intent, provider_id)
		))
		.expect("selected")
	);
	let link = Arc::new(ScriptedProviderLink::default());
	services.funding().link(&ProductId::for_test(provider_id), link.clone());

	futures::executor::block_on(System::handshake(
		&host,
		&CallContext::default(),
		truapi::versioned::system::HostHandshakeRequest::V1(v01::HostHandshakeRequest {
			codec_version: truapi::WIRE_CODEC_VERSION,
		}),
	))
	.expect("handshake");
	assert_eq!(link.calls(1), Vec::new(), "handed its sessions without a session");

	install_pairing_session(&host, session_info());
	std::assert_matches!(
		link.calls(1).first(), Some(ProviderCallSeen::Assign(assignment)) if assignment.intent == intent,
		"not handed its session once signed in"
	);
}

/// Open an inbound funding session for 1000, offered by `provider_id`.
fn quoted_funding_session(services: &Arc<RuntimeServices>, provider_id: &str) -> String {
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	offer_provider(services, provider_id, RAMP_MANIFEST);
	futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent
}

// A quote is offered only to the session that asked, so one the provider gave
// one session is never chosen by another.
#[test]
fn a_quote_is_offered_to_the_session_that_asked_only() {
	let services = funding_services();
	let first = quoted_funding_session(&services, "ramp.dot");
	let second = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	answered_quotes(&services, &first, card_ask(None), Duration::from_secs(5));

	let chosen_elsewhere = futures::executor::block_on(services.select_funding_provider(
		&second,
		&ProductId::for_test("ramp.dot"),
		"q1",
	));

	assert_eq!(
		chosen_elsewhere,
		Err(crate::host_logic::funding::FundingSessionError::UnknownQuote {
			quote_id: "q1".to_string()
		})
	);
}

// A quote that does not price the ask, charges more in fees than the user
// sends, moves nothing or has already expired is not shown or offered: the
// provider counts as unable to serve the ask.
#[test]
fn a_quote_that_does_not_add_up_is_unavailable() {
	use crate::platform::{FundingQuoteState, FundingQuoteUnavailable};
	let unable = FundingQuoteState::Unavailable {
		reason: FundingQuoteUnavailable::Refused { reason: v01::FundingQuoteRefusal::Unavailable },
	};
	let shown = |quote: v01::FundingQuote| {
		let services = funding_services();
		let intent = quoted_funding_session(&services, "ramp.dot");
		answer_quotes(&services, "ramp.dot", quote);
		let rows = answered_quotes(&services, &intent, card_ask(None), Duration::from_secs(5));
		let chosen = futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			"q1",
		));
		(rows.first().map(|row| row.state.clone()), chosen.is_ok())
	};

	assert_eq!(
		[
			shown(v01::FundingQuote { receive_amount: 900, ..card_quote("q1") }),
			shown(v01::FundingQuote { provider_fee: 1_021, ..card_quote("q1") }),
			shown(v01::FundingQuote {
				send_amount: 0,
				provider_fee: 0,
				network_fee: 0,
				..card_quote("q1")
			}),
			shown(v01::FundingQuote { expires_at: Some(1), ..card_quote("q1") }),
			shown(v01::FundingQuote { quote_id: "q\n1".into(), ..card_quote("q1") }),
		],
		[
			(Some(unable.clone()), false),
			(Some(unable.clone()), false),
			(Some(unable.clone()), false),
			(Some(unable.clone()), false),
			(Some(unable), false)
		]
	);
}

// Every provider gets a row at once, but only a few workers are started for
// an ask at a time, so a long list of published providers does not start
// every worker together.
#[test]
fn an_ask_holds_a_bounded_number_of_workers_at_once() {
	let services = funding_services();
	assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
		crate::platform::FundingPresentOutcome::Started,
	)));
	let providers: Vec<String> = (0..12).map(|index| format!("ramp{index}.dot")).collect();
	services.set_funding_providers(
		providers
			.iter()
			.map(|product_id| crate::host_logic::funding_providers::FundingProviderEntry {
				product_id: ProductId::for_test(product_id),
				worker_manifest: Some(RAMP_MANIFEST.to_string()),
			})
			.collect(),
	);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	services.request_funding_quotes_within(
		&intent,
		card_ask(None),
		Duration::from_mins(1),
		Duration::from_mins(10),
	);
	let held = || {
		providers
			.iter()
			.filter(|provider| services.workers().count(&ProductId::for_test(provider)) > 0)
			.count()
	};
	assert!(eventually(5, || held() == 8), "eight asked");
	std::thread::sleep(Duration::from_millis(100));
	let pending = shown_when(&services, &intent, |rows| rows.len() == providers.len());
	let held = held();
	services.funding_quotes().end(&intent);

	assert_eq!((pending.len(), held), (providers.len(), 8));
}

/// Offer a quote from `provider_id` pricing open session `intent`'s amount,
/// as a quote round would, and return its id for the session to be chosen by.
fn offer_test_quote(services: &Arc<RuntimeServices>, intent: &str, provider_id: &str) -> String {
	let session = services.funding().get(intent).expect("session open");
	let amount = session.amount.unwrap_or(100);
	let (send_amount, receive_amount) = match session.direction {
		v01::FundingDirection::In => (amount + 2, amount),
		v01::FundingDirection::Out => (amount, amount - 2),
	};
	let quote = v01::FundingQuote {
		quote_id: "q-test".to_string(),
		send_amount,
		receive_amount,
		provider_fee: 2,
		network_fee: 0,
		eta_secs: None,
		expires_at: None,
		asset_decimals: 2,
	};
	let ask = v01::FundingQuoteAsk { direction: session.direction, amount, ..card_ask(None) };
	services.funding_quotes().show(
		intent,
		ask,
		vec![crate::platform::FundingQuoteRow {
			provider_id: ProductId::for_test(provider_id),
			state: crate::platform::FundingQuoteState::Quoted { quote },
		}],
	);
	"q-test".to_string()
}

/// The facts emitted under `marker`.
fn events_named<'a>(
	events: &'a [crate::logging::CoreEvent],
	marker: &str,
) -> Vec<&'a crate::logging::CoreEvent> {
	events.iter().filter(|event| event.marker().target == marker).collect()
}

/// Assert no emitted fact carries `secrets`.
fn assert_events_carry_none_of(events: &[crate::logging::CoreEvent], secrets: &[&str]) {
	for event in events {
		let line = crate::runtime::funding_telemetry::read::line(event);
		for secret in secrets {
			assert!(!line.contains(secret), "a fact carries {secret}: {line}");
		}
	}
}

// A fact names the product that opened the session only when it is
// first-party, so the tag stays a closed set. `peopl` under a TLD the stack
// does not serve is whoever registered the name there.
#[test]
fn a_funding_fact_names_the_opener_only_when_the_stack_trusts_it() {
	use crate::runtime::funding_telemetry::read::{text, value};
	let opener_tag = |product_id: &str| {
		let services = funding_services();
		assert!(services.funding().install_platform(RecordingFundingPlatform::answering(
			crate::platform::FundingPresentOutcome::Dismissed,
		)));
		let opener = ProductContext::new(ProductId::for_test(product_id));
		let shown = futures::executor::block_on(services.show_funding(
			Some(&opener),
			new_intent(),
			v01::FundingDirection::In,
			None,
		));
		assert!(shown.is_ok(), "the overlay opened");
		value(&services.funding().emitted_facts()[0], "product")
	};

	assert_eq!(
		(opener_tag("peopl.dot"), opener_tag("peopl.elsewhere")),
		(text("peopl"), text("third_party"))
	);
}

// A top-up the user starts, hands to a provider, cancels once paid and that
// ends delivered reports each fact once, when it happens, under one random
// reference, with its amount bucketed and nothing that names the session.
#[test]
fn a_funding_session_reports_each_fact_once_when_it_happens() {
	let services = funding_services();
	let host = RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(host.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(75_000_000),
	))
	.expect("opened")
	.intent;
	use crate::runtime::funding_telemetry::read::{count, flag, text, value};
	let opened = services.funding().emitted_facts();
	assert_eq!(
		opened.iter().map(|event| event.marker().target).collect::<Vec<_>>(),
		["truapi.funding.overlay_opened", "truapi.funding.overlay_closed"]
	);
	assert_eq!(
		(
			value(&opened[0], "amount_preset"),
			value(&opened[0], "amount_bucket"),
			value(&opened[0], "opener"),
			value(&opened[1], "outcome"),
			value(&opened[1], "furthest"),
		),
		(flag(true), text("50-100"), text("host"), text("started"), text("amount"))
	);

	let quote_id = offer_test_quote(&services, &intent, "ramp.dot");
	assert!(
		futures::executor::block_on(services.select_funding_provider(
			&intent,
			&ProductId::for_test("ramp.dot"),
			&quote_id,
		))
		.expect("selected")
	);
	let provider =
		ProductContext::new_with_execution(ProductId::for_test("ramp.dot"), ExecutableKind::Worker);
	let paid = v01::FundingUpdate::In(v01::FundingInboundUpdate::PaymentReceived {
		finalized: true,
		mismatch: None,
	});
	let report = |update: v01::FundingUpdate| {
		futures::executor::block_on(services.funding().report(
			crate::unix_time::current_unix_millis(),
			&provider,
			&intent,
			update,
		))
		.expect("stored")
		.expect("accepted");
	};
	report(paid);
	// A later change that reaches no milestone reports nothing new.
	report(v01::FundingUpdate::Details {
		transaction_id: Some("tx-secret".to_string()),
		reference: Some("ref-secret".to_string()),
	});
	let cancelled =
		futures::executor::block_on(services.cancel_funding(&intent)).expect("cancel stored");
	assert!(
		futures::executor::block_on(services.settle_funding_for_test(
			&intent,
			crate::host_logic::funding::FundingStage::Delivered {
				credited: 75_000_000,
				settled_at_ms: crate::unix_time::current_unix_millis(),
			},
		))
		.expect("settled")
	);

	let events = services.funding().emitted_facts();
	assert_eq!(
		events[2..].iter().map(|event| event.marker().target).collect::<Vec<_>>(),
		[
			"truapi.funding.provider_chosen",
			"truapi.funding.step_reached",
			"truapi.funding.cancel_requested",
			"truapi.funding.step_reached",
			"truapi.funding.ended",
		]
	);
	let chosen = events_named(&events, "truapi.funding.provider_chosen")[0];
	assert_eq!(
		(
			value(chosen, "best"),
			value(chosen, "provider"),
			value(chosen, "rail"),
			value(chosen, "asset"),
			value(chosen, "rank"),
			value(chosen, "quote_count"),
		),
		(flag(false), text("ramp.dot"), text("card"), text("eur"), count(1), count(1))
	);
	let steps: Vec<_> = events_named(&events, "truapi.funding.step_reached")
		.into_iter()
		.map(|event| value(event, "step"))
		.collect();
	assert_eq!(steps, [text("received"), text("added")]);
	let cancel = events_named(&events, "truapi.funding.cancel_requested")[0];
	assert_eq!(
		(value(cancel, "money_moved"), value(cancel, "result")),
		(
			flag(true),
			text(if cancelled == crate::host_logic::funding::CancelOutcome::Requested {
				"requested"
			} else {
				"too_late"
			})
		)
	);
	let ended = events_named(&events, "truapi.funding.ended")[0];
	assert_eq!(
		(
			value(ended, "outcome"),
			value(ended, "reason"),
			value(ended, "money_moved"),
			ended.marker(),
		),
		(text("topped_up"), text("none"), flag(true), crate::markers::FUNDING_ENDED)
	);
	assert!(
		events
			.iter()
			.all(|event| value(event, "funding.ref") == value(&events[0], "funding.ref"))
	);
	assert_events_carry_none_of(
		&events,
		&[&intent, "q-test", "75000000", "tx-secret", "ref-secret"],
	);
}

// A quote request reports once when every provider answered, with the rows
// counted by how each ended and the country only as its region.
#[test]
fn a_settled_quote_request_reports_its_counts_once() {
	let services = funding_services();
	let host = RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(host.clone()));
	offer_provider(&services, "ramp.dot", RAMP_MANIFEST);
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	answer_quotes(&services, "ramp.dot", card_quote("q1"));
	answered_quotes(&services, &intent, card_ask(Some("DE")), Duration::from_secs(5));
	wait_until(
		|| {
			!events_named(&services.funding().emitted_facts(), "truapi.funding.quotes_settled")
				.is_empty()
		},
		"quotes settled",
	);

	use crate::runtime::funding_telemetry::read::{count, flag, text, value};
	let events = services.funding().emitted_facts();
	let settled = events_named(&events, "truapi.funding.quotes_settled");
	assert_eq!(settled.len(), 1);
	assert_eq!(
		(
			value(settled[0], "region"),
			value(settled[0], "superseded"),
			value(settled[0], "issue"),
			value(settled[0], "asked"),
			value(settled[0], "quoted"),
			value(settled[0], "pending"),
			value(settled[0], "first_quote_ms").is_some(),
		),
		(text("eu"), flag(false), text("none"), count(1), count(1), count(0), true)
	);
	assert_events_carry_none_of(&events, &[&intent, "q1", "\"DE\""]);
}

// A session nobody takes expires as the user's own ending, not a fault.
#[test]
fn an_expired_session_reports_an_expected_ending() {
	let services = funding_services();
	let host = RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(host.clone()));
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::Out,
		None,
	))
	.expect("opened")
	.intent;
	let far_future = crate::unix_time::current_unix_millis() + 2 * 24 * 60 * 60 * 1_000;
	futures::executor::block_on(services.funding().commit(far_future, |_| ((), Vec::new())))
		.expect("swept");

	use crate::runtime::funding_telemetry::read::{text, value};
	let events = services.funding().emitted_facts();
	let ended = events_named(&events, "truapi.funding.ended");
	assert_eq!(ended.len(), 1);
	assert_eq!(
		(
			value(ended[0], "outcome"),
			value(ended[0], "direction"),
			value(ended[0], "amount_bucket"),
			ended[0].marker(),
		),
		(text("expired"), text("out"), text("unset"), crate::markers::FUNDING_ENDED)
	);
	assert_events_carry_none_of(&events, &[&intent]);
}

// A provider's screen is reported asked for, opened and closed, with what
// it shows but never its URL; one replaced before the host opened it counts
// as dropped unopened.
#[test]
fn provider_frames_report_their_lifecycle() {
	use crate::runtime::funding_telemetry::{
		FrameClose, FrameTarget,
		read::{flag, text, value},
	};
	let services = funding_services();
	let host = RecordingFundingPlatform::answering(crate::platform::FundingPresentOutcome::Started);
	assert!(services.funding().install_platform(host.clone()));
	let intent = futures::executor::block_on(services.open_funding(
		None,
		new_intent(),
		v01::FundingDirection::In,
		Some(1_000),
	))
	.expect("opened")
	.intent;
	let provider =
		ProductContext::new_with_execution(ProductId::for_test("ramp.dot"), ExecutableKind::Worker);
	let registry = services.funding();
	let first = registry.request_frame(&intent, provider.clone(), FrameTarget::Page);
	let mut second = registry.request_frame(&intent, provider, FrameTarget::App);
	drop(first);
	assert!(registry.open_frame(&intent));
	assert_eq!(futures::executor::block_on(second.opened()), None);
	second.closed(FrameClose::Returned);
	drop(second);

	let frames: Vec<_> = services
		.funding()
		.emitted_facts()
		.into_iter()
		.filter(|event| event.marker().target.starts_with("truapi.funding.frame_"))
		.map(|event| {
			(
				event.marker().target.to_string(),
				value(&event, "target"),
				value(&event, "outcome").or(value(&event, "replaced")),
			)
		})
		.collect();
	let row =
		|name: &str, target: &str, value| (format!("truapi.funding.{name}"), text(target), value);
	assert_eq!(
		frames,
		[
			row("frame_requested", "page", flag(false)),
			row("frame_requested", "app", flag(true)),
			row("frame_closed", "page", text("dropped_unopened")),
			row("frame_opened", "app", None),
			row("frame_closed", "app", text("returned")),
		]
	);
}
