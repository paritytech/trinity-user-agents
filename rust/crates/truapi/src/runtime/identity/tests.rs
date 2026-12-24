//! The in-core lookup reads dotNS over legacy JSON-RPC at one best
//! block. This scripts the Asset Hub node end of those reads: storage values
//! for the pallet keys and `ReviveApi_call` outputs for the contract views, so
//! the whole chain from the best block to classified usernames runs
//! without a network.

use super::*;
use crate::{
	Spawner,
	chain_runtime::{RuntimeChainProvider, RuntimeFailure},
	host_logic::dotns_gateway::{DotnsPopController, StoreFactory, dispatcher_address_key},
	platform::JsonRpcConnection,
	test_support::{
		DOTNS_NAMED_ACCOUNT as ACCOUNT, DOTNS_SQUATTER as SQUATTER,
		dotns_usernames::{CONTROLLER, DISPATCHER, FACTORY, username_view},
	},
};
use alloy_primitives::Address;
use alloy_sol_types::SolCall;
use futures::{StreamExt, channel::mpsc, stream::BoxStream};
use serde_json::{Value as JsonValue, json};
use std::sync::{
	Arc, Mutex,
	atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy)]
enum ScriptedLookup {
	Labels,
	NoRecord,
	Unavailable,
	GatewayMissing,
}

struct ScriptedAssetHub {
	sent: Arc<Mutex<Vec<String>>>,
	sender: Arc<Mutex<Option<mpsc::UnboundedSender<String>>>>,
	receiver: Arc<Mutex<Option<mpsc::UnboundedReceiver<String>>>>,
	lookup: ScriptedLookup,
	lookup_requests: Arc<AtomicUsize>,
}

impl ScriptedAssetHub {
	fn new() -> Self {
		let (sender, receiver) = mpsc::unbounded();
		Self {
			sent: Arc::new(Mutex::new(Vec::new())),
			sender: Arc::new(Mutex::new(Some(sender))),
			receiver: Arc::new(Mutex::new(Some(receiver))),
			lookup: ScriptedLookup::Labels,
			lookup_requests: Arc::new(AtomicUsize::new(0)),
		}
	}

	fn share(&self) -> Self {
		Self {
			sent: self.sent.clone(),
			sender: self.sender.clone(),
			receiver: self.receiver.clone(),
			lookup: self.lookup,
			lookup_requests: self.lookup_requests.clone(),
		}
	}

	fn frames(&self, request: &str) -> Vec<String> {
		let mut offline = false;
		let frames = crate::test_support::legacy_asset_hub_frames(
			request,
			|key| {
				(key == dispatcher_address_key() &&
					!matches!(self.lookup, ScriptedLookup::GatewayMissing))
				.then(|| DISPATCHER.to_vec())
			},
			|dest, input| {
				let label_store =
					*dest == FACTORY && StoreFactory::getLabelStoreCall::abi_decode(input).is_ok();
				if label_store {
					self.lookup_requests.fetch_add(1, Ordering::SeqCst);
					offline = matches!(self.lookup, ScriptedLookup::Unavailable);
				}
				let pending_claims = *dest == CONTROLLER &&
					DotnsPopController::pendingClaimsCall::abi_decode(input).is_ok();
				match self.lookup {
					ScriptedLookup::NoRecord if label_store => crate::test_support::view_output(
						StoreFactory::getLabelStoreCall::abi_encode_returns(&Address::ZERO),
						false,
					),
					ScriptedLookup::NoRecord if pending_claims => crate::test_support::view_output(
						DotnsPopController::pendingClaimsCall::abi_encode_returns(&Vec::new()),
						false,
					),
					_ => username_view(ACCOUNT, dest, input),
				}
			},
		);
		if !offline {
			return frames;
		}
		let request: JsonValue = serde_json::from_str(request).unwrap();
		vec![
			json!({
				"jsonrpc": "2.0",
				"id": request["id"],
				"error": {"code": -32000, "message": "identity lookup offline"}
			})
			.to_string(),
		]
	}
}

struct ScriptedConnection {
	provider: ScriptedAssetHub,
	receiver: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
}

impl JsonRpcConnection for ScriptedConnection {
	fn send(&self, request: String) {
		self.provider.sent.lock().unwrap().push(request.clone());
		let frames = self.provider.frames(&request);
		if let Some(sender) = self.provider.sender.lock().unwrap().as_ref() {
			for frame in frames {
				sender.unbounded_send(frame).unwrap();
			}
		}
	}

