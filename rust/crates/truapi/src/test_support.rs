//! Shared fixtures for the runtime test modules: a stub platform, a
//! recording json-rpc connection, and SSO statement/frame builders.

/// Standalone source snapshots carry the workspace inputs beside the crate.
/// Never look for the original workspace in a downstream application's parents.
pub(crate) fn source_workspace() -> std::path::PathBuf {
	let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
	let bundled = manifest_dir.join("upstream");
	if bundled.is_dir() {
		return bundled;
	}
	assert!(manifest_dir.ends_with("rust/crates/truapi"), "missing upstream workspace fixtures");
	manifest_dir.ancestors().nth(3).expect("source workspace").to_owned()
}

use std::{
	collections::VecDeque,
	sync::{
		Arc, Mutex,
		atomic::{AtomicBool, AtomicUsize, Ordering},
	},
	task::{Context, Poll},
};

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
#[cfg(target_arch = "wasm32")]
use web_time::Duration;

use crate::{
	chain_runtime::{GenesisCheck, GenesisHashes},
	host_internal::sso_messages::{RemoteMessage, RemoteMessageData, v1},
	host_logic::{
		session::{SessionInfo, SsoSessionInfo},
		sso::pairing,
		statement_store::SUBMIT_STATEMENT_METHOD,
	},
};

use crate::platform::{
	AccountAccessReview, AuthPresenter, AuthState, ChainProvider, ChatAuthorityReview,
	ContentReview, CoreStorage as PlatformCoreStorage, CoreStorageKey, CreateTransactionReview,
	Features as PlatformFeatures, HopProvider, HostInfo, JsonRpcConnection, LocaleHost,
	MainPurseChatPaymentReview, NativeChatFileExportRequest, NativeChatFilePickRequest,
	NativeChatFilesHost, NativeChatPickedFile, Navigation as PlatformNavigation,
	NftPurseDrainReview, Notifications as PlatformNotifications, PairingHostConfig,
	Permissions as PlatformPermissions, PlatformInfo, PreimageHost, ProductContext, ProductId,
	ProductStorage as PlatformProductStorage, ProductStorageKey, ProductSubtreeReview,
	ProfileDisclosureReview, ProviderError, ResourceAllocationReview, SignPayloadReview,
	SignRawReview, SignVrfReview, StatementStoreProductSignReview, ThemeHost, UserConfirmation,
	UserConfirmationReview,
};
use futures::{
	Stream,
	stream::{self, BoxStream, StreamExt},
};
use parity_scale_codec::{Decode, Encode};
use schnorrkel::{ExpansionMode, MiniSecretKey};
use truapi::{
	latest, v01,
	versioned::{
		account::{HostAccountCreateProofRequest, HostAccountGetAliasRequest},
		resource_allocation::HostRequestResourceAllocationRequest,
	},
};
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519SecretKey};

#[cfg(not(target_arch = "wasm32"))]
mod announcing_watched_storage;
pub(crate) mod dotns_usernames;
mod legacy_asset_hub;
mod memory_core_storage;
mod scripted_chain;
mod tests;

#[cfg(not(target_arch = "wasm32"))]
pub use announcing_watched_storage::{
	ASSET_HUB_METADATA_BYTES, AnnouncingWatchedStorage, WatchAnnouncement, asset_hub_metadata,
};
pub use dotns_usernames::{
	DOTNS_NAMED_ACCOUNT, DOTNS_SQUATTER, dotns_usernames_frames, dotns_usernames_frames_for,
	dotns_usernames_responder, respond_to_lookup_reads,
};
pub use legacy_asset_hub::{legacy_asset_hub_frames, view_output};
pub use memory_core_storage::MemoryCoreStorage;

pub use scripted_chain::{
	FollowRefusal, ScriptedChainHead, ScriptedProvider, extract_id, later_notification_sender,
	notification_sender, sent_count, wait_for_sent,
};

/// Response frames produced for an incoming JSON-RPC request.
pub type RpcResponder = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// Gates holding the answer to the next request whose frame contains the
/// key, usually a method name, until the receiver fires; each is spent by
/// the first request it matches.
pub type MethodGates = Arc<Mutex<Vec<(&'static str, futures::channel::oneshot::Receiver<()>)>>>;

/// Response frames produced for an incoming JSON-RPC request on a connection
/// opened for the chain with this genesis hash.
pub type ChainRpcResponder = Arc<dyn Fn([u8; 32], &str) -> Vec<String> + Send + Sync>;

/// What a recording worker engine was asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerTransition {
	/// The manager started an attempt.
	Start,
	/// The manager stopped a launch.
	Stop,
}

/// A closure serves as the launch of a test engine: stopping the launch calls it.
impl<F: Fn() + Send + Sync> crate::WorkerLaunch for F {
	fn stop(&self) {
		self();
	}
}

/// People metadata whose `Honour` pallet has no `clear` call and stores every
/// point as a vote.
pub const PEOPLE_METADATA: &[u8] =
	include_bytes!("../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// Metadata of `next-people-paseo` at individuality-community `96a2438`, whose
/// `Honour` pallet has `clear` and stores a point as a vote or a cleared point.
pub const PEOPLE_METADATA_WITH_CLEAR: &[u8] =
	include_bytes!("../tests/fixtures/next-people-paseo-metadata-v16.scale");

/// People metadata without the `Honour` pallet.
pub const PEOPLE_METADATA_WITHOUT_HONOUR: &[u8] =
	include_bytes!("../tests/fixtures/paseo-next-v2-metadata.scale");

/// The answers a People chain client needs to open on `metadata`.
pub fn people_chain(metadata: &[u8]) -> Vec<(&'static str, String)> {
	vec![
		(
			"state_getRuntimeVersion",
			r#"{"specVersion":1000000,"transactionVersion":1}"#.to_string(),
		),
		("chain_getBlockHash", format!(r#""0x{}""#, hex::encode([0u8; 32]))),
		(
			"Metadata_metadata_at_version",
			format!(r#""0x{}""#, hex::encode(Some(metadata.to_vec()).encode())),
		),
	]
}

/// Block until `condition` holds, failing with `message` after two seconds.
/// Background runtime tasks run on their own threads, so a test that observes
/// their effects polls for them instead of assuming an ordering.
pub fn wait_until(mut condition: impl FnMut() -> bool, message: &str) {
	let deadline = std::time::Instant::now() + Duration::from_secs(2);
	while !condition() {
		assert!(std::time::Instant::now() < deadline, "{message}");
		std::thread::sleep(Duration::from_millis(5));
	}
}

/// The next item of `stream`, failing the test rather than hanging when none
/// comes within two seconds.
#[cfg(not(target_arch = "wasm32"))]
pub fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
	let timeout = futures_timer::Delay::new(Duration::from_secs(2));
	match futures::executor::block_on(futures::future::select(stream.next(), timeout)) {
		futures::future::Either::Left((item, _)) => item,
		futures::future::Either::Right(_) => panic!("nothing came"),
	}
}

/// A profile host that records every contact avatar placement it is handed,
/// by product, and answers each with `answer`, `Ok` when unset.
#[derive(Default)]
pub(crate) struct RecordingAvatarHost {
	pub(crate) placed: Mutex<Vec<(String, crate::platform::PlacedAvatars)>>,
	pub(crate) answer: Option<v01::HostProfilePlaceContactAvatarsError>,
}

impl RecordingAvatarHost {
	/// Every placement handed over so far, oldest first.
	pub(crate) fn placements(&self) -> Vec<(String, crate::platform::PlacedAvatars)> {
		self.placed.lock().expect("placed mutex poisoned").clone()
	}

	/// Block until the host has been handed `count` placements, then return
	/// them. Redraws and clears run on background tasks.
	pub(crate) fn wait_for(&self, count: usize) -> Vec<(String, crate::platform::PlacedAvatars)> {
		wait_until(
			|| self.placements().len() >= count,
			"the host was not handed the expected avatar placements",
		);
		self.placements()
	}
}

#[async_trait::async_trait]
impl crate::platform::ProfilePlatform for RecordingAvatarHost {
	async fn present_profile(
		&self,
		_product: &ProductContext,
		_request: v01::HostProfilePresentRequest,
	) -> Result<(), v01::HostProfilePresentError> {
		Ok(())
	}

	async fn place_contact_avatars(
		&self,
		product: &ProductContext,
		placed: crate::platform::PlacedAvatars,
	) -> Result<(), v01::HostProfilePlaceContactAvatarsError> {
		self.placed
			.lock()
			.expect("placed mutex poisoned")
			.push((product.product_id.to_string(), placed));
		self.answer.clone().map_or(Ok(()), Err)
	}
}

/// The wait [`finish`] is given for work that ends once a scripted node has
/// answered.
#[cfg(not(target_arch = "wasm32"))]
pub const ANSWER_WAIT: Duration = Duration::from_secs(2);

/// The output of `future`, failing the test rather than hanging when it does
/// not finish within `wait`.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish<F: core::future::Future>(wait: Duration, future: F) -> F::Output {
	let timeout = futures_timer::Delay::new(wait);
	let future = core::pin::pin!(future);
	match futures::executor::block_on(futures::future::select(future, timeout)) {
		futures::future::Either::Left((output, _)) => output,
		futures::future::Either::Right(_) => panic!("the future did not finish within {wait:?}"),
	}
}

/// Test hook invoked after each recorded auth state.
pub type AuthStateHook = Arc<dyn Fn(&AuthState) + Send + Sync>;
/// Test hook invoked after an auth-session write is recorded.
pub type StorageWriteHook = Arc<dyn Fn() + Send + Sync>;

/// Minimal Platform impl that only answers `feature_supported`. Every
/// other callback returns a unit value or empty stream, so the runtime
/// can exercise its delegation paths without pulling in a real backend.
#[derive(Default)]
pub struct StubPlatform {
	pub native_chat_files: Option<Arc<dyn NativeChatFilesHost>>,
	pub guard_main_purse_storage: bool,
	pub main_purse_storage_accesses: AtomicUsize,
	pub calling_confirmed: bool,
	pub calling_error: Option<&'static str>,
	pub calling_reviews: Arc<Mutex<Vec<crate::platform::CallingReview>>>,
	pub core_storage_changes: Arc<Mutex<Vec<CoreStorageKey>>>,
	pub session_storage: Mutex<Option<Option<Vec<u8>>>>,
	pub device_permission_decisions:
		Mutex<std::collections::VecDeque<crate::platform::PermissionDecision>>,
	pub device_permission_requests: Mutex<Vec<v01::HostDevicePermissionRequest>>,
	/// Product passed to each permission prompt, in order.
	pub permission_prompt_products: Mutex<Vec<ProductContext>>,
	pub remote_permission_denied: bool,
	pub remote_permission_decisions:
		Mutex<std::collections::VecDeque<crate::platform::PermissionDecision>>,
	pub remote_permission_gate: Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	/// Every `remote_permission` request, in order, so a test can assert which
	/// domains reached the prompt and that a stored grant suppresses a re-ask.
	pub remote_permission_requests: Arc<Mutex<Vec<v01::RemotePermissionRequest>>>,
	/// URLs handed to `navigate_to`. Empty means the gate blocked before the
	/// platform was ever reached.
	pub navigations: Arc<Mutex<Vec<String>>>,
	/// Optional activation batch used to exercise the runtime's batch bound.
	pub notification_activations: Option<v01::NotificationActivations>,
	pub account_alias_confirmed: bool,
	pub account_alias_error: Option<&'static str>,
	pub create_proof_confirmed: bool,
	pub create_proof_error: Option<&'static str>,
	pub account_access_confirmed: bool,
	pub account_access_error: Option<&'static str>,
	pub account_access_reviews: Arc<Mutex<Vec<AccountAccessReview>>>,
	/// Holds the account-access prompt open until the sender fires.
	pub account_access_confirmation_gate: Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	/// Permission answers retain their lifetime separately from action confirmations.
	pub permission_confirmation_decisions:
		Mutex<std::collections::VecDeque<crate::platform::PermissionDecision>>,
	/// Inverted so the derived default (`false`) approves, matching the
	/// pre-consent behavior where a cold own-account resolve was not gated.
	pub profile_disclosure_confirmed: bool,
	pub profile_disclosure_error: Option<&'static str>,
	pub profile_disclosure_reviews: Arc<Mutex<Vec<ProfileDisclosureReview>>>,
	pub product_subtree_denied: bool,
	pub product_subtree_reviews: Arc<Mutex<Vec<ProductSubtreeReview>>>,
	pub nft_purse_drain_confirmed: bool,
	pub nft_purse_drain_reviews: Arc<Mutex<Vec<NftPurseDrainReview>>>,
	pub content_confirmed: bool,
	/// Every `Content` review passed to `confirm_user_action`, in order.
	pub content_reviews: Arc<Mutex<Vec<ContentReview>>>,
	/// Every Honour sheet shown, in order.
	pub honour_reviews: Arc<Mutex<Vec<crate::platform::HonourReview>>>,
	/// Every Honour sheet is declined instead of confirmed.
	pub honour_declined: bool,
	/// Pause the first Honour sheet until the test releases it.
	pub honour_confirmation_gate: Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	/// Pause the first RPC answer after the user confirms an Honour sheet until
	/// the test releases it, through `rpc_method_responses_gate`.
	pub honour_registration_gate: Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	pub identity_disclosure_confirmed: bool,
	pub identity_disclosure_error: Option<&'static str>,
	pub identity_disclosure_calls: Arc<AtomicUsize>,
	pub chat_authority_confirmed: bool,
	pub chat_authority_error: Option<&'static str>,
	pub chat_authority_reviews: Arc<parking_lot::Mutex<Vec<ChatAuthorityReview>>>,
	/// One-shot payment decisions are independent of every reusable permission.
	/// The derived default denies spending.
	pub main_purse_chat_payment_confirmed: bool,
	pub main_purse_chat_payment_error: Option<&'static str>,
	pub main_purse_chat_payment_reviews: Arc<Mutex<Vec<MainPurseChatPaymentReview>>>,
	/// Pause disclosure consent to exercise session changes while the UI awaits.
	pub identity_disclosure_confirmation_gate:
		parking_lot::Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	pub sign_payload_confirmed: bool,
	/// Every `SignPayload` review passed to `confirm_user_action`, in order.
	/// Empty proves an AutoSigning grant suppressed the prompt.
	pub sign_payload_reviews: Arc<Mutex<Vec<SignPayloadReview>>>,
	pub sign_payload_error: Option<&'static str>,
	pub sign_raw_confirmed: bool,
	pub sign_raw_error: Option<&'static str>,
	pub sign_raw_reviews: Arc<Mutex<Vec<SignRawReview>>>,
	pub sign_vrf_confirmed: bool,
	pub sign_vrf_error: Option<&'static str>,
	pub sign_vrf_reviews: Arc<Mutex<Vec<SignVrfReview>>>,
	/// Every `StatementStoreProductSign` review passed to `confirm_user_action`, in order.
	pub statement_store_product_sign_reviews: Arc<Mutex<Vec<StatementStoreProductSignReview>>>,
	pub create_transaction_confirmed: bool,
	/// Every `CreateTransaction` review passed to `confirm_user_action`, in
	/// order. Empty proves an AutoSigning grant suppressed the prompt.
	pub create_transaction_reviews: Arc<Mutex<Vec<CreateTransactionReview>>>,
	pub create_transaction_error: Option<&'static str>,
	/// Pause a transaction review until the test releases its confirmation.
	pub create_transaction_confirmation_gate:
		Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	pub resource_allocation_confirmed: bool,
	pub resource_allocation_error: Option<&'static str>,
	/// Pause a resource review until the test releases its confirmation.
	pub resource_allocation_confirmation_gate:
		Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	/// Every `ResourceAllocation` review passed to `confirm_user_action`, in order.
	pub resource_allocation_reviews: Arc<Mutex<Vec<ResourceAllocationReview>>>,
	pub session_blob: Option<Vec<u8>>,
	pub session_error: Option<&'static str>,
	pub session_clears: Arc<Mutex<usize>>,
	pub session_writes: Arc<Mutex<Vec<Vec<u8>>>>,
	pub on_auth_session_write: Arc<Mutex<Option<StorageWriteHook>>>,
	/// Every `auth_state_changed` emission in order.
	pub auth_states: Arc<Mutex<Vec<AuthState>>>,
	/// Invoked after each recorded auth state, outside any stub lock, so a
	/// test can react to a transition (e.g. cancel the login it observes).
	pub on_auth_state: Arc<Mutex<Option<AuthStateHook>>>,
	/// When true, `subscribe_theme` returns a never-ending stream.
	pub theme_stream_pending: bool,
	/// Set when the pending theme stream is dropped.
	pub theme_stream_dropped: Arc<AtomicBool>,
	pub pairing_success_response: bool,
	/// Deliver an authenticated wallet pending status and then stay open.
	pub pairing_pending_response: bool,
	/// Deliver a wallet failure status on the pairing subscription.
	pub pairing_failure_response: bool,
	/// Deliver the pairing success statement only through a snapshot
	/// query page; the live subscription stays silent.
	pub pairing_success_via_query: bool,
	/// Acknowledge the pairing subscription and then publish nothing, the
	/// shape a peer answering on a different SSO envelope presents: subscribed
	/// to the topic, with no statement this host can open ever arriving.
	pub pairing_silent_after_subscribe: bool,
	pub notification_id: u32,
	pub pushed_notifications: Arc<Mutex<Vec<latest::HostPushNotificationRequest>>>,
	pub cancelled_notifications: Arc<Mutex<Vec<u32>>>,
	pub receiving_authority: parking_lot::Mutex<Option<crate::platform::ReceivingAuthority>>,
	pub receiving_consent: AtomicBool,
	pub receiving_prompts: AtomicUsize,
	pub receiving_consent_gate: parking_lot::Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
	pub receiving_write_failure: AtomicBool,
	pub sent_rpc: Arc<Mutex<Vec<String>>>,
	pub rpc_responses: Vec<String>,
	/// Frames keyed by request contents, including subscription events.
	pub rpc_responder: Option<RpcResponder>,
	/// Like `rpc_responder`, and also told which chain the connection was
	/// opened for, so one platform can serve several chains differently.
	/// `rpc_responder` wins when both are set.
	pub chain_rpc_responder: Option<ChainRpcResponder>,
	/// Responses keyed by JSON-RPC method, answered as each request arrives with
	/// that request's own id echoed back. A `state_call` is keyed by the runtime
	/// API it names instead, so metadata and view-function reads stay separable.
	///
	/// Unlike `rpc_responses` this assumes nothing about request order and waits
	/// indefinitely for the next request, so a slow step between two requests
	/// cannot outrun the response pump. Prefer it whenever a test drives a path
	/// that decodes metadata or does other work between calls.
	pub rpc_method_responses: Vec<(&'static str, String)>,
	/// Pause the next `rpc_method_responses` answer until the test releases
	/// it.
	pub rpc_method_responses_gate: Arc<Mutex<Option<futures::channel::oneshot::Receiver<()>>>>,
	/// Hold the frames answering the next request whose frame contains each
	/// key, usually a method name, until its receiver fires, so a chain
	/// answer stays in flight while the test acts on the host. Applies to
	/// `rpc_responder` answers.
	pub rpc_method_gates: MethodGates,
	/// The chains the core builds as V5 general transactions; none by
	/// default, so every chain is built as V4.
	pub transaction_extension_versions: crate::platform::ExtensionVersionMap,
	pub sso_response_script: Option<SsoResponseScript>,
	/// How many SSO subscriptions get dotli's halt error before any is
	/// acknowledged.
	pub sso_halted_subscribes: usize,
	/// Every genesis hash handed to `connect`, in order. Lets a test assert
	/// *which* chain a lookup reached, not merely that it reached one: the
	/// hashes a host is configured with are same-typed `[u8; 32]` passed
	/// positionally, so a transposed pair still connects and still answers.
	pub chain_connects: Arc<Mutex<Vec<[u8; 32]>>>,
	/// Host-private, no-network HOP script. Unconfigured fixtures fail closed.
	pub hop_provider: Option<Arc<dyn HopProvider>>,
	/// When set, `connect` fails with this reason.
	pub chain_connect_error: Option<&'static str>,
	/// Reasons the next `connect` calls fail with, in order, each as a
	/// transport failure a later attempt can outlast. Then `connect` succeeds.
	pub chain_connect_failures: Mutex<std::collections::VecDeque<&'static str>>,
	/// When set, `connect` to this one chain fails, while every other chain
	/// still connects.
	pub unreachable_genesis: Option<[u8; 32]>,
	/// When true, the connection's response stream ends instead of staying
	/// pending. A follow opened over it then yields `None` rather than waiting
	/// out `OPERATION_TIMEOUT`, which is the difference between a test that
	/// asserts a lookup failed and a test that spends ten seconds proving it.
	pub chain_responses_end: bool,
	/// When true, `connect` stays pending forever.
	/// Hold every core-storage read pending forever, standing in for a host
	/// callback that is never answered.
	pub core_storage_pending: bool,
	/// Substitute storage for wallet lifecycle tests.
	pub core_storage_override: Option<Arc<dyn PlatformCoreStorage>>,
	/// Pause the next matching core read until its test releases it.
	pub core_storage_read_gate:
		parking_lot::Mutex<Option<(String, futures::channel::oneshot::Receiver<()>)>>,
	pub chain_connect_pending: bool,
	/// Set when a `chain_connect_pending` connect future is dropped.
	pub pending_connect_dropped: Arc<AtomicBool>,
	/// When set, a chain connect hands its connection over only once this
	/// fires, as a browser host's `chainConnect` settles after it dialled.
	pub chain_connect_handover:
		Option<futures::future::Shared<futures::channel::oneshot::Receiver<()>>>,
	/// How many chain connections were closed.
	pub chain_closes: Arc<AtomicUsize>,
	/// Value returned by `lookup_preimage`, if any. Tests set this to a
	/// forged value to exercise the in-core integrity check.
	pub preimage_lookup_value: Option<Vec<u8>>,
	pub local_storage: Arc<Mutex<std::collections::HashMap<String, Vec<u8>>>>,
	/// Mutable per-slot faults let lifecycle tests recover without replacing
	/// the backing platform (and thereby bypassing process-local ownership).
	pub core_read_failures: parking_lot::Mutex<std::collections::HashSet<String>>,
	pub core_write_failures: parking_lot::Mutex<std::collections::HashSet<String>>,
	/// Every product storage write that reached the platform, in order, so a
	/// test can see which writes the core skipped.
	pub local_storage_writes: Arc<Mutex<Vec<StorageWrite>>>,
	/// Open `subscribe_storage` streams by namespaced key; `write` and
	/// `clear` push each change to the matching ones.
	pub storage_subscribers: Arc<Mutex<Vec<(String, StorageChangeSender)>>>,
	/// When set, product/core storage reads fail with this reason.
	pub local_storage_error: Option<&'static str>,
	/// When set, only `PermissionAuthorization` reads fail. Narrower than
	/// `local_storage_error`, which fails every key: a test that needs the
	/// manifest cache to answer while the stored permission decision is
	/// unreadable cannot use the broad knob.
	pub permission_storage_error: Option<&'static str>,
	/// When set, listing product storage keys fails with this reason while
	/// every other storage call works.
	pub product_storage_listing_error: Mutex<Option<&'static str>>,
}

/// One product storage write as the platform saw it: namespaced key and bytes.
pub type StorageWrite = (String, Vec<u8>);

/// Sender side of one stubbed storage subscription.
pub type StorageChangeSender = futures::channel::mpsc::UnboundedSender<
	Result<v01::HostLocalStorageChangeItem, v01::GenericError>,
>;

impl StubPlatform {
	/// Fail every open subscription on `key`, as a host whose store broke
	/// mid-stream would.
	pub fn fail_storage_subscriptions(&self, key: &str, reason: &str) {
		self.storage_subscribers
			.lock()
			.expect("storage subscribers mutex poisoned")
			.retain(|(subscribed, tx)| {
				subscribed != key ||
					tx.unbounded_send(Err(v01::GenericError { reason: reason.to_string() }))
						.is_ok()
			});
	}

	fn push_storage_change(&self, key: &str, value: Option<Vec<u8>>) {
		self.storage_subscribers
			.lock()
			.expect("storage subscribers mutex poisoned")
			.retain(|(subscribed, tx)| {
				subscribed != key ||
					tx.unbounded_send(Ok(v01::HostLocalStorageChangeItem {
						value: value.clone(),
					}))
					.is_ok()
			});
	}
}

/// Scripted peer behavior for the recording connection's SSO exchange.
#[derive(Clone)]
pub enum SsoResponseScript {
	/// Peer acknowledges the request and replies with `response`.
	Success { session: SessionInfo, response: Box<RemoteMessage> },
	/// Peer acknowledges each request and replies with the next of
	/// `responses`, one request per connection.
	Sequence { session: SessionInfo, responses: Arc<Mutex<VecDeque<RemoteMessage>>> },
	/// Peer acknowledges the request and then sends `Disconnected`.
	PeerDisconnect { session: SessionInfo },
}

struct PendingThemeStream {
	dropped: Arc<AtomicBool>,
}

impl Drop for PendingThemeStream {
	fn drop(&mut self) {
		self.dropped.store(true, Ordering::SeqCst);
	}
}

impl Stream for PendingThemeStream {
	type Item = Result<v01::HostThemeSubscribeItem, v01::GenericError>;

	fn poll_next(
		self: std::pin::Pin<&mut Self>,
		_cx: &mut Context<'_>,
	) -> Poll<Option<Self::Item>> {
		Poll::Pending
	}
}

/// First `Pairing` deeplink recorded on `auth_states`, if any.
pub fn first_pairing_deeplink(auth_states: &Mutex<Vec<AuthState>>) -> Option<String> {
	auth_states
		.lock()
		.expect("auth state list mutex poisoned")
		.iter()
		.find_map(|state| match state {
			AuthState::Pairing { deeplink } => Some(deeplink.clone()),
			_ => None,
		})
}

/// Default stub platform wrapped in an `Arc`.
pub fn stub_platform() -> Arc<StubPlatform> {
	Arc::new(StubPlatform::default())
}

/// Identity of every [`test_stack`].
pub const TEST_STACK_ID: &str = "test-stack";

/// A stack on `tld` over these chains, without a relay. Reserved values are
/// allowed, so a test may run on `dot`.
pub fn test_stack(
	tld: &str,
	people: [u8; 32],
	bulletin: [u8; 32],
	asset_hub: [u8; 32],
) -> crate::platform::Stack {
	let identity = crate::platform::StackIdentity {
		id: TEST_STACK_ID.to_string(),
		generation: "test-generation".to_string(),
	};
	let chains = crate::platform::StackChains { relay: None, asset_hub, people, bulletin };
	let allowed = crate::platform::ReservedValuesPolicy::ALLOWED;
	crate::platform::Stack::new(
		identity,
		"paseo".to_string(),
		tld.to_string(),
		chains,
		Vec::new(),
		&allowed,
	)
	.expect("test stack is valid")
}

/// The run of a [`test_stack`] over People `[0; 32]`, Bulletin `[0xbb; 32]`
/// and `asset_hub`: what a cached manifest must name to be read on it.
pub fn test_run(asset_hub: [u8; 32]) -> crate::platform::StackRun {
	test_stack("paseo", [0; 32], [0xbb; 32], asset_hub).run()
}

/// A genesis hash no [`StubPlatform`] serves: `connect` to it always fails.
///
/// A fixture whose tests script or count chain RPC names it as its Asset Hub,
/// so the username lookup a session activation starts on another thread sends
/// nothing to the stub's chain.
pub const UNSERVED_GENESIS: [u8; 32] = [0xfe; 32];

/// The stack most runtime tests run on: [`test_stack`] on `dot`, the TLD
/// their products are under, with People `[0; 32]`, Bulletin `[0xbb; 32]` and
/// Asset Hub `[0xcc; 32]`.
pub fn dot_test_stack() -> crate::platform::Stack {
	test_stack("dot", [0; 32], [0xbb; 32], [0xcc; 32])
}

/// [`dot_test_stack`]'s chains on `paseo`, for a test of a stack with a TLD
/// of its own.
pub fn paseo_test_stack() -> crate::platform::Stack {
	test_stack("paseo", [0; 32], [0xbb; 32], [0xcc; 32])
}

/// The key [`sign_test_descriptor`] signs with.
const TEST_STACK_SECRET: [u8; 32] = [0x5e; 32];

/// A descriptor for a stack on `tld` over a relay and these chains, ready for
/// [`sign_test_descriptor`]. Its `network` is always `paseo`; none of the TLD
/// or reserved-value checks read it.
pub fn test_descriptor(
	tld: &str,
	people: [u8; 32],
	bulletin: [u8; 32],
	asset_hub: [u8; 32],
) -> serde_json::Value {
	let chains = [
		test_descriptor_chain("Relay", [0x01; 32], None),
		test_descriptor_chain("AssetHub", asset_hub, Some(1000)),
		test_descriptor_chain("People", people, Some(1004)),
		test_descriptor_chain("Bulletin", bulletin, Some(1010)),
	];
	serde_json::json!({
		"$v": 1,
		"sequence": 1,
		"generation": "test",
		"id": "test",
		"name": "Test",
		"network": "paseo",
		"tld": tld,
		"chains": chains,
		"services": [],
	})
}

/// One `chains` entry of a test descriptor.
pub fn test_descriptor_chain(
	role: &str,
	genesis: [u8; 32],
	para_id: Option<u32>,
) -> serde_json::Value {
	let mut chain = serde_json::json!({
		"role": role,
		"genesisHash": format!("0x{}", hex::encode(genesis)),
		"rpc": ["wss://rpc.test.invalid"],
	});
	if let Some(para_id) = para_id {
		chain["paraId"] = para_id.into();
	}
	chain
}

/// What a genesis check heard, in order.
#[derive(Default)]
pub struct HeardAnswers(Mutex<Vec<GenesisHashes>>);

impl GenesisCheck for HeardAnswers {
	fn chain_answered(&self, hashes: GenesisHashes) {
		self.0.lock().expect("heard answers mutex poisoned").push(hashes);
	}
}

impl HeardAnswers {
	/// Every answer heard so far.
	pub fn heard(&self) -> Vec<GenesisHashes> {
		self.0.lock().expect("heard answers mutex poisoned").clone()
	}
}

/// The People chain the test stack is published on.
pub const TEST_STACK_PEOPLE: [u8; 32] = [0xa1; 32];

/// The People chain the test stack is published on after a wipe. No test
/// bundles a stack on it, so a copy that names it always changes the chain.
pub const TEST_STACK_WIPED_PEOPLE: [u8; 32] = [0xa9; 32];

/// The test stack's descriptor as published at `sequence` in `generation`,
/// with People on `people`, Bulletin on `[0xbb; 32]` and Asset Hub on
/// `[0xcc; 32]`. A wipe is a higher `sequence`, another `generation` and
/// another `people`.
pub fn published_test_descriptor(
	sequence: u32,
	generation: &str,
	people: [u8; 32],
) -> serde_json::Value {
	let mut descriptor = test_descriptor("paseo", people, [0xbb; 32], [0xcc; 32]);
	descriptor["sequence"] = sequence.into();
	descriptor["generation"] = generation.into();
	descriptor
}

/// The test stack's descriptor at `sequence`, on the bundled chains and
/// generation.
pub fn published_test_descriptor_at(sequence: u32) -> serde_json::Value {
	published_test_descriptor(sequence, "first", TEST_STACK_PEOPLE)
}

/// `descriptor` moved to the `testnet` TLD.
pub fn on_testnet(mut descriptor: serde_json::Value) -> serde_json::Value {
	descriptor["tld"] = "testnet".into();
	descriptor
}

/// `descriptor` without its Bulletin chain. It still passes the descriptor
/// rules, but the core cannot run it.
pub fn without_bulletin(mut descriptor: serde_json::Value) -> serde_json::Value {
	descriptor["chains"]
		.as_array_mut()
		.expect("chains is an array")
		.retain(|chain| chain["role"] != "Bulletin");
	descriptor
}

/// The `ETag` every [`stored_test_record`] carries.
const STORED_TEST_ETAG: &str = "\"stored\"";

/// The record a store holds once a reader stored `descriptor`, fetched at
/// the Unix time `fetched_at` and served with an `ETag`.
pub fn stored_test_record(descriptor: &serde_json::Value, fetched_at: i64) -> Vec<u8> {
	let (link, bytes) = sign_test_descriptor(descriptor);
	let pointer = trinity_stack::Pointer::from_link(&link).expect("test link is a stack link");
	let served = trinity_stack::Served::Document { bytes: &bytes, etag: Some(STORED_TEST_ETAG) };
	trinity_stack::StackReader::new(trinity_stack::Refresh::Never)
		.fetched(&pointer, served, fetched_at)
		.expect("the copy passes the descriptor rules")
		.stored
		.expect("a first copy is stored")
}

/// The status of a core running `descriptor`, neither stale nor expired, with
/// no restart pending.
pub fn stack_status(
	descriptor: &serde_json::Value,
	last_refresh: Option<crate::platform::StackRefreshOutcome>,
) -> crate::platform::StackStatus {
	let plain: trinity_stack::Descriptor =
		serde_json::from_value(descriptor.clone()).expect("test descriptor is valid");
	crate::platform::StackStatus {
		descriptor: serde_json::to_string(&plain).expect("a descriptor always serialises"),
		generation: plain.generation,
		stale: false,
		expired: false,
		restart_required: false,
		last_refresh,
		mismatches: Vec::new(),
	}
}

/// The outcome of fetching a copy on another TLD.
pub fn refused_for_its_tld() -> Option<crate::platform::StackRefreshOutcome> {
	refused_for_pinned("tld")
}

/// The outcome of fetching a copy that changes `field`, which the bundled
/// copy pins.
pub fn refused_for_pinned(field: &str) -> Option<crate::platform::StackRefreshOutcome> {
	Some(crate::platform::StackRefreshOutcome::Refused {
		reason: format!("stack descriptor changes {field}, which its first copy pins"),
	})
}

/// The `chains` entry of `descriptor` with this role.
pub fn test_chain<'a>(
	descriptor: &'a mut serde_json::Value,
	role: &str,
) -> &'a mut serde_json::Value {
	descriptor["chains"]
		.as_array_mut()
		.expect("chains is an array")
		.iter_mut()
		.find(|chain| chain["role"] == role)
		.expect("the test descriptor has the role")
}

/// A `lightSpec` entry whose digest is 32 bytes of `digest`.
pub fn test_light_spec(digest: u8) -> serde_json::Value {
	serde_json::json!({
		"url": "https://stack.test.invalid/spec.json",
		"sha256": format!("0x{}", hex::encode([digest; 32])),
	})
}

/// A stack on the reserved `dot` TLD as published at `sequence`, which starts
/// only under a build that allows it reserved values. It sets every field
/// such a stack pins, two `assets`, `contracts`, `dotns` and `coinage`, and
/// the relay light spec it runs from the bundled copy. Its chains are
/// `Collectives`, a role the core never reads, listed ahead of the Relay with
/// a light spec of its own, then those of [`published_test_descriptor`].
pub fn reserved_test_descriptor(sequence: u32) -> serde_json::Value {
	let mut descriptor = test_descriptor("dot", TEST_STACK_PEOPLE, [0xbb; 32], [0xcc; 32]);
	descriptor["sequence"] = sequence.into();
	descriptor["generation"] = "first".into();
	test_chain(&mut descriptor, "Relay")["lightSpec"] = test_light_spec(0x5a);
	let mut collectives = test_descriptor_chain("Collectives", [0xc0; 32], Some(1001));
	collectives["lightSpec"] = test_light_spec(0xc5);
	descriptor["chains"]
		.as_array_mut()
		.expect("chains is an array")
		.insert(0, collectives);
	descriptor["assets"] = serde_json::json!([
		{ "role": "payment", "chain": "AssetHub", "pallet": "Assets", "id": 1984 },
		{ "role": "fee", "chain": "AssetHub", "pallet": "Assets", "id": 1337 },
	]);
	descriptor["contracts"] =
		serde_json::json!({ "multicall": format!("0x{}", hex::encode([0xc1; 20])) });
	descriptor["dotns"] =
		serde_json::json!({ "popController": format!("0x{}", hex::encode([0xd1; 20])) });
	descriptor["coinage"] = serde_json::json!({ "chain": "People", "instance": 0 });
	descriptor
}

/// [`reserved_test_descriptor`] at `sequence` with its dotNS contract at
/// another address, a field such a stack pins.
pub fn redeployed_reserved_test_descriptor(sequence: u32) -> serde_json::Value {
	let mut descriptor = reserved_test_descriptor(sequence);
	descriptor["dotns"]["popController"] = format!("0x{}", hex::encode([0xee; 20])).into();
	descriptor
}

/// `descriptor` signed with [`TEST_STACK_SECRET`], and the pointer link that
/// verifies it.
pub fn sign_test_descriptor(descriptor: &serde_json::Value) -> (String, Vec<u8>) {
	let bytes = serde_json::to_vec(descriptor).expect("a JSON value serialises");
	let signed = trinity_stack::sign(&bytes, &TEST_STACK_SECRET).expect("test descriptor is valid");
	(test_stack_link(Some(&TEST_STACK_SECRET)), signed)
}

/// The build config a host build ships for the stack at `link`, with
/// `reserved_values` as its `reservedValues` and `app_ids` as its `chainIds`.
pub fn test_build_config(
	link: &str,
	reserved_values: serde_json::Value,
	app_ids: &crate::stack::AppIds,
) -> Vec<u8> {
	let config = serde_json::json!({
		"$v": 1,
		"name": "test",
		"link": link,
		"reservedValues": reserved_values,
		"chainIds": app_ids.chains(),
	});
	serde_json::to_vec(&config).expect("a JSON value serialises")
}

/// The link to the test stack's URL, keyed with the public key of `secret`
/// when one is given.
pub fn test_stack_link(secret: Option<&[u8; 32]>) -> String {
	test_stack_pointer(secret).to_link(trinity_stack::DEFAULT_LINK_BASE)
}

/// The pointer [`test_stack_link`] writes.
pub fn test_stack_pointer(secret: Option<&[u8; 32]>) -> trinity_stack::Pointer {
	let key = secret.map(|secret| format!("0x{}", hex::encode(trinity_stack::public_key(secret))));
	trinity_stack::Pointer::new("https://stack.test.invalid/stack.json", key.as_deref())
		.expect("test pointer is valid")
}

/// Runtime configuration used by platform-backed runtime tests.
pub fn runtime_config(product_id: &str) -> (PairingHostConfig, ProductContext) {
	(pairing_config_on(dot_test_stack()), ProductContext::new(ProductId::for_test(product_id)))
}

/// The pairing host of [`runtime_config`] on `stack`.
pub fn pairing_config_on(stack: crate::platform::Stack) -> PairingHostConfig {
	PairingHostConfig::new(
		HostInfo {
			name: "Polkadot Web".to_string(),
			icon: Some("https://example.invalid/dotli.png".to_string()),
			version: None,
			platform: truapi::latest::HostPlatform::Web,
		},
		PlatformInfo::default(),
		stack,
		"polkadotapp".to_string(),
	)
	.expect("test host runtime config is valid")
}

/// Basic connected session fixture without SSO channel material.
pub fn session_info() -> crate::host_logic::session::SessionInfo {
	crate::host_logic::session::SessionInfo {
		public_key: [
			0x80, 0x05, 0x28, 0xc9, 0x55, 0x87, 0x3e, 0x4c, 0x78, 0xb7, 0xdf, 0x24, 0xf7, 0x1d,
			0xb8, 0xf5, 0x81, 0xaa, 0x99, 0xe3, 0x49, 0x3b, 0xf4, 0x96, 0xed, 0xf1, 0x51, 0xab,
			0xc1, 0xd7, 0x20, 0x23,
		],
		sso: None,
		root_entropy_source: Some([
			0x15, 0xcb, 0x94, 0x34, 0x84, 0x0b, 0x56, 0xbe, 0x1f, 0xdd, 0x91, 0xc4, 0x6a, 0x13,
			0xf5, 0x20, 0xf4, 0x91, 0x61, 0x2e, 0xa5, 0xd6, 0x06, 0x92, 0x0d, 0x91, 0x38, 0xe8,
			0xbd, 0xd6, 0x3c, 0xb0,
		]),
		identity_account_id: Some([
			0x80, 0x05, 0x28, 0xc9, 0x55, 0x87, 0x3e, 0x4c, 0x78, 0xb7, 0xdf, 0x24, 0xf7, 0x1d,
			0xb8, 0xf5, 0x81, 0xaa, 0x99, 0xe3, 0x49, 0x3b, 0xf4, 0x96, 0xed, 0xf1, 0x51, 0xab,
			0xc1, 0xd7, 0x20, 0x23,
		]),
		identity_chat_private_key: None,
		peer_device_enc_public_key: None,
		lite_username: Some("alice".to_string()),
		full_username: Some("Alice Smith".to_string()),
	}
}

/// A pairing host and the signing host it paired with, each holding its own
/// side of one SSO session.
pub fn sso_host_and_responder_sessions() -> (SsoSessionInfo, SsoSessionInfo) {
	use crate::{
		host_logic::{
			root_entropy::RootEntropy,
			sso::pairing::{
				ResponderIdentity, create_pairing_bootstrap, establish_responder_session_info,
				establish_sso_session_info,
			},
		},
		platform::{HostInfo, PairingHostConfig, PlatformInfo},
	};

	let config = PairingHostConfig::new(
		HostInfo {
			name: "Test Host".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		PlatformInfo::default(),
		dot_test_stack(),
		"polkadotapp".to_string(),
	)
	.expect("test pairing config is valid");
	let bootstrap = create_pairing_bootstrap(&config).unwrap();
	let statement_keypair = MiniSecretKey::from_bytes(&[7; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519);
	let (encryption_secret_key, encryption_public_key) =
		RootEntropy::new([0xAB; 16]).derive_x25519_keypair(b"sso");
	let responder = ResponderIdentity {
		statement_secret: statement_keypair.secret.to_bytes(),
		statement_public_key: statement_keypair.public.to_bytes(),
		encryption_secret_key,
		encryption_public_key,
	};
	let responder_session = establish_responder_session_info(
		&responder,
		bootstrap.statement_store_public_key,
		bootstrap.encryption_public_key,
	)
	.unwrap();
	let host_session = establish_sso_session_info(
		&bootstrap,
		responder.statement_public_key,
		responder.encryption_public_key,
	)
	.unwrap();
	(host_session, responder_session)
}

/// [`sso_session_info`] without usernames, as for an account that has none.
pub fn unnamed_sso_session_info() -> crate::host_logic::session::SessionInfo {
	crate::host_logic::session::SessionInfo {
		lite_username: None,
		full_username: None,
		..sso_session_info()
	}
}

/// Connected session fixture with deterministic SSO channel material.
pub fn sso_session_info() -> crate::host_logic::session::SessionInfo {
	let mut session = session_info();
	let mini_secret = MiniSecretKey::from_bytes(&[7; 32]).unwrap();
	let keypair = mini_secret.expand_to_keypair(ExpansionMode::Ed25519);
	let (_, peer_public_key) = peer_statement_keypair();
	let core_secret = X25519SecretKey::from([1; 32]);
	let peer_secret = X25519SecretKey::from([2; 32]);
	session.sso = Some(crate::host_logic::session::SsoSessionInfo {
		ss_secret: keypair.secret.to_bytes(),
		ss_public_key: keypair.public.to_bytes(),
		enc_secret: core_secret.to_bytes(),
		peer_enc_pubkey: X25519PublicKey::from(&peer_secret).to_bytes(),
		identity_account_id: peer_public_key,
		session_id_own: [4; 32],
		session_id_peer: [5; 32],
		request_channel: [6; 32],
		response_channel: [7; 32],
		peer_request_channel: [8; 32],
	});
	session.root_entropy_source = Some(keypair.secret.to_bytes()[..32].try_into().unwrap());
	session
}

/// Deterministic peer statement-store signing keypair.
pub fn peer_statement_keypair() -> ([u8; 64], [u8; 32]) {
	let mini_secret = MiniSecretKey::from_bytes(&[9; 32]).unwrap();
	let keypair = mini_secret.expand_to_keypair(ExpansionMode::Ed25519);
	(keypair.secret.to_bytes(), keypair.public.to_bytes())
}

/// SCALE-encoded statement signed by the deterministic peer keypair.
pub fn signed_test_statement(data: Vec<u8>) -> Vec<u8> {
	let (secret, public) = peer_statement_keypair();
	crate::host_logic::statement_store::sign_statement_fields(
		secret,
		public,
		vec![crate::host_logic::statement_store::StatementField::Data(data)],
	)
	.unwrap()
	.encode()
}

/// JSON-RPC methods in the stub RPC log, in the order they were sent.
pub fn recorded_rpc_methods(sent_rpc: &Mutex<Vec<String>>) -> Vec<String> {
	sent_rpc
		.lock()
		.expect("rpc list mutex poisoned")
		.iter()
		.map(|request| {
			serde_json::from_str::<serde_json::Value>(request).unwrap()["method"]
				.as_str()
				.unwrap()
				.to_string()
		})
		.collect()
}

/// How many requests in the stub RPC log called `method`.
pub fn recorded_rpc_method_count(sent_rpc: &Mutex<Vec<String>>, method: &str) -> usize {
	recorded_rpc_methods(sent_rpc)
		.iter()
		.filter(|candidate| candidate.as_str() == method)
		.count()
}

/// Last submitted SSO remote message decoded from the stub RPC log.
pub fn submitted_remote_message(
	platform: &Arc<StubPlatform>,
	session: &SessionInfo,
) -> RemoteMessage {
	let submit = wait_for_statement_submit(&platform.sent_rpc);
	let (_, message) = submitted_sso_request_from_submit(&submit, session);
	message
}

/// Every SSO message this host has published, oldest first.
pub fn submitted_remote_messages(
	platform: &Arc<StubPlatform>,
	session: &SessionInfo,
) -> Vec<RemoteMessage> {
	platform
		.sent_rpc
		.lock()
		.expect("rpc list mutex poisoned")
		.iter()
		.filter(|request| request.contains("\"statement_submit\""))
		.map(|submit| submitted_sso_request_from_submit(submit, session).1)
		.collect()
}

/// Statement request id and message of the SSO request in one
/// `statement_submit` call, decrypted with `session`.
pub fn submitted_sso_request_from_submit(
	submit: &str,
	session: &SessionInfo,
) -> (String, RemoteMessage) {
	let value: serde_json::Value = serde_json::from_str(submit).unwrap();
	let statement_hex = value["params"][0].as_str().unwrap();
	let statement = hex::decode(statement_hex.strip_prefix("0x").unwrap_or(statement_hex)).unwrap();
	let encrypted = crate::host_logic::statement_store::decode_statement_data(&statement)
		.expect("statement data should decode");
	let data = pairing::decrypt_session_statement_data(session.sso.as_ref().unwrap(), &encrypted)
		.expect("statement data should decrypt");
	let pairing::SsoStatementData::Request { request_id, data } = data else {
		panic!("expected request statement data");
	};
	let message =
		RemoteMessage::decode(&mut data[0].as_slice()).expect("remote message should decode");
	(request_id, message)
}

fn submitted_sso_request(
	sent: &Arc<Mutex<Vec<String>>>,
	session: &SessionInfo,
) -> (String, RemoteMessage) {
	let submit = wait_for_statement_submit(sent);
	submitted_sso_request_from_submit(&submit, session)
}

fn wait_for_statement_submit(sent: &Arc<Mutex<Vec<String>>>) -> String {
	for _ in 0..100 {
		if let Some(request) = sent
			.lock()
			.expect("rpc list mutex poisoned")
			.iter()
			.rev()
			.find(|request| request.contains("\"statement_submit\""))
			.cloned()
		{
			return request;
		}
		#[cfg(not(target_arch = "wasm32"))]
		std::thread::sleep(Duration::from_millis(1));
		#[cfg(target_arch = "wasm32")]
		futures::executor::block_on(futures_timer::Delay::new(Duration::from_millis(1)));
	}
	panic!("statement_submit request should be sent");
}

/// JSON-RPC response sequence for a successful SSO request/response exchange.
pub fn sso_success_responses(
	session: &SessionInfo,
	message_id: &str,
	response: RemoteMessage,
) -> Vec<String> {
	let own_subscription_id = format!("own-sub-{message_id}");
	let peer_subscription_id = format!("peer-sub-{message_id}");
	vec![
		subscribe_ack_frame("truapi:1", &own_subscription_id),
		subscribe_ack_frame("truapi:2", &peer_subscription_id),
		statement_submit_ack_frame("truapi:3"),
		new_statements_frame(
			&own_subscription_id,
			vec![sso_statement(
				session,
				pairing::SsoStatementData::Response {
					request_id: message_id.to_string(),
					response_code: 0,
				},
				1,
			)],
		),
		new_statements_frame(
			&peer_subscription_id,
			vec![sso_statement(
				session,
				pairing::SsoStatementData::Request {
					request_id: format!("wallet-response-{message_id}"),
					data: vec![response.encode()],
				},
				2,
			)],
		),
	]
}

/// Dynamic JSON-RPC response script for a successful SSO request/response exchange.
pub fn sso_success_response_script(
	session: &SessionInfo,
	response: RemoteMessage,
) -> SsoResponseScript {
	SsoResponseScript::Success { session: session.clone(), response: Box::new(response) }
}

/// Dynamic JSON-RPC response script whose SSO peer answers successive requests
/// with `responses` in order.
pub fn sso_response_sequence_script(
	session: &SessionInfo,
	responses: impl IntoIterator<Item = RemoteMessage>,
) -> SsoResponseScript {
	SsoResponseScript::Sequence {
		session: session.clone(),
		responses: Arc::new(Mutex::new(responses.into_iter().collect())),
	}
}

/// Dynamic JSON-RPC response script where the SSO peer sends `Disconnected`.
pub fn sso_peer_disconnect_response_script(session: &SessionInfo) -> SsoResponseScript {
	SsoResponseScript::PeerDisconnect { session: session.clone() }
}

/// JSON-RPC response sequence for the background peer-disconnect monitor.
pub fn sso_peer_disconnect_monitor_responses(
	session: &crate::host_logic::session::SessionInfo,
) -> Vec<String> {
	let subscription_id = "peer-disconnect-monitor-sub";
	vec![
		subscribe_ack_frame("truapi:1", subscription_id),
		new_statements_frame(
			subscription_id,
			vec![sso_statement(
				session,
				pairing::SsoStatementData::Request {
					request_id: "wallet-disconnect-monitor".to_string(),
					data: vec![
						crate::host_internal::sso_messages::RemoteMessage {
							message_id: "wallet-disconnect-monitor".to_string(),
							data: crate::host_internal::sso_messages::RemoteMessageData::V1(
								crate::host_internal::sso_messages::v1::RemoteMessage::Disconnected,
							),
						}
						.encode(),
					],
				},
				1,
			)],
		),
	]
}

/// dotli's JSON-RPC error while it redials a halted chain.
pub fn chain_halted_error() -> serde_json::Value {
	serde_json::json!({
		"code": -32603,
		"message": "Chain transport halted",
		"data": "dotli:chain-halted",
	})
}

/// dotli's halt error as the answer to `request_id`.
pub fn chain_halted_frame(request_id: &str) -> String {
	serde_json::json!({"jsonrpc": "2.0", "id": request_id, "error": chain_halted_error()})
		.to_string()
}

/// dotli's halt error as the core's RPC client receives it.
pub fn chain_halted_rpc_error() -> subxt_rpcs::Error {
	subxt_rpcs::Error::User(serde_json::from_value(chain_halted_error()).unwrap())
}

/// A JSON-RPC error with dotli's halt code and `data`, but not its marker
/// unless `data` is it.
pub fn rpc_refusal(data: Option<serde_json::Value>) -> subxt_rpcs::Error {
	let mut error = serde_json::json!({"code": -32603, "message": "refused"});
	if let Some(data) = data {
		error["data"] = data;
	}
	subxt_rpcs::Error::User(serde_json::from_value(error).unwrap())
}

/// JSON-RPC subscription acknowledgement frame.
pub fn subscribe_ack_frame(request_id: &str, subscription_id: &str) -> String {
	serde_json::json!({
		"jsonrpc": "2.0",
		"id": request_id,
		"result": subscription_id,
	})
	.to_string()
}

/// JSON-RPC answer accepting the `statement_submit` call `request_id`.
pub fn statement_submit_ack_frame(request_id: &str) -> String {
	// Mirror the real `statement_submit` result shape (`SubmitResult`); `submit`
	// treats only `new`/`known` as accepted.
	serde_json::json!({
		"jsonrpc": "2.0",
		"id": request_id,
		"result": { "status": "new" },
	})
	.to_string()
}

/// JSON-RPC `newStatements` notification carrying SCALE statements, the last
/// page of the backlog.
pub fn new_statements_frame(subscription_id: &str, statements: Vec<Vec<u8>>) -> String {
	statement_page_frame(subscription_id, statements, Some(0))
}

/// JSON-RPC `newStatements` notification carrying SCALE statements, with
/// `remaining` left out when `None`, as on a page of new statements.
pub fn statement_page_frame(
	subscription_id: &str,
	statements: Vec<Vec<u8>>,
	remaining: Option<u64>,
) -> String {
	let statements = statements
		.into_iter()
		.map(|statement| format!("0x{}", hex::encode(statement)))
		.collect::<Vec<_>>();
	let mut data = serde_json::json!({ "statements": statements });
	if let Some(remaining) = remaining {
		data["remaining"] = remaining.into();
	}
	serde_json::json!({
		"jsonrpc": "2.0",
		"method": "statement_subscribeStatement",
		"params": {
			"subscription": subscription_id,
			"result": { "event": "newStatements", "data": data },
		},
	})
	.to_string()
}

/// Session statement carrying `data`, encrypted for `session` and signed by
/// the peer's statement key.
pub fn sso_statement(
	session: &crate::host_logic::session::SessionInfo,
	data: pairing::SsoStatementData,
	nonce_seed: u8,
) -> Vec<u8> {
	let mut nonce = [0; crate::host_logic::x25519_seal::AEAD_NONCE_LEN];
	nonce[0] = nonce_seed;
	let encrypted = pairing::encrypt_session_statement_data_with_nonce(
		session.sso.as_ref().unwrap(),
		&data,
		nonce,
	)
	.unwrap();
	signed_test_statement(encrypted)
}

fn core_encryption_public_key_from_deeplink(deeplink: &str) -> [u8; 32] {
	pairing_device_from_deeplink(deeplink).1
}

/// Pairing device statement and encryption keys encoded in a deeplink.
pub fn pairing_device_from_deeplink(deeplink: &str) -> ([u8; 32], [u8; 32]) {
	let encoded = deeplink
		.split("handshake=")
		.nth(1)
		.expect("pairing deeplink should include handshake");
	let handshake = hex::decode(encoded).expect("handshake should be hex");
	let decoded = pairing::VersionedHandshakeProposal::decode(&mut handshake.as_slice())
		.expect("handshake should decode");
	let pairing::VersionedHandshakeProposal::V2(proposal) = decoded;
	(proposal.device.statement_account_id, proposal.device.encryption_public_key)
}

/// Signed wallet handshake statement answering `deeplink` with pairing success.
pub fn wallet_handshake_statement(deeplink: &str) -> Vec<u8> {
	wallet_handshake_statement_with_response(
		deeplink,
		pairing::v2::EncryptedResponse::Success(Box::new(wallet_handshake_success())),
		0x44,
	)
}

fn pending_wallet_handshake_statement(deeplink: &str) -> Vec<u8> {
	wallet_handshake_statement_with_response(
		deeplink,
		pairing::v2::EncryptedResponse::Pending(pairing::v2::Status::AllowanceAllocation),
		0x43,
	)
}

/// Signed wallet handshake statement answering `deeplink` with failure `reason`.
pub fn failed_wallet_handshake_statement(deeplink: &str, reason: &str) -> Vec<u8> {
	wallet_handshake_statement_with_response(
		deeplink,
		pairing::v2::EncryptedResponse::Failed(reason.to_string()),
		0x45,
	)
}

/// Wallet device X25519 public key distinct from the persistent SSO key, so
/// tests catch a session that keys device-scoped material off the SSO channel
/// key by mistake.
pub fn wallet_device_encryption_public_key() -> [u8; 32] {
	crate::host_logic::x25519_seal::X25519PrivateKey::from([9; 32]).public_key().0
}

fn wallet_handshake_success() -> pairing::v2::Success {
	let wallet_persistent_secret = X25519SecretKey::from([2; 32]);
	let wallet_persistent_public = X25519PublicKey::from(&wallet_persistent_secret).to_bytes();
	pairing::v2::Success {
		identity_account_id: peer_statement_keypair().1,
		root_account_id: session_info().public_key,
		identity_chat_private_key: [0x77; 32],
		sso_enc_pub_key: wallet_persistent_public,
		device_enc_pub_key: wallet_device_encryption_public_key(),
		root_entropy_source: [0x66; 32],
	}
}

fn wallet_handshake_statement_with_response(
	deeplink: &str,
	answer: pairing::v2::EncryptedResponse,
	_nonce_seed: u8,
) -> Vec<u8> {
	let core_public_key = core_encryption_public_key_from_deeplink(deeplink);
	let handshake = pairing::encrypt_v2_handshake_response(core_public_key, &answer)
		.expect("wallet handshake response should encrypt");

	signed_test_statement(handshake.encode())
}

/// SSO signing response message for the given request id.
pub fn sign_response_message(
	message_id: &str,
	signature: Vec<u8>,
	signed_transaction: Option<Vec<u8>>,
) -> crate::host_internal::sso_messages::RemoteMessage {
	crate::host_internal::sso_messages::RemoteMessage {
		message_id: format!("wallet-{message_id}"),
		data: crate::host_internal::sso_messages::RemoteMessageData::V1(
			crate::host_internal::sso_messages::v1::RemoteMessage::SignResponse(
				crate::host_internal::sso_messages::Response {
					responding_to: message_id.to_string(),
					payload: Ok(truapi::latest::HostSignPayloadResponse {
						signature,
						signed_transaction,
					}),
				},
			),
		),
	}
}

/// SSO legacy-account raw signing response for the given request id.
pub fn sign_raw_legacy_response_message(
	message_id: &str,
	signature: Vec<u8>,
) -> crate::host_internal::sso_messages::RemoteMessage {
	crate::host_internal::sso_messages::RemoteMessage {
		message_id: format!("wallet-{message_id}"),
		data: crate::host_internal::sso_messages::RemoteMessageData::V1(
			crate::host_internal::sso_messages::v1::RemoteMessage::SignRawWithLegacyAccountResponse(
				crate::host_internal::sso_messages::Response {
					responding_to: message_id.to_string(),
					payload: Ok(signature),
				},
			),
		),
	}
}

/// Product account id fixture for `identifier`; the derivation suffix is the
/// canonical decimal form of `index`.
pub fn account_id(identifier: &str, index: u32) -> v01::ProductAccountId {
	v01::ProductAccountId {
		dot_ns_identifier: ProductId::for_test(identifier),
		derivation_index: v01::DerivationIndex::Index(index),
	}
}

/// Raw signing payload fixture.
pub fn raw_payload() -> v01::RawPayload {
	v01::RawPayload::Bytes { bytes: b"hello".to_vec() }
}

/// Product-scoped proof context fixture for `product_id`.
pub fn product_proof_context(product_id: &str) -> v01::ProductProofContext {
	v01::ProductProofContext {
		product_id: ProductId::for_test(product_id),
		suffix: v01::DerivationIndex::Index(7),
	}
}

/// Ring-location fixture addressing a single pallet-instance ring.
pub fn ring_location_fixture() -> v01::RingLocation {
	v01::RingLocation {
		chain_id: [1; 32],
		junctions: vec![v01::RingLocationJunction::PalletInstance(42)],
	}
}

/// Contextual-alias request fixture for `product_id`.
pub fn account_alias_request(product_id: &str) -> HostAccountGetAliasRequest {
	HostAccountGetAliasRequest::V1(v01::HostAccountGetAliasRequest {
		key_handle: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test(product_id),
			derivation_index: v01::DerivationIndex::Index(0),
		},
		context: product_proof_context(product_id),
		ring_location: ring_location_fixture(),
	})
}

/// Ring-VRF proof request fixture for `product_id`.
pub fn create_proof_request(product_id: &str) -> HostAccountCreateProofRequest {
	HostAccountCreateProofRequest::V1(v01::HostAccountCreateProofRequest {
		key_handle: v01::ProductAccountId {
			dot_ns_identifier: ProductId::for_test(product_id),
			derivation_index: v01::DerivationIndex::Index(0),
		},
		context: product_proof_context(product_id),
		ring_location: ring_location_fixture(),
		message: vec![4, 5, 6],
	})
}

/// Structured signing payload fixture.
pub fn sign_payload_data() -> v01::HostSignPayloadData {
	v01::HostSignPayloadData {
		block_hash: vec![0; 32],
		block_number: vec![0; 4],
		era: vec![0],
		genesis_hash: vec![1; 32],
		method: vec![0],
		nonce: vec![0],
		spec_version: vec![0],
		tip: vec![0],
		transaction_version: vec![0],
		signed_extensions: vec![],
		version: 4,
		asset_id: None,
		metadata_hash: None,
		mode: None,
		with_signed_transaction: parity_scale_codec::OptionBool(None),
	}
}

/// Product transaction payload fixture for `identifier`.
pub fn product_tx_payload(identifier: &str) -> v01::ProductAccountTxPayload {
	v01::ProductAccountTxPayload {
		signer: account_id(identifier, 0),
		genesis_hash: [1; 32],
		call_data: vec![0],
		extensions: vec![],
		tx_ext_version: 0,
		contacts: Vec::new(),
	}
}

/// Resource-allocation request fixture containing all supported resource kinds.
pub fn resource_allocation_request() -> HostRequestResourceAllocationRequest {
	HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest {
		resources: vec![
			v01::AllocatableResource::StatementStoreAllowance,
			v01::AllocatableResource::AutoSigning,
		],
	})
}

/// Unsigned statement fixture with channel, topics, expiry, and data.
pub fn statement() -> v01::Statement {
	v01::Statement {
		proof: None,
		decryption_key: None,
		expiry: Some(99),
		channel: Some([1; 32]),
		topics: vec![[2; 32], [3; 32]],
		data: Some(vec![4, 5, 6]),
	}
}

/// Signed statement fixture scoped to `topic`.
pub fn signed_statement(topic: [u8; 32]) -> v01::SignedStatement {
	v01::SignedStatement {
		proof: v01::StatementProof::Sr25519 { signature: [9; 64], signer: [8; 32] },
		decryption_key: None,
		expiry: Some(99),
		channel: Some([1; 32]),
		topics: vec![topic],
		data: Some(vec![4, 5, 6]),
	}
}

#[async_trait::async_trait]
impl PlatformProductStorage for StubPlatform {
	async fn read(&self, key: String) -> Result<Option<Vec<u8>>, v01::HostLocalStorageReadError> {
		if let Some(reason) = self.local_storage_error {
			return Err(v01::HostLocalStorageReadError::Unknown { reason: reason.to_string() });
		}
		Ok(self
			.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.get(&key)
			.cloned())
	}
	async fn write(
		&self,
		key: String,
		value: Vec<u8>,
	) -> Result<(), v01::HostLocalStorageReadError> {
		if let Some(reason) = self.local_storage_error {
			return Err(v01::HostLocalStorageReadError::Unknown { reason: reason.to_string() });
		}
		self.local_storage_writes
			.lock()
			.expect("local storage writes mutex poisoned")
			.push((key.clone(), value.clone()));
		self.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.insert(key.clone(), value.clone());
		self.push_storage_change(&key, Some(value));
		Ok(())
	}
	async fn clear(&self, key: String) -> Result<(), v01::HostLocalStorageReadError> {
		if let Some(reason) = self.local_storage_error {
			return Err(v01::HostLocalStorageReadError::Unknown { reason: reason.to_string() });
		}
		self.local_storage.lock().expect("local storage mutex poisoned").remove(&key);
		self.push_storage_change(&key, None);
		Ok(())
	}
	async fn keys(&self, prefix: String) -> Result<Vec<String>, v01::HostLocalStorageReadError> {
		let listing_error =
			*self.product_storage_listing_error.lock().expect("listing error mutex poisoned");
		if let Some(reason) = self.local_storage_error.or(listing_error) {
			return Err(v01::HostLocalStorageReadError::Unknown { reason: reason.to_string() });
		}
		let storage = self.local_storage.lock().expect("local storage mutex poisoned");
		Ok(storage.keys().filter(|key| key.starts_with(&prefix)).cloned().collect())
	}
	async fn clear_product(
		&self,
		product_id: ProductId,
	) -> Result<(), v01::HostLocalStorageReadError> {
		if let Some(reason) = self.local_storage_error {
			return Err(v01::HostLocalStorageReadError::Unknown { reason: reason.to_string() });
		}
		let owned = ProductStorageKey::owner_prefix(&product_id);
		let keys: Vec<String> = self
			.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.keys()
			.filter(|key| key.starts_with(&owned))
			.cloned()
			.collect();
		for key in keys {
			self.clear(key).await?;
		}
		Ok(())
	}

	fn subscribe_storage(
		&self,
		key: String,
	) -> BoxStream<'static, Result<v01::HostLocalStorageChangeItem, v01::GenericError>> {
		let (tx, rx) = futures::channel::mpsc::unbounded();
		self.storage_subscribers
			.lock()
			.expect("storage subscribers mutex poisoned")
			.push((key.clone(), tx));
		let value = self
			.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.get(&key)
			.cloned();
		Box::pin(
			stream::once(async move { Ok(v01::HostLocalStorageChangeItem { value }) }).chain(rx),
		)
	}
}