	fn responses(&self) -> BoxStream<'static, String> {
		self.receiver.lock().unwrap().take().expect("responses called once").boxed()
	}

	fn close(&self) {
		self.provider.sender.lock().unwrap().take();
	}
}

#[async_trait::async_trait]
impl RuntimeChainProvider for ScriptedAssetHub {
	async fn connect(
		&self,
		_genesis_hash: Vec<u8>,
	) -> Result<Arc<dyn JsonRpcConnection>, RuntimeFailure> {
		Ok(Arc::new(ScriptedConnection {
			receiver: Mutex::new(self.receiver.lock().unwrap().take()),
			provider: self.share(),
		}))
	}
}

fn session_without_usernames(public_key: [u8; 32], identity_account_id: [u8; 32]) -> SessionInfo {
	SessionInfo {
		public_key,
		identity_account_id: Some(identity_account_id),
		lite_username: None,
		full_username: None,
		..crate::test_support::session_info()
	}
}

#[test]
fn in_core_lookup_resolves_usernames_at_the_best_block() {
	let provider = Arc::new(ScriptedAssetHub::new());
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	let session = session_without_usernames([0x11; 32], ACCOUNT);

	let resolved = futures::executor::block_on(resolve_session_identity_with_chain(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		session,
	));

	// The pending claim yields the lite name; the settled store yields the
	// full name with the network TLD stripped and the subname dropped.
	assert_eq!(resolved.lite_username.as_deref(), Some("alice.01"));
	assert_eq!(resolved.full_username.as_deref(), Some("myproject"));
	let calls = provider
		.sent
		.lock()
		.unwrap()
		.iter()
		.filter(|request| request.contains("\"state_call\""))
		.count();
	// protocolRegistry (reverts on the dispatcher), TARGET, pendingClaims,
	// protocolRegistry, get(storeFactory), getLabelStore, tld, one short
	// getLabels page, one isPopIssued per label (alice.01, myproject), then
	// protocolRegistry and protocolVersion, which on a 1.1.0 deployment end the
	// lookup without ownership reads. A repointed chain resolves on the first
	// probe and needs eleven.
	assert_eq!(
		calls, 12,
		"the discovery, label, provenance and release chain is exactly twelve views on a dispatcher chain"
	);
}

/// A pairing host takes a session's usernames from what the lookup answered. dotNS
/// holding no username clears the ones the session carried, so a username
/// read before a wipe does not stay. A failed lookup says nothing about them,
/// so a device that is offline keeps them.
#[test]
fn a_lookup_names_a_session_only_when_dotns_answered() {
	let chain = ChainRuntime::new(Arc::new(ScriptedAssetHub::new()), Spawner::for_test());
	let session = SessionInfo {
		lite_username: Some("stale.07".to_string()),
		..session_without_usernames([0x11; 32], ACCOUNT)
	};
	let found = futures::executor::block_on(lookup_session_identity(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		&session,
	));
	let usernames = |outcome: Result<Option<DotnsIdentity>, String>| {
		outcome
			.ok()
			.map(|record| record.map(DotnsIdentity::into_usernames).unwrap_or_default())
	};

	assert_eq!(
		[usernames(found), usernames(Ok(None)), usernames(Err("offline".into()))],
		[
			Some((Some("alice.01".to_string()), Some("myproject".to_string()))),
			Some((None, None)),
			None
		]
	);
}

/// Labels the controller did not issue are no username, so an identity
/// account holding only those must not stop the root-key fallback.
#[test]
fn root_key_resolves_when_identity_account_labels_are_unissued() {
	let provider = Arc::new(ScriptedAssetHub::new());
	let chain = ChainRuntime::new(provider, Spawner::for_test());
	let session = session_without_usernames(ACCOUNT, SQUATTER);

	let resolved = futures::executor::block_on(resolve_session_identity_with_chain(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		session,
	));

	assert_eq!(
		(resolved.lite_username.as_deref(), resolved.full_username.as_deref()),
		(Some("alice.01"), Some("myproject"))
	);
}

/// Two lookups of one session that overlap read dotNS once between them.
#[test]
fn overlapping_lookups_of_one_session_read_dotns_once() {
	let reads_for = |lookups: usize| {
		let platform = Arc::new(crate::test_support::StubPlatform::default());
		let services = crate::runtime::services::RuntimeServices::new(
			platform.clone(),
			crate::platform::HostInfo {
				name: "Polkadot Mobile".to_string(),
				icon: None,
				version: None,
				platform: truapi::latest::HostPlatform::Unknown,
			},
			crate::test_support::dot_test_stack(),
			crate::Spawner::for_test(),
		);
		let session = session_without_usernames([0x11; 32], ACCOUNT);
		futures::executor::block_on(futures::future::join_all((0..lookups).map(|_| {
			lookup_session_identity(&services.dotns_reads, &services.chain, [0xcc; 32], &session)
		})));
		crate::test_support::recorded_rpc_method_count(&platform.sent_rpc, "chain_getBlockHash")
	};

	assert_eq!(reads_for(2), reads_for(1));
}