#[async_trait::async_trait]
impl PlatformCoreStorage for StubPlatform {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, v01::GenericError> {
		if let Some(storage) = &self.core_storage_override {
			return storage.read_core_storage(key).await;
		}
		self.check_coinage_storage(&key)?;
		if self.core_read_failures.lock().contains(&core_storage_test_key(key.clone())) {
			return Err(v01::GenericError { reason: "injected core read failure".into() });
		}
		if self.core_storage_pending {
			core::future::pending::<()>().await;
		}
		let gate = {
			let mut pending = self.core_storage_read_gate.lock();
			if pending
				.as_ref()
				.is_some_and(|(slot, _)| *slot == core_storage_test_key(key.clone()))
			{
				pending.take().map(|(_, gate)| gate)
			} else {
				None
			}
		};
		if let Some(gate) = gate {
			let _ = gate.await;
		}
		if let CoreStorageKey::AuthSession = key {
			if let Some(reason) = self.session_error {
				return Err(v01::GenericError { reason: reason.to_string() });
			}
			return Ok(self
				.session_storage
				.lock()
				.unwrap()
				.as_ref()
				.unwrap_or(&self.session_blob)
				.clone());
		}
		if let Some(reason) = self.local_storage_error {
			return Err(v01::GenericError { reason: reason.to_string() });
		}
		if let (CoreStorageKey::PermissionAuthorization { .. }, Some(reason)) =
			(&key, self.permission_storage_error)
		{
			return Err(v01::GenericError { reason: reason.to_string() });
		}
		Ok(self
			.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.get(&core_storage_test_key(key))
			.cloned())
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), v01::GenericError> {
		if let Some(storage) = &self.core_storage_override {
			return storage.write_core_storage(key, value).await;
		}
		self.check_coinage_storage(&key)?;
		if self.core_write_failures.lock().contains(&core_storage_test_key(key.clone())) {
			return Err(v01::GenericError { reason: "injected core write failure".into() });
		}
		if key == CoreStorageKey::NotificationReceiving &&
			self.receiving_write_failure.load(Ordering::SeqCst)
		{
			return Err(v01::GenericError { reason: "receiving storage unavailable".to_owned() });
		}
		if let CoreStorageKey::AuthSession = key {
			*self.session_storage.lock().unwrap() = Some(Some(value.clone()));
			self.session_writes
				.lock()
				.expect("session write list mutex poisoned")
				.push(value);
			let hook = self
				.on_auth_session_write
				.lock()
				.expect("auth session write hook mutex poisoned")
				.clone();
			if let Some(hook) = hook {
				hook();
			}
			return Ok(());
		}
		if let Some(reason) = self.local_storage_error {
			return Err(v01::GenericError { reason: reason.to_string() });
		}
		self.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.insert(core_storage_test_key(key), value);
		Ok(())
	}

	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), v01::GenericError> {
		if let Some(storage) = &self.core_storage_override {
			return storage.clear_core_storage(key).await;
		}
		self.check_coinage_storage(&key)?;
		if let CoreStorageKey::AuthSession = key {
			*self.session_storage.lock().unwrap() = Some(None);
			*self.session_clears.lock().expect("session clear counter mutex poisoned") += 1;
			return Ok(());
		}
		if let Some(reason) = self.local_storage_error {
			return Err(v01::GenericError { reason: reason.to_string() });
		}
		self.local_storage
			.lock()
			.expect("local storage mutex poisoned")
			.remove(&core_storage_test_key(key));
		Ok(())
	}
	async fn compare_exchange_core_storage(
		&self,
		key: CoreStorageKey,
		expected: Option<Vec<u8>>,
		replacement: Vec<u8>,
		notify_on_success: bool,
	) -> Result<bool, v01::GenericError> {
		if let Some(storage) = &self.core_storage_override {
			return storage
				.compare_exchange_core_storage(key, expected, replacement, notify_on_success)
				.await;
		}
		if self.core_storage_pending {
			futures::future::pending::<()>().await;
		}
		if let CoreStorageKey::AuthSession = key {
			if let Some(reason) = self.session_error {
				return Err(v01::GenericError { reason: reason.into() });
			}
			{
				let mut storage =
					self.session_storage.lock().expect("session storage mutex poisoned");
				if storage.as_ref().unwrap_or(&self.session_blob) != &expected {
					return Ok(false);
				}
				*storage = Some(Some(replacement.clone()));
				self.session_writes
					.lock()
					.expect("session write list mutex poisoned")
					.push(replacement);
				if notify_on_success {
					self.core_storage_changed(key);
				}
			}
			let hook = self
				.on_auth_session_write
				.lock()
				.expect("auth session write hook mutex poisoned")
				.clone();
			if let Some(hook) = hook {
				hook();
			}
			return Ok(true);
		}
		if let Some(reason) = self.local_storage_error {
			return Err(v01::GenericError { reason: reason.into() });
		}
		if let (CoreStorageKey::PermissionAuthorization { .. }, Some(reason)) =
			(&key, self.permission_storage_error)
		{
			return Err(v01::GenericError { reason: reason.into() });
		}
		let encoded = core_storage_test_key(key.clone());
		let mut storage = self.local_storage.lock().expect("local storage mutex poisoned");
		if storage.get(&encoded) != expected.as_ref() {
			return Ok(false);
		}
		storage.insert(encoded, replacement);
		if notify_on_success {
			self.core_storage_changed(key);
		}
		Ok(true)
	}

	fn core_storage_changed(&self, key: CoreStorageKey) {
		if let Some(storage) = &self.core_storage_override {
			storage.core_storage_changed(key);
			return;
		}
		self.core_storage_changes
			.lock()
			.expect("storage changes mutex poisoned")
			.push(key);
	}
}

/// Stable string key used by the stub core-storage map.
pub fn core_storage_test_key(key: CoreStorageKey) -> String {
	format!("core:{}", hex::encode(key.encode()))
}

#[cfg(not(target_arch = "wasm32"))]
#[async_trait::async_trait]
impl crate::installation::InstallationProvider for StubPlatform {
	async fn current_installation(
		&self,
	) -> Result<crate::installation::InstallationId, v01::GenericError> {
		Ok(crate::nft::TEST_INSTALLATION)
	}

	fn current_status(&self) -> crate::installation::InstallationStatus {
		crate::installation::InstallationStatus::Active
	}

	fn active_installation_status(
		&self,
	) -> futures::stream::BoxStream<'static, crate::installation::InstallationStatus> {
		futures::stream::once(core::future::ready(self.current_status())).boxed()
	}
}

#[async_trait::async_trait]
impl PlatformNavigation for StubPlatform {
	async fn navigate_to(&self, url: String) -> Result<(), v01::HostNavigateToError> {
		self.navigations.lock().expect("navigation list mutex poisoned").push(url);
		Ok(())
	}
}

#[async_trait::async_trait]
impl PlatformNotifications for StubPlatform {
	async fn receiver_authority(
		&self,
		product_id: &str,
	) -> Result<Option<crate::platform::ReceivingAuthority>, v01::GenericError> {
		Ok(self.receiving_authority.lock().clone().filter(|a| a.product_id == product_id))
	}