fn unnamed_session() -> SessionInfo {
	let mut session = crate::test_support::sso_session_info();
	session.identity_account_id = Some(ACCOUNT);
	session.lite_username = None;
	session.full_username = None;
	session
}

#[test]
fn lookup_failure_preserves_owner_and_does_not_try_root_account() {
	let mut provider = ScriptedAssetHub::new();
	provider.lookup = ScriptedLookup::Unavailable;
	let provider = Arc::new(provider);
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	let session = unnamed_session();
	futures::executor::block_on(lookup_session_identity(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		&session,
	))
	.unwrap_err();
	assert_eq!(provider.lookup_requests.load(Ordering::SeqCst), IDENTITY_LOOKUP_MAX_ATTEMPTS,);
}

#[test]
fn successful_empty_lookup_is_not_unavailability() {
	let mut provider = ScriptedAssetHub::new();
	provider.lookup = ScriptedLookup::NoRecord;
	let provider = Arc::new(provider);
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	let mut session = unnamed_session();
	session.public_key = ACCOUNT;
	let original = session.clone();
	let identity = futures::executor::block_on(lookup_session_identity(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		&session,
	))
	.unwrap();
	assert_eq!(identity, None);
	assert_eq!(session, original);
	assert_eq!(
		provider.lookup_requests.load(Ordering::SeqCst),
		1,
		"confirmed absence is not retried",
	);
}

#[test]
fn missing_gateway_is_unavailable_not_missing_username() {
	let mut provider = ScriptedAssetHub::new();
	provider.lookup = ScriptedLookup::GatewayMissing;
	let chain = ChainRuntime::new(Arc::new(provider), Spawner::for_test());
	let session = unnamed_session();
	let original = session.clone();
	let error = futures::executor::block_on(lookup_session_identity(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		&session,
	))
	.unwrap_err();
	assert!(error.contains("gateway is not deployed"), "{error}");
	assert_eq!(session, original);
}

#[test]
fn cached_username_stays_on_its_session_without_chain_lookup() {
	let provider = Arc::new(ScriptedAssetHub::new());
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	let mut session = unnamed_session();
	session.lite_username = Some("alice.01".to_string());
	let original = session.clone();
	let resolved = futures::executor::block_on(resolve_session_identity_with_chain(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0; 32],
		session,
	));
	assert_eq!(resolved, original);
	assert_eq!(provider.lookup_requests.load(Ordering::SeqCst), 0);
}

#[test]
fn unavailable_lookup_keeps_installation_session_unchanged() {
	let mut provider = ScriptedAssetHub::new();
	provider.lookup = ScriptedLookup::Unavailable;
	let provider = Arc::new(provider);
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	let session = unnamed_session();
	let original = session.clone();

	let resolved = futures::executor::block_on(resolve_session_identity_with_chain(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		session,
	));

	assert_eq!(resolved, original, "failed discovery must not replace the session owner");
	assert_eq!(provider.lookup_requests.load(Ordering::SeqCst), IDENTITY_LOOKUP_MAX_ATTEMPTS,);
}

#[test]
fn missing_asset_hub_is_unavailable_not_missing_username() {
	let provider = Arc::new(ScriptedAssetHub::new());
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	let session = unnamed_session();
	let error = futures::executor::block_on(lookup_session_identity(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0; 32],
		&session,
	))
	.unwrap_err();

	assert!(error.contains("no Asset Hub configured"), "{error}");
	assert!(provider.sent.lock().unwrap().is_empty());
}

#[test]
fn explicit_lookup_does_not_hide_unavailability_behind_cached_username() {
	let mut provider = ScriptedAssetHub::new();
	provider.lookup = ScriptedLookup::GatewayMissing;
	let chain = ChainRuntime::new(Arc::new(provider), Spawner::for_test());
	let mut session = unnamed_session();
	session.lite_username = Some("alice.01".to_string());
	let original = session.clone();
	let error = futures::executor::block_on(lookup_session_identity(
		&DotnsReads::new(Spawner::for_test()),
		&chain,
		[0xcc; 32],
		&session,
	))
	.unwrap_err();

	assert!(error.contains("gateway is not deployed"), "{error}");
	assert_eq!(session, original);
}