	async fn receiver_consent(
		&self,
		_authority: crate::platform::ReceivingAuthority,
		_watches: Vec<crate::latest::ReceivingWatch>,
	) -> Result<bool, v01::GenericError> {
		self.receiving_prompts.fetch_add(1, Ordering::SeqCst);
		let gate = self.receiving_consent_gate.lock().take();
		if let Some(gate) = gate {
			let _ = gate.await;
		}
		Ok(self.receiving_consent.load(Ordering::SeqCst))
	}

	async fn push_notification(
		&self,
		notification: latest::HostPushNotificationRequest,
	) -> Result<latest::HostPushNotificationResponse, latest::GenericError> {
		self.pushed_notifications
			.lock()
			.expect("notification list mutex poisoned")
			.push(notification);
		Ok(latest::HostPushNotificationResponse { id: self.notification_id })
	}

	async fn cancel_notification(&self, id: u32) -> Result<(), v01::GenericError> {
		self.cancelled_notifications
			.lock()
			.expect("notification cancellation list mutex poisoned")
			.push(id);
		Ok(())
	}

	async fn activation_events(&self) -> Result<v01::NotificationActivations, v01::GenericError> {
		self.notification_activations.clone().ok_or_else(|| v01::GenericError {
			reason: "notification activation is unsupported".to_string(),
		})
	}
}

#[async_trait::async_trait]
impl PlatformPermissions for StubPlatform {
	async fn device_permission(
		&self,
		product: &ProductContext,
		request: v01::HostDevicePermissionRequest,
	) -> Result<crate::platform::PermissionDecision, v01::GenericError> {
		self.permission_prompt_products
			.lock()
			.expect("permission prompt products mutex poisoned")
			.push(product.clone());
		self.device_permission_requests
			.lock()
			.expect("device permission list mutex poisoned")
			.push(request);
		// Lets a concurrent request open its own prompt before this one answers.
		let mut yielded = false;
		futures::future::poll_fn(|cx| {
			if std::mem::replace(&mut yielded, true) {
				return std::task::Poll::Ready(());
			}
			cx.waker().wake_by_ref();
			std::task::Poll::Pending
		})
		.await;
		Ok(self
			.device_permission_decisions
			.lock()
			.expect("device permission decisions mutex poisoned")
			.pop_front()
			.unwrap_or(crate::platform::PermissionDecision::AllowAlways))
	}

	async fn remote_permission(
		&self,
		product: &ProductContext,
		request: v01::RemotePermissionRequest,
	) -> Result<crate::platform::PermissionDecision, v01::GenericError> {
		self.permission_prompt_products
			.lock()
			.expect("permission prompt products mutex poisoned")
			.push(product.clone());
		self.remote_permission_requests
			.lock()
			.expect("remote permission list mutex poisoned")
			.push(request);
		let gate = self.remote_permission_gate.lock().unwrap().take();
		if let Some(gate) = gate {
			let _ = gate.await;
		}
		if let Some(decision) = self
			.remote_permission_decisions
			.lock()
			.expect("remote permission decisions mutex poisoned")
			.pop_front()
		{
			return Ok(decision);
		}
		Ok(if self.remote_permission_denied {
			crate::platform::PermissionDecision::Deny
		} else {
			crate::platform::PermissionDecision::AllowAlways
		})
	}
}

#[async_trait::async_trait]
impl crate::platform::ExtrinsicVersionHost for StubPlatform {
	async fn transaction_extension_versions(
		&self,
	) -> Result<crate::platform::ExtensionVersionMap, v01::GenericError> {
		Ok(self.transaction_extension_versions.clone())
	}
}

#[async_trait::async_trait]
impl PlatformFeatures for StubPlatform {
	async fn feature_supported(
		&self,
		_request: v01::HostFeatureSupportedRequest,
	) -> Result<v01::HostFeatureSupportedResponse, v01::GenericError> {
		Ok(v01::HostFeatureSupportedResponse { supported: true })
	}
}

struct RecordingConnection {
	/// Scripts must not replay requests from a previously closed connection.
	sent: Arc<Mutex<Vec<String>>>,
	all_sent: Arc<Mutex<Vec<String>>>,
	responses: Vec<String>,
	rpc_responder: Option<RpcResponder>,
	method_responses: Vec<(&'static str, String)>,
	method_responses_gate: Arc<Mutex<Option<futures::channel::oneshot::Receiver<()>>>>,
	method_gates: MethodGates,
	sso_response_script: Option<SsoResponseScript>,
	sso_halted_subscribes: usize,
	auth_states: Arc<Mutex<Vec<AuthState>>>,
	pairing_success_response: bool,
	pairing_pending_response: bool,
	pairing_failure_response: bool,
	pairing_success_via_query: bool,
	pairing_silent_after_subscribe: bool,
	chain_responses_end: bool,
	closes: Arc<AtomicUsize>,
}

async fn wait_for_statement_subscribe_id(sent: Arc<Mutex<Vec<String>>>, index: usize) -> String {
	wait_for_rpc_method_id(sent, "statement_subscribeStatement", index).await
}

async fn wait_for_rpc_method_id(
	sent: Arc<Mutex<Vec<String>>>,
	method: &str,
	index: usize,
) -> String {
	// Long enough to outlast a halt pause.
	for _ in 0..5_000 {
		let ids = sent
			.lock()
			.expect("rpc list mutex poisoned")
			.iter()
			.filter_map(|request| {
				let value: serde_json::Value = serde_json::from_str(request).ok()?;
				(value.get("method")?.as_str()? == method)
					.then(|| value.get("id")?.as_str().map(ToString::to_string))?
			})
			.collect::<Vec<_>>();
		if let Some(id) = ids.get(index) {
			return id.clone();
		}
		futures_timer::Delay::new(Duration::from_millis(1)).await;
	}
	panic!("{method} request {index} was not issued");
}

fn retarget_sso_response(mut response: RemoteMessage, message_id: &str) -> RemoteMessage {
	response.message_id = format!("wallet-{message_id}");
	let RemoteMessageData::V1(data) = response.data;
	response.data = RemoteMessageData::V1(data.with_responding_to(message_id.to_string()));
	response
}

/// Peer statement frame that answers the connection's submitted request with
/// `response`.
fn sso_response_frame(
	sent: &Arc<Mutex<Vec<String>>>,
	session: &SessionInfo,
	response: RemoteMessage,
) -> String {
	let (_, request) = submitted_sso_request(sent, session);
	let response = retarget_sso_response(response, &request.message_id);
	new_statements_frame(
		"peer-sub",
		vec![sso_statement(
			session,
			pairing::SsoStatementData::Request {
				request_id: format!("wallet-response-{}", request.message_id),
				data: vec![response.encode()],
			},
			2,
		)],
	)
}

fn sso_scripted_responses(
	sent: Arc<Mutex<Vec<String>>>,
	script: SsoResponseScript,
	halted_subscribes: usize,
) -> BoxStream<'static, String> {
	let halts = stream::unfold(0, {
		let sent = sent.clone();
		move |halted| {
			let sent = sent.clone();
			async move {
				if halted == halted_subscribes {
					return None;
				}
				let id = wait_for_statement_subscribe_id(sent, halted).await;
				Some((chain_halted_frame(&id), halted + 1))
			}
		}
	});
	let answers = stream::unfold(0, move |state| {
		let sent = sent.clone();
		let script = script.clone();
		async move {
			match state {
				0 => {
					let id = wait_for_statement_subscribe_id(sent.clone(), halted_subscribes).await;
					Some((subscribe_ack_frame(&id, "own-sub"), 1))
				},
				1 => {
					let id =
						wait_for_statement_subscribe_id(sent.clone(), halted_subscribes + 1).await;
					Some((subscribe_ack_frame(&id, "peer-sub"), 2))
				},
				2 => {
					let id = wait_for_rpc_method_id(sent.clone(), SUBMIT_STATEMENT_METHOD, 0).await;
					Some((statement_submit_ack_frame(&id), 3))
				},
				3 => match &script {
					SsoResponseScript::Success { session, .. } |
					SsoResponseScript::Sequence { session, .. } |
					SsoResponseScript::PeerDisconnect { session } => {
						let (statement_request_id, _) = submitted_sso_request(&sent, session);
						Some((
							new_statements_frame(
								"own-sub",
								vec![sso_statement(
									session,
									pairing::SsoStatementData::Response {
										request_id: statement_request_id,
										response_code: 0,
									},
									1,
								)],
							),
							4,
						))
					},
				},
				4 => match script {
					SsoResponseScript::Success { session, response } => {
						Some((sso_response_frame(&sent, &session, *response), 5))
					},
					SsoResponseScript::Sequence { session, responses } => {
						let response = responses
							.lock()
							.expect("response list mutex poisoned")
							.pop_front()
							.expect("the SSO script has no response left");
						Some((sso_response_frame(&sent, &session, response), 5))
					},
					SsoResponseScript::PeerDisconnect { session } => {
						let (_, request) = submitted_sso_request(&sent, &session);
						let message_id = format!("wallet-disconnect-{}", request.message_id);
						Some((
							new_statements_frame(
								"peer-sub",
								vec![sso_statement(
									&session,
									pairing::SsoStatementData::Request {
										request_id: message_id.clone(),
										data: vec![
											RemoteMessage {
												message_id,
												data: RemoteMessageData::V1(
													v1::RemoteMessage::Disconnected,
												),
											}
											.encode(),
										],
									},
									2,
								)],
							),
							5,
						))
					},
				},
				_ => core::future::pending().await,
			}
		}
	});
	halts.chain(answers).boxed()
}

impl JsonRpcConnection for RecordingConnection {
	fn send(&self, request: String) {
		self.all_sent.lock().expect("rpc list mutex poisoned").push(request.clone());
		self.sent.lock().expect("rpc list mutex poisoned").push(request);
	}
	fn responses(&self) -> BoxStream<'static, String> {
		if let Some(responder) = self.rpc_responder.clone() {
			let sent = self.sent.clone();
			let gates = self.method_gates.clone();
			return stream::unfold(0, move |index| {
				let sent = sent.clone();
				let responder = responder.clone();
				let gates = gates.clone();
				async move {
					loop {
						let request = sent.lock().unwrap().get(index).cloned();
						if let Some(request) = request {
							let frames = responder(&request);
							if let Some(gate) = take_method_gate(&gates, &request) {
								let _ = gate.await;
							}
							return Some((frames, index + 1));
						}
						futures_timer::Delay::new(Duration::from_millis(1)).await;
					}
				}
			})
			.flat_map(stream::iter)
			.boxed();
		}
		if self.pairing_silent_after_subscribe {
			let sent = self.sent.clone();
			return Box::pin(stream::unfold(0, move |state| {
				let sent = sent.clone();
				async move {
					match state {
						0 => {
							let id = wait_for_statement_subscribe_id(sent.clone(), 0).await;
							Some((subscribe_ack_frame(&id, "pairing-sub"), 1))
						},
						_ => core::future::pending().await,
					}
				}
			}));
		}
		if self.pairing_success_via_query {
			let auth_states = self.auth_states.clone();
			let sent = self.sent.clone();
			return Box::pin(stream::unfold(0, move |state| {
				let auth_states = auth_states.clone();
				let sent = sent.clone();
				async move {
					match state {
						0 => {
							let id = wait_for_statement_subscribe_id(sent.clone(), 0).await;
							Some((subscribe_ack_frame(&id, "pairing-sub"), 1))
						},
						1 => {
							let query_id = wait_for_statement_subscribe_id(sent.clone(), 1).await;
							Some((subscribe_ack_frame(&query_id, "query-sub"), 2))
						},
						2 => {
							for _ in 0..100 {
								if let Some(deeplink) = first_pairing_deeplink(&auth_states) {
									return Some((
										new_statements_frame(
											"query-sub",
											vec![wallet_handshake_statement(&deeplink)],
										),
										3,
									));
								}
								futures_timer::Delay::new(Duration::from_millis(1)).await;
							}
							panic!("pairing deeplink was not presented");
						},
						_ => core::future::pending().await,
					}
				}
			}));
		}
		if self.pairing_failure_response {
			let auth_states = self.auth_states.clone();
			let sent = self.sent.clone();
			return Box::pin(stream::unfold(0, move |state| {
				let auth_states = auth_states.clone();
				let sent = sent.clone();
				async move {
					match state {
						0 => {
							let id = wait_for_statement_subscribe_id(sent.clone(), 0).await;
							Some((subscribe_ack_frame(&id, "pairing-sub"), 1))
						},
						1 => {
							for _ in 0..100 {
								if let Some(deeplink) = first_pairing_deeplink(&auth_states) {
									return Some((
										new_statements_frame(
											"pairing-sub",
											vec![failed_wallet_handshake_statement(
												&deeplink,
												"The operation couldn't be completed. (SubstrateSdk.JSONRPCError error 1.)",
											)],
										),
										2,
									));
								}
								futures_timer::Delay::new(Duration::from_millis(1)).await;
							}
							panic!("pairing deeplink was not presented");
						},
						_ => core::future::pending().await,
					}
				}
			}));
		}
		if self.pairing_pending_response {
			let auth_states = self.auth_states.clone();
			let sent = self.sent.clone();
			return Box::pin(stream::unfold(0, move |state| {
				let auth_states = auth_states.clone();
				let sent = sent.clone();
				async move {
					match state {
						0 => {
							let id = wait_for_statement_subscribe_id(sent.clone(), 0).await;
							Some((subscribe_ack_frame(&id, "pairing-sub"), 1))
						},
						1 => {
							for _ in 0..100 {
								if let Some(deeplink) = first_pairing_deeplink(&auth_states) {
									return Some((
										new_statements_frame(
											"pairing-sub",
											vec![pending_wallet_handshake_statement(&deeplink)],
										),
										2,
									));
								}
								futures_timer::Delay::new(Duration::from_millis(1)).await;
							}
							panic!("pairing deeplink was not presented");
						},
						_ => core::future::pending().await,
					}
				}
			}));
		}
		if self.pairing_success_response {
			let auth_states = self.auth_states.clone();
			let sent = self.sent.clone();
			return Box::pin(stream::unfold(0, move |state| {
				let auth_states = auth_states.clone();
				let sent = sent.clone();
				async move {
					match state {
						0 => {
							let id = wait_for_statement_subscribe_id(sent.clone(), 0).await;
							Some((subscribe_ack_frame(&id, "pairing-sub"), 1))
						},
						1 => {
							for _ in 0..100 {
								if let Some(deeplink) = first_pairing_deeplink(&auth_states) {
									return Some((
										new_statements_frame(
											"pairing-sub",
											vec![wallet_handshake_statement(&deeplink)],
										),
										2,
									));
								}
								futures_timer::Delay::new(Duration::from_millis(1)).await;
							}
							panic!("pairing deeplink was not presented");
						},
						_ => core::future::pending().await,
					}
				}
			}));
		}
		if let Some(script) = self.sso_response_script.clone() {
			return sso_scripted_responses(self.sent.clone(), script, self.sso_halted_subscribes);
		}
		if !self.method_responses.is_empty() {
			let gate = self.method_responses_gate.clone();
			return Box::pin(
				method_keyed_responses(self.sent.clone(), self.method_responses.clone()).then(
					move |answer| {
						let gate =
							gate.lock().expect("method responses gate mutex poisoned").take();
						async move {
							if let Some(gate) = gate {
								let _ = gate.await;
							}
							answer
						}
					},
				),
			);
		}
		if self.responses.is_empty() {
			if self.chain_responses_end {
				// Ending immediately tears the connection down before the
				// request is recorded.
				let sent = self.sent.clone();
				return Box::pin(stream::unfold(sent, move |sent| async move {
					for _ in 0..2000 {
						if !sent.lock().expect("rpc list mutex poisoned").is_empty() {
							return None;
						}
						futures_timer::Delay::new(Duration::from_millis(1)).await;
					}
					None
				}));
			}
			Box::pin(futures::stream::pending())
		} else {
			let responses = self.responses.clone();
			let sent = self.sent.clone();
			Box::pin(stream::unfold(0, move |index| {
				let responses = responses.clone();
				let sent = sent.clone();
				async move {
					let Some(response) = responses.get(index).cloned() else {
						return core::future::pending().await;
					};
					wait_for_matching_request_id(sent, &response).await;
					Some((response, index + 1))
				}
			}))
		}
	}

	fn close(&self) {
		self.closes.fetch_add(1, Ordering::SeqCst);
	}
}

/// The gate queued for `request`, if any, removed from `gates`: the first
/// whose key the request frame contains.
fn take_method_gate(
	gates: &MethodGates,
	request: &str,
) -> Option<futures::channel::oneshot::Receiver<()>> {
	let mut gates = gates.lock().expect("method gate mutex poisoned");
	let index = gates.iter().position(|(gated, _)| request.contains(gated))?;
	Some(gates.remove(index).1)
}

/// The scripting key for one request: a `state_call` is keyed by the runtime API
/// it names, every other method by its own name.
///
/// A path that reads both metadata and a view function issues both through
/// `state_call`, so keying those two apart is what lets a script answer them
/// differently.
fn response_key(request: &serde_json::Value) -> Option<&str> {
	let method = request["method"].as_str()?;
	if method == "state_call" {
		return Some(request["params"][0].as_str().unwrap_or(method));
	}
	Some(method)
}

/// Answer each request as it arrives, keyed by [`response_key`], echoing its id.
///
/// Repeated entries for one key are answered in call order. Running past the
/// last one panics rather than replaying it: a script that answers fewer calls
/// than the code makes would otherwise hand a response meant for one read to a
/// different one, which decodes to a plausible wrong value instead of failing.
///
/// Exhausted method scripts panic so one read cannot reuse another's response.
///
/// Waits indefinitely for the next request rather than giving up after a fixed
/// number of polls, so work between requests cannot race the pump.
fn method_keyed_responses(
	sent: Arc<Mutex<Vec<String>>>,
	answers: Vec<(&'static str, String)>,
) -> BoxStream<'static, String> {
	Box::pin(stream::unfold(0usize, move |answered| {
		let sent = sent.clone();
		let answers = answers.clone();
		async move {
			loop {
				let request = sent.lock().expect("rpc list mutex poisoned").get(answered).cloned();
				if let Some(request) = request {
					let value: serde_json::Value =
						serde_json::from_str(&request).expect("request is valid JSON");
					let id = value["id"].as_str().expect("request carries a string id");
					let key = response_key(&value).expect("request carries a method");
					let occurrence = sent
						.lock()
						.expect("rpc list mutex poisoned")
						.iter()
						.take(answered)
						.filter(|earlier| {
							serde_json::from_str::<serde_json::Value>(earlier)
								.ok()
								.and_then(|earlier| response_key(&earlier).map(str::to_owned))
								.is_some_and(|candidate| candidate == key)
						})
						.count();
					let scripted = answers
						.iter()
						.filter(|(candidate, _)| *candidate == key)
						.collect::<Vec<_>>();
					let result = scripted
						.get(occurrence)
						.map(|(_, body)| body.clone())
						.unwrap_or_else(|| {
							panic!(
								"`{key}` was called {} times, and the script has {} response(s) for it",
								occurrence + 1,
								scripted.len(),
							)
						});
					return Some((
						format!(r#"{{"jsonrpc":"2.0","id":"{id}","result":{result}}}"#),
						answered + 1,
					));
				}
				futures_timer::Delay::new(Duration::from_millis(1)).await;
			}
		}
	}))
}

async fn wait_for_matching_request_id(sent: Arc<Mutex<Vec<String>>>, response: &str) {
	let Some(id) = json_rpc_id(response) else {
		return;
	};
	for _ in 0..100 {
		if sent
			.lock()
			.expect("rpc list mutex poisoned")
			.iter()
			.any(|request| json_rpc_id(request).as_deref() == Some(id.as_str()))
		{
			return;
		}
		futures_timer::Delay::new(Duration::from_millis(1)).await;
	}
	panic!("request {id} was not issued before scripted response");
}

fn json_rpc_id(frame: &str) -> Option<String> {
	let value: serde_json::Value = serde_json::from_str(frame).ok()?;
	match value.get("id")? {
		serde_json::Value::String(value) => Some(value.clone()),
		serde_json::Value::Number(value) => Some(value.to_string()),
		_ => None,
	}
}

/// Sets its flag when dropped, marking a cancelled pending operation.
struct DropFlagGuard(Arc<AtomicBool>);

impl Drop for DropFlagGuard {
	fn drop(&mut self) {
		self.0.store(true, std::sync::atomic::Ordering::SeqCst);
	}
}

impl StubPlatform {
	fn check_coinage_storage(&self, key: &CoreStorageKey) -> Result<(), v01::GenericError> {
		if matches!(key, CoreStorageKey::MainPurseCoinage { .. }) {
			self.main_purse_storage_accesses.fetch_add(1, Ordering::SeqCst);
			if self.guard_main_purse_storage {
				return Err(v01::GenericError { reason: "Native Coinage owns main purse".into() });
			}
		}
		Ok(())
	}
}

#[async_trait::async_trait]
impl ChainProvider for StubPlatform {
	async fn connect(
		&self,
		genesis_hash: [u8; 32],
	) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
		// Recorded before the failure branches: a test asserting which chain
		// was dialled needs the attempt even when the connect never succeeds.
		self.chain_connects
			.lock()
			.expect("chain connect mutex poisoned")
			.push(genesis_hash);
		if let Some(reason) = self.chain_connect_error {
			return Err(ProviderError::Host { reason: reason.to_string() });
		}
		let failure = self
			.chain_connect_failures
			.lock()
			.expect("chain connect failure mutex poisoned")
			.pop_front();
		if let Some(reason) = failure {
			return Err(ProviderError::Transport { reason: reason.to_string() });
		}
		if genesis_hash == UNSERVED_GENESIS || self.unreachable_genesis == Some(genesis_hash) {
			return Err(ProviderError::Host { reason: "fixture serves no such chain".to_string() });
		}
		if self.chain_connect_pending {
			let _guard = DropFlagGuard(self.pending_connect_dropped.clone());
			core::future::pending::<()>().await;
		}
		if let Some(handover) = &self.chain_connect_handover {
			let _ = handover.clone().await;
		}
		let chain_rpc_responder = self.chain_rpc_responder.clone().map(|responder| {
			Arc::new(move |request: &str| responder(genesis_hash, request)) as RpcResponder
		});
		Ok(Box::new(RecordingConnection {
			sent: Arc::default(),
			all_sent: self.sent_rpc.clone(),
			responses: self.rpc_responses.clone(),
			rpc_responder: self.rpc_responder.clone().or(chain_rpc_responder),
			method_responses: self.rpc_method_responses.clone(),
			method_responses_gate: self.rpc_method_responses_gate.clone(),
			method_gates: self.rpc_method_gates.clone(),
			sso_response_script: self.sso_response_script.clone(),
			sso_halted_subscribes: self.sso_halted_subscribes,
			auth_states: self.auth_states.clone(),
			pairing_success_response: self.pairing_success_response,
			pairing_pending_response: self.pairing_pending_response,
			pairing_failure_response: self.pairing_failure_response,
			pairing_success_via_query: self.pairing_success_via_query,
			pairing_silent_after_subscribe: self.pairing_silent_after_subscribe,
			chain_responses_end: self.chain_responses_end,
			closes: self.chain_closes.clone(),
		}))
	}
}

#[async_trait::async_trait]
impl HopProvider for StubPlatform {
	async fn allowed_hop_endpoints(
		&self,
		bulletin_genesis_hash: [u8; 32],
	) -> Result<Vec<String>, v01::GenericError> {
		match &self.hop_provider {
			Some(provider) => provider.allowed_hop_endpoints(bulletin_genesis_hash).await,
			None => Ok(Vec::new()),
		}
	}

	async fn connect_hop(
		&self,
		bulletin_genesis_hash: [u8; 32],
		endpoint: String,
	) -> Result<Box<dyn JsonRpcConnection>, v01::GenericError> {
		let provider = self.hop_provider.as_ref().ok_or_else(|| v01::GenericError {
			reason: "HOP provider unavailable in this fixture".to_string(),
		})?;
		let allowed = provider.allowed_hop_endpoints(bulletin_genesis_hash).await?;
		crate::platform::ensure_allowed_hop_endpoint(&endpoint, &allowed)?;
		provider.connect_hop(bulletin_genesis_hash, endpoint).await
	}
}

#[async_trait::async_trait]
impl NativeChatFilesHost for StubPlatform {
	async fn pick_chat_files(
		&self,
		request: NativeChatFilePickRequest,
	) -> Result<Vec<NativeChatPickedFile>, v01::GenericError> {
		self.chat_files_backend()?.pick_chat_files(request).await
	}

	async fn read_chat_file(
		&self,
		source_id: String,
		offset: u64,
		length: u32,
	) -> Result<Vec<u8>, v01::GenericError> {
		self.chat_files_backend()?.read_chat_file(source_id, offset, length).await
	}

	async fn release_chat_file(&self, source_id: String) -> Result<(), v01::GenericError> {
		self.chat_files_backend()?.release_chat_file(source_id).await
	}

	async fn begin_chat_file_export(
		&self,
		request: NativeChatFileExportRequest,
	) -> Result<Option<String>, v01::GenericError> {
		self.chat_files_backend()?.begin_chat_file_export(request).await
	}

	async fn write_chat_file_export(
		&self,
		export_id: String,
		offset: u64,
		data: Vec<u8>,
	) -> Result<(), v01::GenericError> {
		self.chat_files_backend()?.write_chat_file_export(export_id, offset, data).await
	}

	async fn finish_chat_file_export(&self, export_id: String) -> Result<(), v01::GenericError> {
		self.chat_files_backend()?.finish_chat_file_export(export_id).await
	}

	async fn cancel_chat_file_export(&self, export_id: String) -> Result<(), v01::GenericError> {
		self.chat_files_backend()?.cancel_chat_file_export(export_id).await
	}
}

impl StubPlatform {
	fn chat_files_backend(&self) -> Result<&dyn NativeChatFilesHost, v01::GenericError> {
		self.native_chat_files.as_deref().ok_or_else(|| v01::GenericError {
			reason: "native Chat files unavailable in this fixture".into(),
		})
	}
}

impl AuthPresenter for StubPlatform {
	fn auth_state_changed(&self, state: AuthState) {
		self.auth_states
			.lock()
			.expect("auth state list mutex poisoned")
			.push(state.clone());
		let hook = self.on_auth_state.lock().expect("auth state hook mutex poisoned").clone();
		if let Some(hook) = hook {
			hook(&state);
		}
	}
}

#[async_trait::async_trait]
impl UserConfirmation for StubPlatform {
	async fn confirm_permission(
		&self,
		review: UserConfirmationReview,
	) -> Result<crate::platform::PermissionDecision, v01::GenericError> {
		let confirmed = self.confirm_user_action(review).await?;
		Ok(self
			.permission_confirmation_decisions
			.lock()
			.expect("permission confirmation mutex poisoned")
			.pop_front()
			.unwrap_or(if confirmed {
				crate::platform::PermissionDecision::AllowAlways
			} else {
				crate::platform::PermissionDecision::Deny
			}))
	}

	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, v01::GenericError> {
		let (error, confirmed) = match review {
			UserConfirmationReview::Calling(review) => {
				self.calling_reviews.lock().unwrap().push(review);
				(self.calling_error, self.calling_confirmed)
			},
			UserConfirmationReview::SignPayload(review) => {
				self.sign_payload_reviews
					.lock()
					.expect("sign payload review list mutex poisoned")
					.push(review);
				(self.sign_payload_error, self.sign_payload_confirmed)
			},
			UserConfirmationReview::SignRaw(review) => {
				self.sign_raw_reviews
					.lock()
					.expect("raw signing review list mutex poisoned")
					.push(review);
				(self.sign_raw_error, self.sign_raw_confirmed)
			},
			UserConfirmationReview::SignVrf(review) => {
				self.sign_vrf_reviews
					.lock()
					.expect("VRF signing review list mutex poisoned")
					.push(review);
				(self.sign_vrf_error, self.sign_vrf_confirmed)
			},
			UserConfirmationReview::StatementStoreProductSign(review) => {
				self.statement_store_product_sign_reviews
					.lock()
					.expect("statement store product sign review list mutex poisoned")
					.push(review);
				(self.sign_raw_error, self.sign_raw_confirmed)
			},
			UserConfirmationReview::CreateTransaction(review) => {
				self.create_transaction_reviews
					.lock()
					.expect("create transaction review list mutex poisoned")
					.push(review);
				let gate = self
					.create_transaction_confirmation_gate
					.lock()
					.expect("transaction confirmation gate mutex poisoned")
					.take();
				if let Some(gate) = gate {
					gate.await.expect("transaction confirmation gate was released");
				}
				(self.create_transaction_error, self.create_transaction_confirmed)
			},
			UserConfirmationReview::AccountAlias(_) => {
				(self.account_alias_error, self.account_alias_confirmed)
			},
			UserConfirmationReview::CreateProof(_) => {
				(self.create_proof_error, self.create_proof_confirmed)
			},
			UserConfirmationReview::AccountAccess(review) => {
				self.account_access_reviews
					.lock()
					.expect("account access review list mutex poisoned")
					.push(review);
				let gate = self
					.account_access_confirmation_gate
					.lock()
					.expect("account access gate mutex poisoned")
					.take();
				if let Some(gate) = gate {
					gate.await.expect("account access gate was released");
				}
				(self.account_access_error, self.account_access_confirmed)
			},
			UserConfirmationReview::IdentityDisclosure(_) => {
				self.identity_disclosure_calls.fetch_add(1, Ordering::SeqCst);
				let gate = self.identity_disclosure_confirmation_gate.lock().take();
				if let Some(gate) = gate {
					gate.await.expect("identity disclosure gate was released");
				}
				(self.identity_disclosure_error, self.identity_disclosure_confirmed)
			},
			UserConfirmationReview::ChatAuthority(review) => {
				self.chat_authority_reviews.lock().push(review);
				(self.chat_authority_error, self.chat_authority_confirmed)
			},
			UserConfirmationReview::MainPurseChatPayment(review) => {
				self.main_purse_chat_payment_reviews
					.lock()
					.expect("main purse payment review list mutex poisoned")
					.push(review);
				(self.main_purse_chat_payment_error, self.main_purse_chat_payment_confirmed)
			},
			UserConfirmationReview::ResourceAllocation(review) => {
				self.resource_allocation_reviews
					.lock()
					.expect("resource allocation review list mutex poisoned")
					.push(review);
				let gate = self
					.resource_allocation_confirmation_gate
					.lock()
					.expect("resource confirmation gate mutex poisoned")
					.take();
				if let Some(gate) = gate {
					gate.await.expect("resource confirmation gate was released");
				}
				(self.resource_allocation_error, self.resource_allocation_confirmed)
			},
			UserConfirmationReview::ProductSubtree(review) => {
				self.product_subtree_reviews
					.lock()
					.expect("product subtree review list mutex poisoned")
					.push(review);
				(None, !self.product_subtree_denied)
			},
			UserConfirmationReview::ProfileDisclosure(review) => {
				self.profile_disclosure_reviews
					.lock()
					.expect("profile disclosure review list mutex poisoned")
					.push(review);
				(self.profile_disclosure_error, self.profile_disclosure_confirmed)
			},
			UserConfirmationReview::NftPurseDrain(review) => {
				self.nft_purse_drain_reviews
					.lock()
					.expect("NFT purse drain review list mutex poisoned")
					.push(review);
				(None, self.nft_purse_drain_confirmed)
			},
			UserConfirmationReview::Content(review) => {
				self.content_reviews
					.lock()
					.expect("content review list mutex poisoned")
					.push(review);
				(None, self.content_confirmed)
			},
			UserConfirmationReview::Honour(review) => {
				self.honour_reviews
					.lock()
					.expect("Honour review list mutex poisoned")
					.push(review);
				let gate = self
					.honour_confirmation_gate
					.lock()
					.expect("Honour confirmation gate mutex poisoned")
					.take();
				if let Some(gate) = gate {
					gate.await.expect("the test dropped the Honour confirmation gate");
				}
				let confirmed = !self.honour_declined;
				if confirmed {
					// Moved under this lock, so a test that finds both gates empty
					// knows a request waits for it.
					let mut registration_gate = self
						.honour_registration_gate
						.lock()
						.expect("Honour registration gate mutex poisoned");
					if let Some(gate) = registration_gate.take() {
						*self
							.rpc_method_responses_gate
							.lock()
							.expect("method responses gate mutex poisoned") = Some(gate);
					}
				}
				(None, confirmed)
			},
		};
		if let Some(reason) = error {
			return Err(v01::GenericError { reason: reason.to_string() });
		}
		Ok(confirmed)
	}
}

impl ThemeHost for StubPlatform {
	fn subscribe_theme(
		&self,
	) -> BoxStream<'static, Result<v01::HostThemeSubscribeItem, v01::GenericError>> {
		if self.theme_stream_pending {
			return Box::pin(PendingThemeStream { dropped: self.theme_stream_dropped.clone() });
		}
		// A custom name, not `Default`: the core must forward whatever the host
		// reports instead of substituting a name of its own.
		Box::pin(stream::once(async {
			Ok(v01::HostThemeSubscribeItem {
				name: v01::ThemeName::Custom("midnight".to_string()),
				variant: v01::ThemeVariant::Dark,
			})
		}))
	}
}

impl LocaleHost for StubPlatform {
	fn subscribe_locale(
		&self,
	) -> BoxStream<'static, Result<crate::latest::HostLocaleSubscribeItem, v01::GenericError>> {
		Box::pin(stream::once(async {
			Ok(crate::latest::HostLocaleSubscribeItem {
				time_zone: None,
				language_tag: "zh-Hans".to_string(),
			})
		}))
	}
}

#[async_trait::async_trait]
impl PreimageHost for StubPlatform {
	fn lookup_preimage(
		&self,
		_key: [u8; 32],
	) -> BoxStream<'static, Result<Option<Vec<u8>>, v01::GenericError>> {
		let value = self.preimage_lookup_value.clone();
		Box::pin(stream::once(async move { Ok(value) }))
	}
}

#[cfg(test)]
mod payment_review_tests {
	use super::*;

	fn payment_review() -> UserConfirmationReview {
		UserConfirmationReview::MainPurseChatPayment(MainPurseChatPaymentReview {
			calling_product_id: "chat.paseo".to_string(),
			recipient_identity: [1; 32],
			recipient_username: Some("recipient.paseo".to_string()),
			amount_cents: 125,
			max_debit_cents: 130,
			genesis_hash: [2; 32],
			coinage_instance_id: None,
			operation_id: [3; 32],
		})
	}

	#[test]
	fn reusable_approvals_never_authorize_main_purse_payments() {
		let platform = StubPlatform {
			chat_authority_confirmed: true,
			sign_payload_confirmed: true,
			sign_raw_confirmed: true,
			create_transaction_confirmed: true,
			resource_allocation_confirmed: true,
			..Default::default()
		};
		assert_eq!(
			futures::executor::block_on(platform.confirm_user_action(payment_review())),
			Ok(false)
		);
	}

	#[test]
	fn payment_approval_is_explicit_and_prompt_errors_fail_closed() {
		let mut platform =
			StubPlatform { main_purse_chat_payment_confirmed: true, ..Default::default() };
		assert_eq!(
			futures::executor::block_on(platform.confirm_user_action(payment_review())),
			Ok(true)
		);
		platform.main_purse_chat_payment_error = Some("prompt unavailable");
		assert!(
			futures::executor::block_on(platform.confirm_user_action(payment_review())).is_err()
		);
		platform.main_purse_chat_payment_error = None;
		platform.main_purse_chat_payment_confirmed = false;
		assert_eq!(
			futures::executor::block_on(platform.confirm_user_action(payment_review())),
			Ok(false)
		);
	}
}

/// The Paseo Next Asset Hub metadata the decoding tests read calls against.
pub fn asset_hub_fixture_metadata() -> subxt::ArcMetadata {
	let bytes = include_bytes!(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale"
	));
	subxt::Metadata::decode_from(&bytes[..])
		.expect("the Asset Hub fixture decodes")
		.arc()
}

/// `System::remark(b"hi")` on the Asset Hub fixture: pallet 0, call 0, then
/// the compact length and the bytes.
pub const REMARK_HI_CALL: [u8; 5] = [0x00, 0x00, 0x08, 0x68, 0x69];

/// A `create_and_submit_transaction` request for [`REMARK_HI_CALL`] on
/// `genesis_hash`, signed by `origin_owner`'s first account.
pub fn remark_hand_over_request(
	origin_owner: &str,
	genesis_hash: [u8; 32],
) -> truapi::versioned::signing::HostCreateAndSubmitTransactionRequest {
	truapi::versioned::signing::HostCreateAndSubmitTransactionRequest::V1(
		v01::HostCreateAndSubmitTransactionRequest {
			name: v01::DurableTransactionName { group: "group".into(), key: "key".into() },
			origin: v01::TransactionOrigin::ProductAccount(account_id(origin_owner, 0)),
			genesis_hash,
			call_data: REMARK_HI_CALL.to_vec(),
			retry_rules: v01::RetryRules {
				max_retries: 1,
				deadline: None,
				retry_on: v01::RetryableFailures { expired: true, rejected: true },
			},
		},
	)
}
