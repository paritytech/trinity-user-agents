use super::*;
use crate::{WorkerAttempt, WorkerEngine, WorkerLaunch};
use std::{
	collections::{BTreeMap, HashMap},
	sync::{Arc, Mutex, atomic::Ordering, mpsc},
};

use crate::platform::{
	AuthPresenter, AuthState, ChainProvider, DevicePermissionStatus, DubCheckError, ExecutableKind,
	HostChain, LocaleHost, PermissionAuthorizationRequest, PermissionAuthorizationStatus,
	PermissionDecision, PreimageHost, ProductContext, ProductId, ProductStorage, ProductStorageKey,
	ProductStorageScope, ProviderError, StackFetchAnswer, StackFetchRequest, StackImport,
	StackImportError, StackRefreshOutcome, StackServices, StackStatus, ThemeHost, UserConfirmation,
	UserConfirmationReview,
};
use futures::stream::{BoxStream, StreamExt};
use parity_scale_codec::Encode;
use trinity_stack::{Descriptor, Pointer};
use truapi::v01;

use super::ws_bridge::WsBridgeStartError;
use crate::{
	PairedSsoPeer, PairingProposal,
	host_internal::bulletin::preimage_key,
	host_logic::sso::pairing::PairingStackRefusal,
	markers::{
		self, CHAIN_FOLLOW_BUDGET_REACHED, MARKERS, MarkerClass, NATIVE_PUSH_NOTIFICATION,
		Severity, WIRE_UNKNOWN_DISCRIMINANT,
	},
	test_support::{AssetMetadata, Sufficiency, asset_details, assets_key},
};

use super::{
	callbacks::{HostCallbacks, NativeChatCallbacks, NativeDubCheckCallbacks, NativeGameCallbacks},
	config::{
		HostRuntimeConfig, NativeResolvedHostRuntimeConfig, NativeRuntimeConfigError,
		ProductExecutionConfig, check_stack_dub_for_claim, native_host_platform,
	},
	errors::HostRejection,
	events::NativeEventBus,
	platform::{CallbackPlatform, ChatCallbackPlatform, GameCallbackPlatform},
	runtime::{NativePairingError, NativeProductExecution, NativeTrUApiHostRuntime},
};
use crate::platform::{CreateTransactionReview, LegacySigningAccount};
use truapi::{Bytes32, v01::LegacyAccountTxPayload};

pub type PreimageFixtureEntries = Vec<(Vec<u8>, Option<Vec<u8>>)>;

#[test]
fn an_unexpected_foreign_error_converts_instead_of_panicking() {
	// A host that throws an exception its trait does not declare lands in
	// `try_convert_unexpected_callback_error`. Without a `From` impl the
	// generic converter panics, and `panic = "abort"` turns that into a
	// process abort on the shipping build.
	let reason = "android.database.sqlite.SQLiteFullException";
	let rejection = <HostRejection as uniffi::ConvertError<crate::UniFfiTag>>::
        try_convert_unexpected_callback_error(
            uniffi::UnexpectedUniFFICallbackError::new(reason),
        )
        .expect("an unexpected foreign error must convert");
	let HostRejection::Rejected { reason: converted } = rejection;
	assert_eq!(converted, reason);

	let storage = <v01::HostLocalStorageReadError as uniffi::ConvertError<crate::UniFfiTag>>::
        try_convert_unexpected_callback_error(
            uniffi::UnexpectedUniFFICallbackError::new(reason),
        )
        .expect("an unexpected foreign error must convert");
	assert_eq!(storage, v01::HostLocalStorageReadError::Unknown { reason: reason.to_string() });

	let navigate = <v01::HostNavigateToError as uniffi::ConvertError<crate::UniFfiTag>>::
        try_convert_unexpected_callback_error(
            uniffi::UnexpectedUniFFICallbackError::new(reason),
        )
        .expect("an unexpected foreign error must convert");
	assert_eq!(navigate, v01::HostNavigateToError::Unknown { reason: reason.to_string() });
}

#[test]
fn an_unexpected_foreign_error_keeps_a_bounded_reason() {
	// The reason travels: later warnings render it and the product is handed
	// it, so the bound belongs on the value rather than on the one line that
	// reports the conversion.
	let thrown = format!("SQLiteFullException\n\tat Foo.bar{}", "e".repeat(400));
	let rejection = <HostRejection as uniffi::ConvertError<crate::UniFfiTag>>::
        try_convert_unexpected_callback_error(
            uniffi::UnexpectedUniFFICallbackError::new(&thrown),
        )
        .expect("an unexpected foreign error must convert");

	let HostRejection::Rejected { reason: converted } = rejection;
	assert!(!converted.chars().any(char::is_control), "{converted}");
	assert!(converted.chars().count() < thrown.chars().count(), "{converted}");
	assert!(converted.starts_with("SQLiteFullException"), "{converted}");
}

pub fn text_chat_action(text: &str) -> v01::HostChatActionSubscribeItem {
	v01::HostChatActionSubscribeItem {
		room_id: "room".to_string(),
		peer: "native".to_string(),
		payload: v01::ChatActionPayload::MessagePosted(v01::ChatMessageContent::Text {
			text: text.to_string(),
		}),
	}
}

/// Claim a product's worker and take the attempt its engine was asked to start.
pub fn claimed_attempt(
	config: HostRuntimeConfig,
	product: &str,
) -> (Arc<NativeTrUApiHostRuntime>, Arc<crate::WorkerHold>, Arc<WorkerAttempt>) {
	let (starts, attempts) = mpsc::channel();
	let host = NativeTrUApiHostRuntime::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		config,
		Arc::new(starts),
	)
	.unwrap();
	let claim = host.claim_worker(ProductId::for_test(product)).unwrap();
	(host, claim, attempts.try_recv().unwrap())
}

/// Open a worker through the attempt for its claim, with the product's own callbacks.
pub fn claimed_worker(
	config: HostRuntimeConfig,
	product: &str,
	callbacks: Arc<EventCallbacks>,
	chat: Option<Arc<dyn NativeChatCallbacks>>,
) -> (Arc<NativeTrUApiHostRuntime>, Arc<crate::WorkerHold>, Arc<NativeProductExecution>) {
	let (host, claim, attempt) = claimed_attempt(config, product);
	let worker = attempt
		.open_execution(ExecutionCallbacks { host: callbacks, chat, game: None })
		.unwrap();
	(host, claim, worker)
}

/// The handle observers call an opened attempt's worker through.
pub fn worker_calls(attempt: &WorkerAttempt) -> Arc<crate::WorkerExecution> {
	attempt.reserved_execution().expect("an opened attempt has its execution")
}

/// A product handshake that names `codec_version` as the codec the product speaks.
pub fn handshake_frame(codec_version: u8) -> tokio_tungstenite::tungstenite::Message {
	use crate::frame::{MESSAGE_TYPE_REQUEST, Payload, ProtocolMessage, request_ids};

	let ids = request_ids("system_handshake").expect("known request method");
	let request = truapi::versioned::system::HostHandshakeRequest::V1(v01::HostHandshakeRequest {
		codec_version,
	});
	let frame = ProtocolMessage {
		request_id: "handshake".into(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: MESSAGE_TYPE_REQUEST,
			value: request.encode(),
		},
	};
	tokio_tungstenite::tungstenite::Message::Binary(frame.encode())
}

/// A worker engine that drops every attempt it is asked to start, for a test that needs no
/// worker.
pub fn no_workers() -> Arc<dyn WorkerEngine> {
	Arc::new(mpsc::channel().0)
}

impl WorkerEngine for mpsc::Sender<Arc<WorkerAttempt>> {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		let _ = self.send(attempt);
		Arc::new(|| {})
	}
}

pub struct EventCallbacks {
	pub logs: Mutex<Vec<(String, String)>>,
	pub events: Mutex<Vec<(String, Vec<crate::logging::CoreAttribute>)>>,
	pub cover_requests: Mutex<Vec<bool>>,
	pub turn_requests: Mutex<Vec<truapi::latest::PocketCardSide>>,
	pub chat_room_status: Mutex<truapi::latest::ChatRoomRegistrationStatus>,
	/// The refusal of `create_room`, if any.
	pub chat_room_refusal: Mutex<Option<truapi::latest::HostChatCreateRoomError>>,
	pub chat_created_rooms: Mutex<Vec<(String, String, Option<truapi::latest::ImageSource>)>>,
	pub chat_bot_status: Mutex<v01::ChatBotRegistrationStatus>,
	pub chat_registered_bots: Mutex<Vec<(String, String, String)>>,
	pub chat_bot_rejection: Mutex<Option<String>>,
	pub chat_post_rejection: Mutex<Option<String>>,
	pub chat_posted: Mutex<Vec<(String, v01::ChatMessageContent, Option<String>)>>,
	pub chat_room_footers: Mutex<Vec<(String, truapi::latest::ChatRoomFooter)>>,
	/// The rejection reason of `list_rooms`, and so of `room`, if any.
	pub chat_list_rejection: Mutex<Option<String>>,
	/// Chat declarations the core handed over, as `"<callback> <room>"`.
	pub chat_declared: Mutex<Vec<String>>,
	pub chat_room_configs: Mutex<HashMap<String, truapi::latest::ChatRoomConfig>>,
	pub chat_feed: Mutex<Vec<(String, truapi::latest::ChatFeedUpdate, bool)>>,
	/// The answer of `update_feed`.
	pub chat_feed_answer: Mutex<Result<crate::platform::ChatFeedOutcome, HostRejection>>,
	/// The host serves no metadata change, preview, delete or feed update, as
	/// a host that keeps the defaults of its bridge.
	pub chat_unserved: Mutex<bool>,
	pub theme: Mutex<v01::HostThemeSubscribeItem>,
	pub locale: Mutex<v01::HostLocaleSubscribeItem>,
	pub preimages: Mutex<PreimageFixtureEntries>,
	/// Number of `lookup_preimage` calls.
	pub preimage_lookups: std::sync::atomic::AtomicUsize,
	pub preimage_rejection: Mutex<Option<String>>,
	pub auth_states: Mutex<Vec<AuthState>>,
	pub chain_id: Mutex<Option<u32>>,
	/// The connection `chain_connect` opens for a genesis hash, in place of
	/// `chain_id`.
	pub chain_ids: Mutex<HashMap<Vec<u8>, u32>>,
	pub on_chain_connect: Mutex<Option<Box<dyn FnOnce() + Send>>>,
	/// Gets each request `chain_send` accepts, with its connection.
	pub on_chain_send: Mutex<Option<mpsc::Sender<(u32, String)>>>,
	pub chain_connects: Mutex<Vec<Vec<u8>>>,
	pub chain_sends: Mutex<Vec<(u32, String)>>,
	pub chain_send_rejection: Mutex<Option<String>>,
	pub chain_closes: Mutex<Vec<u32>>,
	/// Devices reported as paired, in arrival order.
	pub paired_devices: Mutex<Vec<PairedSsoPeer>>,
	/// Every `durable_work_changed` report, in order.
	pub durable_work: Mutex<Vec<bool>>,
	/// Capability this host reports as refused by the OS, if any.
	pub os_refused: Option<v01::HostDevicePermissionRequest>,
	/// Configurable prompt outcome for grant, denial, and callback failure tests.
	pub remote_permission_result: Result<PermissionDecision, HostRejection>,
	pub remote_permission_reply: Mutex<
		Option<futures::channel::oneshot::Receiver<Result<PermissionDecision, HostRejection>>>,
	>,
	pub core_storage: Mutex<HashMap<Vec<u8>, Vec<u8>>>,
	/// Disclosure consent is distinct from boolean action confirmation.
	pub permission_confirmation_result: PermissionDecision,
	/// Counts prompts across the execution's separate connections.
	pub remote_permission_calls: std::sync::atomic::AtomicUsize,
	pub remote_permission_products: Mutex<Vec<(ProductId, ExecutableKind)>>,
	/// Counts device permission prompts.
	pub device_permission_calls: std::sync::atomic::AtomicUsize,
}

impl EventCallbacks {
	/// Same as [`Self::new`], reporting `capability` as refused by the OS.
	pub fn refusing(capability: v01::HostDevicePermissionRequest) -> Self {
		Self { os_refused: Some(capability), ..Self::new() }
	}

	/// Record that the core handed `callback` a declaration for `room_id`.
	fn declare(&self, callback: &str, room_id: &str) {
		self.chat_declared
			.lock()
			.expect("declared mutex poisoned")
			.push(format!("{callback} {room_id}"));
	}

	/// Whether the host serves the room changes, or answers `Unsupported`.
	fn serves_room_changes(&self) -> bool {
		!*self.chat_unserved.lock().expect("unserved mutex poisoned")
	}

	pub fn new() -> Self {
		Self {
			logs: Mutex::new(Vec::new()),
			events: Mutex::new(Vec::new()),
			chat_room_status: Mutex::new(truapi::latest::ChatRoomRegistrationStatus::New),
			chat_room_refusal: Mutex::new(None),
			chat_created_rooms: Mutex::new(Vec::new()),
			chat_bot_status: Mutex::new(v01::ChatBotRegistrationStatus::New),
			chat_registered_bots: Mutex::new(Vec::new()),
			chat_bot_rejection: Mutex::new(None),
			chat_post_rejection: Mutex::new(None),
			chat_room_footers: Mutex::new(Vec::new()),
			chat_list_rejection: Mutex::new(None),
			chat_declared: Mutex::new(Vec::new()),
			chat_room_configs: Mutex::new(HashMap::new()),
			chat_feed: Mutex::new(Vec::new()),
			chat_feed_answer: Mutex::new(Ok(crate::platform::ChatFeedOutcome::Applied)),
			chat_unserved: Mutex::new(false),
			chat_posted: Mutex::new(Vec::new()),
			theme: Mutex::new(v01::HostThemeSubscribeItem {
				name: v01::ThemeName::Default,
				variant: v01::ThemeVariant::Light,
			}),
			locale: Mutex::new(v01::HostLocaleSubscribeItem { language_tag: "en".to_string() }),
			preimages: Mutex::new(Vec::new()),
			preimage_lookups: std::sync::atomic::AtomicUsize::new(0),
			preimage_rejection: Mutex::new(None),
			auth_states: Mutex::new(Vec::new()),
			chain_id: Mutex::new(None),
			chain_ids: Mutex::new(HashMap::new()),
			on_chain_connect: Mutex::new(None),
			on_chain_send: Mutex::new(None),
			chain_connects: Mutex::new(Vec::new()),
			chain_sends: Mutex::new(Vec::new()),
			chain_send_rejection: Mutex::new(None),
			chain_closes: Mutex::new(Vec::new()),
			paired_devices: Mutex::new(Vec::new()),
			durable_work: Mutex::new(Vec::new()),
			os_refused: None,
			remote_permission_result: Ok(PermissionDecision::Deny),
			remote_permission_reply: Mutex::new(None),
			core_storage: Mutex::default(),
			permission_confirmation_result: PermissionDecision::Deny,
			remote_permission_calls: std::sync::atomic::AtomicUsize::new(0),
			device_permission_calls: std::sync::atomic::AtomicUsize::new(0),
			remote_permission_products: Mutex::new(Vec::new()),
			cover_requests: Mutex::new(Vec::new()),
			turn_requests: Mutex::new(Vec::new()),
		}
	}

	/// Whether this execution's card was asked to be covered, in order.
	pub fn cover_requests(&self) -> Vec<bool> {
		self.cover_requests.lock().expect("cover requests mutex poisoned").clone()
	}

	/// The sides this execution's card was asked to turn to, in order.
	pub fn turn_requests(&self) -> Vec<truapi::latest::PocketCardSide> {
		self.turn_requests.lock().expect("turn requests mutex poisoned").clone()
	}
}

#[async_trait::async_trait]
impl HostCallbacks for EventCallbacks {
	fn on_core_log(&self, marker: String, detail: String) {
		self.logs.lock().expect("logs mutex poisoned").push((marker, detail));
	}

	fn on_core_event(&self, marker: String, attributes: Vec<crate::logging::CoreAttribute>) {
		self.events.lock().expect("events mutex poisoned").push((marker, attributes));
	}
	fn worker_crashing(&self, _product_id: ProductId, _crashes: u32) {}

	fn device_paired(&self, device: PairedSsoPeer) {
		self.paired_devices.lock().expect("paired device mutex poisoned").push(device);
	}

	fn durable_work_changed(&self, pending: bool) {
		self.durable_work.lock().expect("durable work mutex poisoned").push(pending);
	}
	async fn current_installation(&self) -> Result<Vec<u8>, HostRejection> {
		Ok(vec![7; 32])
	}
	async fn encrypted_storage_read(
		&self,
		_key: Vec<u8>,
	) -> Result<Option<Vec<u8>>, HostRejection> {
		Ok(None)
	}
	async fn encrypted_storage_write(
		&self,
		_key: Vec<u8>,
		_value: Vec<u8>,
	) -> Result<(), HostRejection> {
		Ok(())
	}

	async fn encrypted_storage_delete(&self, _key: Vec<u8>) -> Result<(), HostRejection> {
		Ok(())
	}
	async fn navigate_to(&self, _url: String) -> Result<(), v01::HostNavigateToError> {
		Ok(())
	}
	async fn push_notification(
		&self,
		_request: truapi::latest::HostPushNotificationRequest,
	) -> Result<u32, HostRejection> {
		Ok(0)
	}
	fn cancel_notification(&self, _id: u32) -> Result<(), HostRejection> {
		Ok(())
	}
	async fn device_permission(
		&self,
		_product: ProductExecutionConfig,
		_request: v01::HostDevicePermissionRequest,
	) -> Result<PermissionDecision, HostRejection> {
		self.device_permission_calls.fetch_add(1, Ordering::SeqCst);
		Ok(PermissionDecision::Deny)
	}
	async fn device_permission_status(
		&self,
		request: v01::HostDevicePermissionRequest,
	) -> Result<DevicePermissionStatus, HostRejection> {
		Ok(if self.os_refused == Some(request) {
			DevicePermissionStatus::Denied
		} else {
			DevicePermissionStatus::NotApplicable
		})
	}
	async fn set_expanded_card_covered(
		&self,
		covered: bool,
	) -> Result<crate::platform::ExpandedCardCoverOutcome, HostRejection> {
		self.cover_requests.lock().expect("cover requests mutex poisoned").push(covered);
		Ok(crate::platform::ExpandedCardCoverOutcome::Applied)
	}
	async fn turn_expanded_card(
		&self,
		side: truapi::latest::PocketCardSide,
	) -> Result<crate::platform::ExpandedCardTurnOutcome, HostRejection> {
		self.turn_requests.lock().expect("turn requests mutex poisoned").push(side);
		Ok(crate::platform::ExpandedCardTurnOutcome::Applied)
	}
	async fn remote_permission(
		&self,
		product: ProductExecutionConfig,
		_request: v01::RemotePermission,
	) -> Result<PermissionDecision, HostRejection> {
		self.remote_permission_calls.fetch_add(1, Ordering::SeqCst);
		self.remote_permission_products
			.lock()
			.unwrap()
			.push((product.product_id, product.execution_kind));
		let reply = self.remote_permission_reply.lock().unwrap().take();
		match reply {
			Some(reply) => reply.await.unwrap(),
			None => self.remote_permission_result.clone(),
		}
	}
	fn auth_state_changed(&self, state: AuthState) {
		self.auth_states.lock().expect("auth state mutex poisoned").push(state);
	}
	async fn core_storage_read(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
		Ok(self.core_storage.lock().unwrap().get(&key).cloned())
	}
	async fn core_storage_write(&self, key: Vec<u8>, value: Vec<u8>) -> Result<(), HostRejection> {
		self.core_storage.lock().unwrap().insert(key, value);
		Ok(())
	}
	async fn core_storage_clear(&self, key: Vec<u8>) -> Result<(), HostRejection> {
		self.core_storage.lock().unwrap().remove(&key);
		Ok(())
	}
	fn chain_connect(&self, genesis_hash: Vec<u8>) -> Result<Option<u32>, HostRejection> {
		let connection_id = self.chain_ids.lock().unwrap().get(&genesis_hash).copied();
		self.chain_connects
			.lock()
			.expect("chain connects mutex poisoned")
			.push(genesis_hash);
		let on_connect = self.on_chain_connect.lock().unwrap().take();
		if let Some(on_connect) = on_connect {
			on_connect();
		}
		Ok(connection_id.or(*self.chain_id.lock().expect("chain id mutex poisoned")))
	}
	fn chain_send(&self, connection_id: u32, request: String) -> Result<(), HostRejection> {
		if let Some(reason) = self.chain_send_rejection.lock().unwrap().clone() {
			return Err(HostRejection::Rejected { reason });
		}
		if let Some(sent) = self.on_chain_send.lock().unwrap().as_ref() {
			drop(sent.send((connection_id, request.clone())));
		}
		self.chain_sends
			.lock()
			.expect("chain sends mutex poisoned")
			.push((connection_id, request));
		Ok(())
	}
	fn chain_close(&self, connection_id: u32) -> Result<(), HostRejection> {
		self.chain_closes
			.lock()
			.expect("chain closes mutex poisoned")
			.push(connection_id);
		Ok(())
	}
	async fn confirm_user_action(
		&self,
		_review: UserConfirmationReview,
	) -> Result<bool, HostRejection> {
		Ok(false)
	}
	async fn confirm_permission(
		&self,
		_review: UserConfirmationReview,
	) -> Result<PermissionDecision, HostRejection> {
		Ok(self.permission_confirmation_result)
	}
	async fn lookup_preimage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
		self.preimage_lookups.fetch_add(1, Ordering::SeqCst);
		if let Some(reason) = self
			.preimage_rejection
			.lock()
			.expect("preimage rejection mutex poisoned")
			.clone()
		{
			return Err(HostRejection::Rejected { reason });
		}
		Ok(self
			.preimages
			.lock()
			.expect("preimage map mutex poisoned")
			.iter()
			.find(|(stored_key, _)| stored_key == &key)
			.and_then(|(_, value)| value.clone()))
	}
	fn current_theme(&self) -> Result<v01::HostThemeSubscribeItem, HostRejection> {
		Ok(self.theme.lock().expect("theme mutex poisoned").clone())
	}
	fn current_locale(&self) -> Result<v01::HostLocaleSubscribeItem, HostRejection> {
		Ok(self.locale.lock().expect("locale mutex poisoned").clone())
	}
	async fn feature_supported(
		&self,
		_request: v01::HostFeatureSupportedRequest,
	) -> Result<bool, HostRejection> {
		Ok(false)
	}

	async fn transaction_extension_versions(
		&self,
	) -> Result<crate::platform::ExtensionVersionMap, HostRejection> {
		Ok(crate::platform::ExtensionVersionMap::default())
	}
	async fn local_storage_read(
		&self,
		_key: String,
	) -> Result<Option<Vec<u8>>, v01::HostLocalStorageReadError> {
		Ok(None)
	}
	async fn local_storage_write(
		&self,
		_key: String,
		_value: Vec<u8>,
	) -> Result<(), v01::HostLocalStorageReadError> {
		Ok(())
	}
	async fn local_storage_clear(
		&self,
		_key: String,
	) -> Result<(), v01::HostLocalStorageReadError> {
		Ok(())
	}
	async fn local_storage_keys(
		&self,
		_prefix: String,
	) -> Result<Vec<String>, v01::HostLocalStorageReadError> {
		Ok(Vec::new())
	}
	async fn clear_product_storage(
		&self,
		_product_id: ProductId,
	) -> Result<(), v01::HostLocalStorageReadError> {
		Ok(())
	}
}

#[async_trait::async_trait]
impl NativeChatCallbacks for EventCallbacks {
	async fn create_room(
		&self,
		room_id: String,
		name: String,
		icon: Option<truapi::latest::ImageSource>,
		config: truapi::latest::ChatRoomConfig,
	) -> Result<truapi::latest::ChatRoomRegistrationStatus, truapi::latest::HostChatCreateRoomError>
	{
		if let Some(refusal) =
			self.chat_room_refusal.lock().expect("room refusal mutex poisoned").clone()
		{
			return Err(refusal);
		}
		self.chat_room_configs
			.lock()
			.expect("room configs mutex poisoned")
			.insert(room_id.clone(), config);
		self.chat_created_rooms
			.lock()
			.expect("created rooms mutex poisoned")
			.push((room_id, name, icon));
		Ok(*self.chat_room_status.lock().expect("room status mutex poisoned"))
	}

	async fn register_bot(
		&self,
		bot_id: String,
		name: String,
		icon: String,
	) -> Result<v01::ChatBotRegistrationStatus, HostRejection> {
		if let Some(reason) =
			self.chat_bot_rejection.lock().expect("bot rejection mutex poisoned").clone()
		{
			return Err(HostRejection::Rejected { reason });
		}
		self.chat_registered_bots
			.lock()
			.expect("registered bots mutex poisoned")
			.push((bot_id, name, icon));
		Ok(*self.chat_bot_status.lock().expect("bot status mutex poisoned"))
	}

	async fn post_message(
		&self,
		room_id: String,
		content: v01::ChatMessageContent,
		alt: Option<String>,
	) -> Result<String, HostRejection> {
		if let Some(reason) =
			self.chat_post_rejection.lock().expect("post rejection mutex poisoned").clone()
		{
			return Err(HostRejection::Rejected { reason });
		}
		let mut posted = self.chat_posted.lock().expect("posted messages mutex poisoned");
		posted.push((room_id, content, alt));
		// Distinct per message: a correlation assertion must not pass on a
		// constant the host happens to return every time.
		Ok(format!("message-{}", posted.len()))
	}

	async fn set_room_footer(
		&self,
		room_id: String,
		footer: truapi::latest::ChatRoomFooter,
	) -> Result<(), HostRejection> {
		self.chat_room_footers
			.lock()
			.expect("room footers mutex poisoned")
			.push((room_id, footer));
		Ok(())
	}

	async fn list_rooms(&self) -> Result<Vec<v01::ChatRoom>, HostRejection> {
		if let Some(reason) =
			self.chat_list_rejection.lock().expect("list rejection mutex poisoned").clone()
		{
			return Err(HostRejection::Rejected { reason });
		}
		let mut room_ids: Vec<String> = self
			.chat_created_rooms
			.lock()
			.expect("created rooms mutex poisoned")
			.iter()
			.map(|(room_id, _, _)| room_id.clone())
			.collect();
		room_ids.sort();
		room_ids.dedup();
		Ok(room_ids
			.into_iter()
			.map(|room_id| v01::ChatRoom {
				room_id,
				participating_as: v01::ChatRoomParticipation::RoomHost,
			})
			.collect())
	}

	async fn room(&self, room_id: String) -> Result<crate::platform::ChatRoomState, HostRejection> {
		let rooms = self.list_rooms().await?;
		let Some(room) = rooms.into_iter().find(|room| room.room_id == room_id) else {
			return Ok(crate::platform::ChatRoomState::Unknown);
		};
		Ok(match room.participating_as {
			v01::ChatRoomParticipation::Bot => crate::platform::ChatRoomState::Bot,
			v01::ChatRoomParticipation::RoomHost => crate::platform::ChatRoomState::Hosted {
				config: self
					.chat_room_configs
					.lock()
					.expect("room configs mutex poisoned")
					.get(&room_id)
					.cloned()
					.unwrap_or_default(),
			},
		})
	}

	async fn set_room_metadata(
		&self,
		room_id: String,
		_metadata: truapi::latest::ChatRoomMetadata,
	) -> Result<crate::platform::ChatRoomChangeOutcome, HostRejection> {
		if !self.serves_room_changes() {
			return Ok(crate::platform::ChatRoomChangeOutcome::Unsupported);
		}
		self.declare("metadata", &room_id);
		Ok(crate::platform::ChatRoomChangeOutcome::Applied)
	}

	async fn set_room_preview(
		&self,
		room_id: String,
		_preview: truapi::latest::ChatRoomPreview,
	) -> Result<crate::platform::ChatRoomChangeOutcome, HostRejection> {
		if !self.serves_room_changes() {
			return Ok(crate::platform::ChatRoomChangeOutcome::Unsupported);
		}
		self.declare("preview", &room_id);
		Ok(crate::platform::ChatRoomChangeOutcome::Applied)
	}

	async fn delete_room(
		&self,
		room_id: String,
	) -> Result<crate::platform::ChatRoomChangeOutcome, HostRejection> {
		if !self.serves_room_changes() {
			return Ok(crate::platform::ChatRoomChangeOutcome::Unsupported);
		}
		self.declare("delete", &room_id);
		self.chat_created_rooms
			.lock()
			.expect("created rooms mutex poisoned")
			.retain(|(created, _, _)| *created != room_id);
		Ok(crate::platform::ChatRoomChangeOutcome::Applied)
	}

	async fn update_feed(
		&self,
		room_id: String,
		update: truapi::latest::ChatFeedUpdate,
		persist: bool,
	) -> Result<crate::platform::ChatFeedOutcome, HostRejection> {
		if !self.serves_room_changes() {
			return Ok(crate::platform::ChatFeedOutcome::Unsupported);
		}
		let answer = self.chat_feed_answer.lock().expect("feed answer mutex poisoned").clone();
		if matches!(answer, Ok(crate::platform::ChatFeedOutcome::Applied)) {
			self.chat_feed
				.lock()
				.expect("feed mutex poisoned")
				.push((room_id, update, persist));
		}
		answer
	}
}

pub fn event_platform() -> (Arc<EventCallbacks>, Arc<NativeEventBus>, CallbackPlatform) {
	let callbacks = Arc::new(EventCallbacks::new());
	let events = Arc::new(NativeEventBus::default());
	let platform = CallbackPlatform {
		callbacks: callbacks.clone(),
		events: events.clone(),
		storage_events: events.clone(),
	};
	(callbacks, events, platform)
}

#[test]
fn a_product_write_reaches_a_storage_subscription_on_the_same_key() {
	let (_callbacks, _events, platform) = event_platform();
	let key = "myapp.dot/progress".to_string();
	let mut subscription = platform.subscribe_storage(key.clone());

	assert_eq!(
		futures::executor::block_on(futures::StreamExt::next(&mut subscription)),
		Some(Ok(v01::HostLocalStorageChangeItem { value: None })),
		"a subscription opens on the key's current value"
	);

	futures::executor::block_on(ProductStorage::write(&platform, key, vec![1, 2, 3]))
		.expect("write");

	assert_eq!(
		futures::FutureExt::now_or_never(futures::StreamExt::next(&mut subscription)),
		Some(Some(Ok(v01::HostLocalStorageChangeItem { value: Some(vec![1, 2, 3]) }))),
		"a write the product made is a change its own subscribers must see"
	);
}

// A running product follows its keys; once its storage is cleared it must stop
// seeing the values the host just deleted, while a product whose id extends
// the cleared one keeps its own.
#[test]
fn clearing_a_product_reaches_its_storage_subscriptions_only() {
	let (_callbacks, _events, platform) = event_platform();
	let cleared = ProductId::for_test("myapp.dot");
	let other = ProductId::for_test("myapp.dotapp.dot");
	let progress =
		|product_id| ProductStorageKey::new(product_id, ProductStorageScope::Anonymous, "progress");
	let mut own = platform.subscribe_storage(progress(cleared.clone()).encode());
	let mut others = platform.subscribe_storage(progress(other).encode());
	for subscription in [&mut own, &mut others] {
		futures::executor::block_on(futures::StreamExt::next(subscription));
	}

	futures::executor::block_on(ProductStorage::clear_product(&platform, cleared))
		.expect("clear product");

	assert_eq!(
		futures::FutureExt::now_or_never(futures::StreamExt::next(&mut own)),
		Some(Some(Ok(v01::HostLocalStorageChangeItem { value: None })))
	);
	assert_eq!(futures::FutureExt::now_or_never(futures::StreamExt::next(&mut others)), None);
}

pub fn native_host_runtime_config() -> HostRuntimeConfig {
	HostRuntimeConfig {
		host_name: "Polkadot Web".to_string(),
		host_icon: Some("https://example.invalid/dotli.png".to_string()),
		host_version: None,
		platform_type: None,
		platform_version: None,
		// On `dot`, the TLD the tests' products are under, in a build that
		// allows it.
		stack: native_bundled_stack(
			&crate::test_support::test_descriptor("dot", [0xa2; 32], [0xbb; 32], [0xcc; 32]),
			serde_json::json!({ "allowed": true }),
		),
		// Every runtime opens its own database; the directory is left for the
		// OS to clean so the fixture can stay a plain value.
		database_directory: tempfile::tempdir().unwrap().keep().to_string_lossy().into_owned(),
		materials_enabled: false,
		local_session_secret: Some(vec![7; 32]),
		local_session_lite_username: Some("alice".to_string()),
		device_encryption_key: None,
		launch_services: None,
	}
}

/// The bundled copy [`crate::test_support::published_test_descriptor`] is a
/// later publication of: the same chains on `paseo`.
fn native_bundled_paseo_stack() -> crate::native::BundledStack {
	native_bundled_stack(
		&crate::test_support::test_descriptor("paseo", [0xa2; 32], [0xbb; 32], [0xcc; 32]),
		serde_json::json!({ "allowed": false }),
	)
}

/// `descriptor` signed, with a build config whose policy is
/// `reserved_values`, as a native host bundles them.
pub fn native_bundled_stack(
	descriptor: &serde_json::Value,
	reserved_values: serde_json::Value,
) -> crate::native::BundledStack {
	let (link, descriptor) = crate::test_support::sign_test_descriptor(descriptor);
	let config = crate::test_support::test_build_config(
		&link,
		reserved_values,
		&crate::stack::AppIds::default(),
	);
	crate::native::BundledStack { config, descriptor, imported: None }
}

/// A host runtime on `config` that reports to `callbacks` and starts no worker.
pub fn native_host_runtime(
	callbacks: Arc<dyn HostCallbacks>,
	config: HostRuntimeConfig,
) -> Arc<NativeTrUApiHostRuntime> {
	NativeTrUApiHostRuntime::with_runtime_config(callbacks, config, no_workers())
		.expect("host runtime config should be valid")
}

/// An App execution of `product_id` on `host`, with no Chat or game adapter.
pub fn open_app(
	host: &NativeTrUApiHostRuntime,
	callbacks: Arc<dyn HostCallbacks>,
	product_id: &str,
) -> Arc<NativeProductExecution> {
	let callbacks = ExecutionCallbacks { host: callbacks, chat: None, game: None };
	host.open_app_execution(ProductId::for_test(product_id), callbacks)
		.expect("open app execution")
}

/// A Widget execution of `product_id` on `host`, with no Chat or game adapter.
pub fn open_widget(
	host: &NativeTrUApiHostRuntime,
	callbacks: Arc<dyn HostCallbacks>,
	product_id: &str,
) -> Arc<NativeProductExecution> {
	let callbacks = ExecutionCallbacks { host: callbacks, chat: None, game: None };
	host.open_widget_execution(ProductId::for_test(product_id), callbacks)
		.expect("open widget execution")
}

pub fn native_product_execution(
	callbacks: Arc<dyn HostCallbacks>,
	product_id: &str,
) -> Arc<NativeProductExecution> {
	let mut config = native_host_runtime_config();
	config.local_session_secret = None;
	config.local_session_lite_username = None;
	let host = native_host_runtime(callbacks.clone(), config);
	open_app(&host, callbacks, product_id)
}

/// A deeplink that is not hex at all, and one that is hex but not a
/// proposal. The two render differently, so asserting on either alone
/// passes for a decoder that never saw the second kind.
pub const UNDECODABLE_DEEPLINKS: [(&str, &str); 2] = [
	("not-a-deeplink", "invalid pairing deeplink hex"),
	("polkadotapp://pair?handshake=ff", "invalid pairing handshake proposal"),
];

/// Reads the reason out of any refusal, so a test names the failure it
/// expected rather than the enum shape.
pub fn pairing_rejection(failure: NativePairingError) -> String {
	match failure {
		NativePairingError::UndecodableDeeplink { reason } |
		NativePairingError::Rejected { reason } => reason,
		NativePairingError::StackRefused { refusal } => refusal.to_string(),
	}
}

/// The peer a host must register a renewal target for before it answers,
/// and the name it prompts with. Without this entry point that account is
/// unreachable from a native host, the answer goes out with no allowance
/// behind it, and the prompt can only name the peer by its raw key.
#[test]
fn a_pairing_deeplink_yields_the_proposal_it_carries() {
	use crate::{
		PairingProposalMetadata,
		host_logic::sso::pairing::v2::{MetadataEntry, MetadataKey},
	};

	let peer =
		PairedSsoPeer { statement_account_id: [0x31; 32], encryption_public_key: [0x42; 32] };
	let deeplink = crate::test_support::proposal_deeplink(
		peer,
		vec![
			MetadataEntry(MetadataKey::HostName, "Polkadot Desktop Host".to_string()),
			MetadataEntry(MetadataKey::PlatformType, "macOS".to_string()),
			MetadataEntry(MetadataKey::Custom("seat".to_string()), "3".to_string()),
		],
	);

	assert_eq!(
		parse_pairing_deeplink(deeplink).expect("a well-formed deeplink decodes"),
		PairingProposal {
			peer,
			metadata: PairingProposalMetadata {
				host_name: Some("Polkadot Desktop Host".to_string()),
				platform_type: Some("macOS".to_string()),
				..PairingProposalMetadata::default()
			},
		}
	);

	for (deeplink, expected) in UNDECODABLE_DEEPLINKS {
		let reason = pairing_rejection(
			parse_pairing_deeplink(deeplink.to_string())
				.expect_err("an undecodable deeplink carries no peer"),
		);
		assert!(reason.contains(expected), "{deeplink} did not reach the core's decoder: {reason}");
	}
}

/// Both deeplink entry points have to reach the core's own decoder. One
/// wired to nothing would answer the same way for every input.
///
/// The variant is what a host branches on: an undecodable deeplink
/// announced nothing and tracked nothing, so reading it as an ordinary
/// refusal would have the host untrack a target it never tracked and
/// notify a peer that never heard from it.
#[test]
fn the_deeplink_entry_points_reject_what_they_cannot_decode() {
	let host = native_host_runtime_no_session();

	for (deeplink, expected) in UNDECODABLE_DEEPLINKS {
		let answered = futures::executor::block_on(host.establish_pairing(deeplink.to_string()))
			.expect_err("an undecodable deeplink cannot be answered");
		let announced = futures::executor::block_on(
			host.notify_pairing_allowance_allocation(deeplink.to_string()),
		)
		.err()
		.expect("an undecodable deeplink cannot be announced");

		for failure in [answered, announced] {
			std::assert_matches!(
				failure, NativePairingError::UndecodableDeeplink { .. },
				"{deeplink} was not reported as undecodable: {failure:?}"
			);
			let reason = pairing_rejection(failure);
			assert!(
				reason.contains(expected),
				"{deeplink} did not reach the core's decoder: {reason}"
			);
		}
	}
}

/// A deeplink whose handshake names each of `stack_ids` as its stack.
fn deeplink_naming(stack_ids: &[String]) -> String {
	use crate::host_logic::sso::pairing::{
		STACK_METADATA_KEY,
		v2::{MetadataEntry, MetadataKey},
	};

	let peer =
		PairedSsoPeer { statement_account_id: [0x31; 32], encryption_public_key: [0x42; 32] };
	let entries = stack_ids.iter().map(|stack_id| {
		MetadataEntry(MetadataKey::Custom(STACK_METADATA_KEY.to_owned()), stack_id.clone())
	});
	crate::test_support::proposal_deeplink(peer, entries.collect())
}

/// What a host on the native test runtime's stack hears for a pairing host
/// on another stack: this host's stack to open there, by name and link.
fn refused_for_the_test_stack() -> PairingStackRefusal {
	PairingStackRefusal::OtherStack {
		name: "Test".to_owned(),
		link: crate::test_support::test_stack_link(Some(&crate::test_support::TEST_STACK_SECRET)),
	}
}

/// Answering a pairing host on another stack pairs two hosts that read
/// different chains. The refusal is its own variant, so the host can tell the
/// person to switch the other device, and it comes before anything reaches
/// that device, so there is no notice owed.
#[test]
fn the_deeplink_entry_points_refuse_a_pairing_host_on_another_stack() {
	let host = native_host_runtime_no_session();
	let other = deeplink_naming(&[crate::test_support::test_stack_pointer(None).stack_id()]);

	let answered = futures::executor::block_on(host.establish_pairing(other.clone()))
		.expect_err("another stack is refused");
	let announced = futures::executor::block_on(host.notify_pairing_allowance_allocation(other))
		.err()
		.expect("another stack is refused");
	for failure in [answered, announced] {
		std::assert_matches!(
			failure,
			NativePairingError::StackRefused { refusal } if refusal == refused_for_the_test_stack()
		);
	}

	// The host's own stack passes the check and fails later, on the missing
	// session.
	let own =
		crate::test_support::test_stack_pointer(Some(&crate::test_support::TEST_STACK_SECRET));
	let answered =
		futures::executor::block_on(host.establish_pairing(deeplink_naming(&[own.stack_id()])))
			.expect_err("no session means no handshake to answer");
	std::assert_matches!(answered, NativePairingError::Rejected { .. });
}

/// A host checks the deeplink against the stack it opened before it prompts
/// the person or tracks the peer, so that check has to refuse what the
/// runtime refuses.
#[test]
fn a_bundled_stack_checks_a_pairing_deeplink_as_the_runtime_does() {
	let bundled = native_bundled_stack(
		&crate::test_support::test_descriptor("dot", [0xa2; 32], [0xbb; 32], [0xcc; 32]),
		serde_json::json!({ "allowed": true }),
	);
	let stack = Stack::open_bundled(bundled, None).unwrap();
	let own = stack.pointer().unwrap().stack_id();
	let other = crate::test_support::test_stack_pointer(None).stack_id();
	let check = |stack_ids: &[String]| stack.check_pairing_deeplink(deeplink_naming(stack_ids));

	check(&[]).expect("a handshake that names no stack pairs on any stack");
	check(&[own]).expect("both hosts run the same stack");
	std::assert_matches!(
		check(&[other]),
		Err(NativePairingError::StackRefused { refusal }) if refusal == refused_for_the_test_stack()
	);
	for (deeplink, _) in UNDECODABLE_DEEPLINKS {
		std::assert_matches!(
			stack.check_pairing_deeplink(deeplink.to_string()),
			Err(NativePairingError::UndecodableDeeplink { .. })
		);
	}
}

/// A deeplink that decodes and then fails is the opposite case: the peer
/// may have been reached and its renewal target tracked, so the host owes
/// both an undo. Sharing one variant with the undecodable case would leave
/// that difference readable only by matching on the reason string.
#[test]
fn a_decodable_deeplink_that_fails_is_not_reported_as_undecodable() {
	let host = native_host_runtime_no_session();
	let deeplink = crate::test_support::proposal_deeplink(
		PairedSsoPeer { statement_account_id: [0x31; 32], encryption_public_key: [0x42; 32] },
		Vec::new(),
	);

	let answered = futures::executor::block_on(host.establish_pairing(deeplink.clone()))
		.expect_err("no session means no handshake to answer");
	let announced = futures::executor::block_on(host.notify_pairing_allowance_allocation(deeplink))
		.err()
		.expect("no session means no notice to sign");

	for failure in [answered, announced] {
		std::assert_matches!(
			failure, NativePairingError::Rejected { .. },
			"a decodable deeplink was reported as undecodable: {failure:?}"
		);
		let reason = pairing_rejection(failure);
		assert!(
			reason.contains("no active local session"),
			"the core's session check did not reach the host: {reason}"
		);
	}
}

/// The two peer entry points have to reach the core's signing host. One
/// wired to nothing would answer without a session to answer from.
#[test]
fn the_peer_entry_points_need_the_core_signing_host() {
	let host = native_host_runtime_no_session();
	let peer =
		PairedSsoPeer { statement_account_id: [0x31; 32], encryption_public_key: [0x42; 32] };

	for failure in [
		pairing_rejection(
			futures::executor::block_on(host.resume_pairing(peer))
				.expect_err("no session means no pairing to serve"),
		),
		pairing_rejection(
			futures::executor::block_on(host.disconnect_paired_host(peer))
				.expect_err("no session means no disconnect to sign"),
		),
	] {
		assert!(
			failure.contains("no active local session"),
			"the core's session check did not reach the host: {failure}"
		);
	}
}

/// Without this a paired device stops at the core and the host never hears
/// of it, so no contact is told a new device joined.
#[test]
fn a_paired_device_reaches_the_host_callbacks() {
	let (callbacks, _events, platform) = event_platform();
	let device =
		PairedSsoPeer { statement_account_id: [0x31; 32], encryption_public_key: [0x42; 32] };

	crate::DevicePairingObserver::device_paired(&platform, device);

	assert_eq!(
		*callbacks.paired_devices.lock().expect("paired device mutex poisoned"),
		vec![device]
	);
}

#[derive(Default)]
struct RecordingGameCallbacks {
	calls: Mutex<Vec<Option<u64>>>,
}

const NOTIFIED_AND_ON_CALENDAR: truapi::latest::HostRemindNextGameResponse =
	truapi::latest::HostRemindNextGameResponse {
		alarm: truapi::latest::GameReminderPermission::NotAsked,
		notifications: truapi::latest::GameReminderPermission::Granted,
		calendar: truapi::latest::GameReminderPermission::Granted,
	};

#[async_trait::async_trait]
impl NativeGameCallbacks for RecordingGameCallbacks {
	async fn schedule_reminder(
		&self,
		starts_at: u64,
	) -> Result<truapi::latest::HostRemindNextGameResponse, HostRejection> {
		self.calls.lock().expect("game calls mutex poisoned").push(Some(starts_at));
		Ok(NOTIFIED_AND_ON_CALENDAR)
	}

	async fn cancel_reminder(&self) -> Result<(), HostRejection> {
		self.calls.lock().expect("game calls mutex poisoned").push(None);
		Ok(())
	}
}

/// The answer of the host is what the product reads about its prompts, so the
/// platform passes it on untouched.
#[test]
fn game_callbacks_receive_the_start_time_and_the_cancel() {
	let callbacks = Arc::new(RecordingGameCallbacks::default());
	let platform = GameCallbackPlatform { game: callbacks.clone() };
	let product = ProductContext::new(ProductId::for_test("dim2.dot"));

	let reply = futures::executor::block_on(async {
		let reply = crate::platform::GamePlatform::schedule_game_reminder(&platform, &product, 42)
			.await
			.expect("schedule succeeds");
		crate::platform::GamePlatform::cancel_game_reminder(&platform, &product)
			.await
			.expect("cancel succeeds");
		reply
	});

	assert_eq!(
		(reply, callbacks.calls.lock().expect("game calls mutex poisoned").clone()),
		(NOTIFIED_AND_ON_CALENDAR, vec![Some(42), None])
	);
}

/// A host hands over the device key it announced to contacts before the core
/// kept one. The core adopts it before the local session activates, so the
/// first `Connected` already names it and the host reads it back.
#[test]
fn a_handed_over_device_key_is_adopted_before_the_session_activates() {
	let callbacks = Arc::new(EventCallbacks::new());
	let config =
		HostRuntimeConfig { device_encryption_key: Some([9; 32]), ..native_host_runtime_config() };
	let host = native_host_runtime(callbacks.clone(), config);

	let first_connected_key = callbacks
		.auth_states
		.lock()
		.expect("auth state mutex poisoned")
		.iter()
		.find_map(|state| match state {
			AuthState::Connected(info) => Some(info.device_enc_public_key),
			_ => None,
		});
	let handed_over_public_key =
		crate::host_logic::x25519_seal::X25519PrivateKey::from([9; 32]).public_key().0;
	assert_eq!(
		(host.device_encryption_key().expect("device key should read"), first_connected_key),
		([9; 32], Some(Some(handed_over_public_key)))
	);
}

#[test]
fn publishing_chat_actions_requires_a_chat_adapter() {
	let (_host, _claim, attempt) =
		claimed_attempt(native_host_runtime_config(), "chat-product.dot");
	let _owner = attempt
		.open_execution(ExecutionCallbacks {
			host: Arc::new(EventCallbacks::new()),
			chat: None,
			game: None,
		})
		.expect("open worker execution");
	std::assert_matches!(
		worker_calls(&attempt).publish_chat_action(text_chat_action("worker")),
		Err(crate::ProductRuntimeError::Unsupported)
	);
}

#[test]
fn the_runtime_pins_humanity_on_the_network_of_the_stack_it_runs() {
	struct Recorder(Mutex<Vec<(String, String, bool)>>);
	impl super::NativePocketObserver for Recorder {
		fn on_cards(&self, cards: Vec<crate::pocket_cards::PocketEntry>) {
			*self.0.lock().unwrap() = cards
				.into_iter()
				.map(|card| (card.product_id.to_string(), card.card_id, card.privileged))
				.collect();
		}

		fn on_error(&self, reason: String) {
			panic!("the Pocket must read: {reason}");
		}
	}
	let mut config = native_host_runtime_config();
	config.stack = native_bundled_stack(
		&crate::test_support::test_descriptor("testnet", [0xa2; 32], [0xbb; 32], [0xcc; 32]),
		serde_json::json!({ "allowed": false }),
	);
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), config);
	let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));

	let _subscription = host.observe_pocket_cards(recorder.clone());

	crate::test_support::wait_until(
		|| !recorder.0.lock().unwrap().is_empty(),
		"the Pocket must list its pinned cards",
	);
	assert_eq!(
		*recorder.0.lock().unwrap(),
		vec![("peopl.testnet".to_string(), "humanity".to_string(), true)]
	);
}

#[test]
fn permission_authorization_request_mirror_round_trips() {
	let device_cases = [
		v01::HostDevicePermissionRequest::Notifications,
		v01::HostDevicePermissionRequest::Camera,
		v01::HostDevicePermissionRequest::Microphone,
		v01::HostDevicePermissionRequest::Bluetooth,
		v01::HostDevicePermissionRequest::NFC,
		v01::HostDevicePermissionRequest::Location,
		v01::HostDevicePermissionRequest::Clipboard,
		v01::HostDevicePermissionRequest::OpenUrl,
		v01::HostDevicePermissionRequest::Biometrics,
		v01::HostDevicePermissionRequest::Motion,
	];
	let remote_cases = [
		v01::RemotePermission::Remote { domains: vec!["a.dot".to_string(), "b.dot".to_string()] },
		v01::RemotePermission::WebRtc,
		v01::RemotePermission::ChainSubmit,
		v01::RemotePermission::PreimageSubmit,
		v01::RemotePermission::StatementSubmit,
	];

	let mut cases: Vec<PermissionAuthorizationRequest> = Vec::new();
	cases.extend(device_cases.into_iter().map(PermissionAuthorizationRequest::Device));
	cases.extend(remote_cases.into_iter().map(|permission| {
		PermissionAuthorizationRequest::Remote(v01::RemotePermissionRequest { permission })
	}));
	cases.push(PermissionAuthorizationRequest::IdentityDisclosure);
	cases.push(PermissionAuthorizationRequest::AccountAccess {
		target_product_id: ProductId::for_test("other.dot"),
	});

	for case in cases {
		let native = case.clone();
		assert_eq!(native, case);
	}
}

#[test]
fn native_auth_presenter_forwards_states_across_the_ffi_mirror() {
	let (callbacks, _events, platform) = event_platform();

	platform.auth_state_changed(crate::platform::AuthState::Pairing {
		deeplink: "polkadotapp://pair?handshake=00".to_string(),
	});
	platform.auth_state_changed(crate::platform::AuthState::Connected(Box::new(
		crate::platform::SessionUiInfo {
			public_key: [7; 32],
			identity_account_id: None,
			chat_public_key: None,
			peer_device_enc_public_key: None,
			peer_statement_account_id: None,
			device_statement_account_id: None,
			device_enc_public_key: None,
			lite_username: Some("alice".to_string()),
			full_username: None,
		},
	)));
	platform.auth_state_changed(crate::platform::AuthState::Disconnected);

	assert_eq!(
		callbacks.auth_states.lock().expect("auth state mutex poisoned").as_slice(),
		&[
			AuthState::Pairing { deeplink: "polkadotapp://pair?handshake=00".to_string() },
			AuthState::Connected(Box::new(crate::platform::SessionUiInfo {
				public_key: [7; 32],
				identity_account_id: None,
				chat_public_key: None,
				peer_device_enc_public_key: None,
				peer_statement_account_id: None,
				device_statement_account_id: None,
				device_enc_public_key: None,
				lite_username: Some("alice".to_string()),
				full_username: None,
			})),
			AuthState::Disconnected,
		]
	);
}

#[test]
fn native_locale_subscription_emits_current_then_notified_changes() {
	let (callbacks, events, platform) = event_platform();
	let mut stream = platform.subscribe_locale();
	let switched = v01::HostLocaleSubscribeItem { language_tag: "zh-Hans".to_string() };

	let first = futures::executor::block_on(stream.next()).unwrap();
	*callbacks.locale.lock().expect("locale mutex poisoned") = switched.clone();
	events.notify_locale_changed(switched.clone());
	let second = futures::executor::block_on(stream.next()).unwrap();

	assert_eq!(first.unwrap(), v01::HostLocaleSubscribeItem { language_tag: "en".to_string() });
	assert_eq!(second.unwrap(), switched);
}

#[test]
fn native_theme_subscription_emits_current_then_notified_changes() {
	let (callbacks, events, platform) = event_platform();
	let mut stream = platform.subscribe_theme();
	let named = v01::HostThemeSubscribeItem {
		name: v01::ThemeName::Custom("midnight".to_string()),
		variant: v01::ThemeVariant::Dark,
	};

	let first = futures::executor::block_on(stream.next()).unwrap();
	*callbacks.theme.lock().expect("theme mutex poisoned") = named.clone();
	events.notify_theme_changed(named.clone());
	let second = futures::executor::block_on(stream.next()).unwrap();

	assert_eq!(
		first.unwrap(),
		v01::HostThemeSubscribeItem {
			name: v01::ThemeName::Default,
			variant: v01::ThemeVariant::Light,
		}
	);
	assert_eq!(second.unwrap(), named);
}

#[test]
fn native_preimage_subscription_emits_current_then_notified_value() {
	let (callbacks, events, platform) = event_platform();
	let key = [7; 32];
	callbacks
		.preimages
		.lock()
		.expect("preimage map mutex poisoned")
		.push((key.to_vec(), Some(vec![1, 2, 3])));
	let mut stream = platform.lookup_preimage(key);

	let first = futures::executor::block_on(stream.next()).unwrap();
	events.notify_preimage_changed(&key, Some(vec![4, 5, 6]));
	let second = futures::executor::block_on(stream.next()).unwrap();

	assert_eq!(first.unwrap(), Some(vec![1, 2, 3]));
	assert_eq!(second.unwrap(), Some(vec![4, 5, 6]));
}

/// Long enough for several retries at the test pause lengths.
const PREIMAGE_QUIET_WINDOW: std::time::Duration = std::time::Duration::from_millis(50);

/// The stream's next item, or `None` when it yields nothing within `wait`.
fn next_preimage_within(
	stream: &mut BoxStream<'static, Result<Option<Vec<u8>>, v01::GenericError>>,
	wait: std::time::Duration,
) -> Option<Result<Option<Vec<u8>>, v01::GenericError>> {
	futures::executor::block_on(async {
		match futures::future::select(stream.next(), futures_timer::Delay::new(wait)).await {
			futures::future::Either::Left((item, _)) => {
				Some(item.expect("the preimage stream ended"))
			},
			futures::future::Either::Right(_) => None,
		}
	})
}

/// Set the value the host returns for `key`.
fn host_preimage(callbacks: &EventCallbacks, key: &[u8], value: Option<Vec<u8>>) {
	*callbacks.preimages.lock().expect("preimage map mutex poisoned") = vec![(key.to_vec(), value)];
}

/// A lookup whose first fetch failed still gets the value once the host has
/// it, and the retries stop there.
#[test]
fn native_preimage_subscription_delivers_a_value_the_host_finds_after_a_miss() {
	let (callbacks, _events, platform) = event_platform();
	let value = vec![1, 2, 3];
	let key = preimage_key(&value);
	let mut stream = platform.lookup_preimage(key);

	let first = futures::executor::block_on(stream.next()).unwrap();
	host_preimage(&callbacks, &key, Some(value.clone()));
	let found = next_preimage_within(&mut stream, std::time::Duration::from_secs(5));
	let lookups_until_found = callbacks.preimage_lookups.load(Ordering::SeqCst);
	let after_found = next_preimage_within(&mut stream, PREIMAGE_QUIET_WINDOW);

	assert_eq!((first, found, after_found), (Ok(None), Some(Ok(Some(value))), None));
	assert_eq!(
		callbacks.preimage_lookups.load(Ordering::SeqCst),
		lookups_until_found,
		"the lookup kept asking after it had the value"
	);
}

/// The runtime treats bytes that do not hash to the key as a miss, so they
/// must not stop the retries.
#[test]
fn native_preimage_subscription_keeps_asking_while_the_host_returns_other_bytes() {
	let (callbacks, _events, platform) = event_platform();
	let value = vec![1, 2, 3];
	let key = preimage_key(&value);
	host_preimage(&callbacks, &key, Some(vec![9, 9, 9]));
	let mut stream = platform.lookup_preimage(key);

	let first = futures::executor::block_on(stream.next()).unwrap();
	let while_wrong = next_preimage_within(&mut stream, PREIMAGE_QUIET_WINDOW);
	host_preimage(&callbacks, &key, Some(value.clone()));
	let found = next_preimage_within(&mut stream, std::time::Duration::from_secs(5));

	assert_eq!((first, while_wrong, found), (Ok(Some(vec![9, 9, 9])), None, Some(Ok(Some(value)))));
}

/// A host error during a retry reaches the product and stops the retries,
/// as an error on the first lookup does.
#[test]
fn native_preimage_subscription_delivers_a_rejection_during_retries_and_stops_asking() {
	let (callbacks, _events, platform) = event_platform();
	let mut stream = platform.lookup_preimage(preimage_key(&[1, 2, 3]));

	let first = futures::executor::block_on(stream.next()).unwrap();
	*callbacks.preimage_rejection.lock().expect("preimage rejection mutex poisoned") =
		Some("key refused".to_string());
	let rejected = next_preimage_within(&mut stream, std::time::Duration::from_secs(5));
	let lookups_until_rejected = callbacks.preimage_lookups.load(Ordering::SeqCst);
	let after_rejection = next_preimage_within(&mut stream, PREIMAGE_QUIET_WINDOW);

	assert_eq!(
		(first, rejected, after_rejection),
		(Ok(None), Some(Err(v01::GenericError { reason: "key refused".to_string() })), None)
	);
	assert_eq!(callbacks.preimage_lookups.load(Ordering::SeqCst), lookups_until_rejected);
}

/// A hit is not retried. Each retry is another gateway request.
#[test]
fn native_preimage_subscription_does_not_ask_again_after_a_hit() {
	let (callbacks, _events, platform) = event_platform();
	let value = vec![1, 2, 3];
	let key = preimage_key(&value);
	host_preimage(&callbacks, &key, Some(value.clone()));
	let mut stream = platform.lookup_preimage(key);

	let first = futures::executor::block_on(stream.next()).unwrap();
	let later = next_preimage_within(&mut stream, PREIMAGE_QUIET_WINDOW);

	assert_eq!((first, later), (Ok(Some(value)), None));
	assert_eq!(callbacks.preimage_lookups.load(Ordering::SeqCst), 1);
}

/// An execution whose host answers preimage lookups from the returned
/// callbacks, and the bridge URL a product dials.
fn preimage_bridge() -> (Arc<EventCallbacks>, Arc<NativeProductExecution>, String) {
	let callbacks = Arc::new(EventCallbacks::new());
	let execution = native_product_execution(callbacks.clone(), "lookup.dot");
	let endpoint = execution.start_ws_bridge(0).expect("start bridge");
	let url = format!("ws://127.0.0.1:{}/?t={}", endpoint.port, endpoint.token);
	(callbacks, execution, url)
}

/// A `preimage_lookup_subscribe` frame a product sends as `request_id`.
fn preimage_lookup_frame(
	request_id: &str,
	message_type: u8,
	value: Vec<u8>,
) -> tokio_tungstenite::tungstenite::Message {
	use crate::frame::{Payload, ProtocolMessage, subscription_ids};

	let ids = subscription_ids("preimage_lookup_subscribe").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: request_id.into(),
		payload: Payload { trait_id: ids.trait_id, method_id: ids.method_id, message_type, value },
	};
	tokio_tungstenite::tungstenite::Message::Binary(frame.encode())
}

/// Start the lookup of `key` as `request_id`.
fn start_preimage_lookup(request_id: &str, key: &[u8]) -> tokio_tungstenite::tungstenite::Message {
	let request = truapi::versioned::preimage::RemotePreimageLookupSubscribeRequest::V1(
		v01::RemotePreimageLookupSubscribeRequest { key: key.to_vec() },
	);
	preimage_lookup_frame(request_id, crate::frame::MESSAGE_TYPE_START, request.encode())
}

/// Stop the lookup open as `request_id`.
fn stop_preimage_lookup(request_id: &str) -> tokio_tungstenite::tungstenite::Message {
	preimage_lookup_frame(request_id, crate::frame::MESSAGE_TYPE_STOP, Vec::new())
}

/// The next answer to lookup `request_id`, or `None` if none arrives within
/// `wait`.
async fn next_preimage_answer<S>(
	ws: &mut S,
	request_id: &str,
	wait: std::time::Duration,
) -> Option<Option<Vec<u8>>>
where
	S: futures::Stream<
			Item = Result<
				tokio_tungstenite::tungstenite::Message,
				tokio_tungstenite::tungstenite::Error,
			>,
		> + Unpin,
{
	use parity_scale_codec::Decode;
	use tokio_tungstenite::tungstenite::Message as WsMessage;
	use truapi::versioned::preimage::RemotePreimageLookupSubscribeItem;

	use crate::frame::{MESSAGE_TYPE_RECEIVE, ProtocolMessage};

	let answer = async {
		loop {
			match ws.next().await {
				Some(Ok(WsMessage::Binary(bytes))) => {
					let frame = ProtocolMessage::decode(&mut &bytes[..]).expect("decode frame");
					if frame.request_id != request_id {
						continue;
					}
					assert_eq!(frame.payload.message_type, MESSAGE_TYPE_RECEIVE);
					let RemotePreimageLookupSubscribeItem::V1(item) =
						RemotePreimageLookupSubscribeItem::decode(&mut &frame.payload.value[..])
							.expect("decode lookup item");
					return item.value;
				},
				Some(Ok(_)) => {},
				Some(Err(error)) => panic!("bridge error: {error}"),
				None => panic!("bridge closed"),
			}
		}
	};
	tokio::time::timeout(wait, answer).await.ok()
}

/// Host lookups counted once in-flight work settles, then again after
/// [`PREIMAGE_QUIET_WINDOW`]. Equal counts mean nothing is still retrying.
async fn preimage_lookups_settled(callbacks: &EventCallbacks) -> (usize, usize) {
	tokio::time::sleep(std::time::Duration::from_millis(20)).await;
	let settled = callbacks.preimage_lookups.load(Ordering::SeqCst);
	tokio::time::sleep(PREIMAGE_QUIET_WINDOW).await;
	(settled, callbacks.preimage_lookups.load(Ordering::SeqCst))
}

/// A runtime for the product's side of the bridge.
fn bridge_test_runtime() -> tokio::runtime::Runtime {
	tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("test runtime")
}

/// The bug's path over the bridge: a lookup whose first fetch failed gets the
/// value once the host has it, and bytes that do not hash to the key never
/// reach the product.
#[test]
fn a_product_gets_a_preimage_the_host_finds_after_a_miss() {
	use futures::SinkExt;

	let (callbacks, _execution, url) = preimage_bridge();
	let value = vec![1, 2, 3];
	let key = preimage_key(&value);

	let answers = bridge_test_runtime().block_on(async {
		let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("dial");
		ws.send(start_preimage_lookup("lookup", &key)).await.expect("start lookup");
		let first =
			next_preimage_answer(&mut ws, "lookup", std::time::Duration::from_secs(5)).await;
		host_preimage(&callbacks, &key, Some(vec![9, 9, 9]));
		let while_wrong = next_preimage_answer(&mut ws, "lookup", PREIMAGE_QUIET_WINDOW).await;
		host_preimage(&callbacks, &key, Some(value.clone()));
		let found =
			next_preimage_answer(&mut ws, "lookup", std::time::Duration::from_secs(5)).await;
		(first, while_wrong, found)
	});

	assert_eq!(answers, (Some(None), None, Some(Some(value))));
}

/// A product that unsubscribes stops the retries, so a lookup it gave up on
/// does not keep calling the host.
#[test]
fn a_stopped_preimage_lookup_stops_asking_the_host() {
	use futures::SinkExt;

	let (callbacks, _execution, url) = preimage_bridge();

	let (first, (settled, later)) = bridge_test_runtime().block_on(async {
		let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("dial");
		ws.send(start_preimage_lookup("lookup", &preimage_key(&[1, 2, 3])))
			.await
			.expect("start lookup");
		let first =
			next_preimage_answer(&mut ws, "lookup", std::time::Duration::from_secs(5)).await;
		ws.send(stop_preimage_lookup("lookup")).await.expect("stop lookup");
		(first, preimage_lookups_settled(&callbacks).await)
	});

	assert_eq!(first, Some(None));
	assert_eq!(later, settled, "the host was asked again after the product stopped the lookup");
}

/// A product whose connection closes, for example on a page reload, stops
/// the retries too.
#[test]
fn a_closed_connection_stops_its_preimage_lookups() {
	use futures::SinkExt;

	let (callbacks, _execution, url) = preimage_bridge();

	let (first, (settled, later)) = bridge_test_runtime().block_on(async {
		let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("dial");
		ws.send(start_preimage_lookup("lookup", &preimage_key(&[1, 2, 3])))
			.await
			.expect("start lookup");
		let first =
			next_preimage_answer(&mut ws, "lookup", std::time::Duration::from_secs(5)).await;
		drop(ws);
		(first, preimage_lookups_settled(&callbacks).await)
	});

	assert_eq!(first, Some(None));
	assert_eq!(later, settled, "the host was asked again after the connection closed");
}

/// Preimage keys are 32-byte blake2b-256 digests, so the runtime answers a
/// key of any other length with a miss and never asks the host.
#[test]
fn a_key_that_is_not_32_bytes_is_a_miss_without_asking_the_host() {
	use futures::SinkExt;

	let (callbacks, _execution, url) = preimage_bridge();

	let answers = bridge_test_runtime().block_on(async {
		let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("dial");
		ws.send(start_preimage_lookup("lookup", &[7; 20])).await.expect("start lookup");
		let first =
			next_preimage_answer(&mut ws, "lookup", std::time::Duration::from_secs(5)).await;
		let later = next_preimage_answer(&mut ws, "lookup", PREIMAGE_QUIET_WINDOW).await;
		(first, later)
	});

	assert_eq!(answers, (Some(None), None));
	assert_eq!(callbacks.preimage_lookups.load(Ordering::SeqCst), 0);
}

#[test]
fn native_chat_room_subscription_emits_current_then_notified_replacement() {
	use crate::runtime::worker_manager::WorkerChatRooms;

	let (callbacks, events, _platform) = event_platform();
	let platform = ChatCallbackPlatform { chat: callbacks, events: events.clone() };
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	let mut stream = crate::platform::ChatPlatform::subscribe_chat_rooms(&platform, &product);

	let first = ready_rooms(stream.as_mut(), "initial room list");
	events.notify_rooms_changed(vec![v01::ChatRoom {
		room_id: "support".to_string(),
		participating_as: v01::ChatRoomParticipation::Bot,
	}]);
	let second = futures::executor::block_on(stream.next())
		.unwrap()
		.expect("replacement room list");

	assert!(first.rooms.is_empty());
	assert_eq!(second.rooms.len(), 1);
	assert_eq!(second.rooms[0].room_id, "support");
	assert_eq!(second.rooms[0].participating_as, v01::ChatRoomParticipation::Bot);
}

/// What a room-list subscription yields: a replacement, or the host's
/// failure to produce one.
pub type RoomListItem = Result<v01::HostChatListSubscribeItem, v01::GenericError>;

/// Reads a room list the subscription has already emitted.
///
/// Polled without blocking on purpose: both the eager snapshot and a
/// notified replacement are sent before this runs, so a subscription that
/// stopped emitting one fails here rather than parking on a live sender
/// and timing the job out.
pub fn ready_rooms(
	mut rooms: core::pin::Pin<&mut (dyn futures::Stream<Item = RoomListItem> + Send)>,
	what: &str,
) -> v01::HostChatListSubscribeItem {
	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	match rooms.as_mut().poll_next(&mut cx) {
		core::task::Poll::Ready(Some(Ok(item))) => item,
		other => panic!("{what} must be ready, got {other:?}"),
	}
}

#[test]
fn native_chat_adapter_forwards_every_message_variant() {
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	let reaction =
		v01::ChatReaction { message_id: "message-1".to_string(), emoji: "\u{1f3b2}".to_string() };
	// Every variant the protocol advertises reaches the host, so a product
	// can post the `Actions` that `action_subscribe` later reports back.
	// An added variant stops `validate_chat_message_content` compiling,
	// which is what forces this list to be revisited.
	let variants = [
		v01::ChatMessageContent::Text { text: "hello".to_string() },
		v01::ChatMessageContent::RichText(v01::ChatRichText { text: None, media: Vec::new() }),
		v01::ChatMessageContent::Actions(v01::ChatActions {
			text: None,
			actions: Vec::new(),
			layout: v01::ChatActionLayout::Column,
		}),
		v01::ChatMessageContent::File(v01::ChatFile {
			url: "https://example.invalid/f".to_string(),
			file_name: "f".to_string(),
			mime_type: "text/plain".to_string(),
			size_bytes: 1,
			text: None,
		}),
		v01::ChatMessageContent::Reaction(reaction.clone()),
		v01::ChatMessageContent::ReactionRemoved(reaction),
		v01::ChatMessageContent::Custom(v01::ChatCustomMessage {
			message_type: "vote".to_string(),
			payload: vec![1, 2],
		}),
	];

	for payload in &variants {
		futures::executor::block_on(crate::platform::ChatPlatform::post_chat_message(
			&platform,
			&product,
			truapi::latest::HostChatPostMessageRequest {
				room_id: "support".to_string(),
				alt: None,
				payload: payload.clone(),
			},
		))
		.unwrap_or_else(|error| panic!("{payload:?} must reach the host: {error:?}"));
	}

	let posted = callbacks.chat_posted.lock().expect("posted messages mutex poisoned").clone();
	// Asserts the room alongside the content: routing the room correctly
	// for `Text` while misrouting the rest must not pass.
	assert_eq!(
		posted,
		variants
			.iter()
			.map(|content| ("support".to_string(), content.clone(), None))
			.collect::<Vec<_>>()
	);
}

#[test]
fn native_chat_adapter_forwards_the_alt_of_a_message() {
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	let card = v01::ChatMessageContent::Custom(v01::ChatCustomMessage {
		message_type: "results".to_string(),
		payload: vec![1],
	});

	futures::executor::block_on(crate::platform::ChatPlatform::post_chat_message(
		&platform,
		&product,
		truapi::latest::HostChatPostMessageRequest {
			room_id: "support".to_string(),
			payload: card.clone(),
			alt: Some("Week 12 results".to_string()),
		},
	))
	.expect("a card with an alt reaches the host");

	assert_eq!(
		callbacks.chat_posted.lock().expect("posted messages mutex poisoned").as_slice(),
		&[("support".to_string(), card, Some("Week 12 results".to_string()),)]
	);
}

#[test]
fn a_posted_action_set_round_trips_to_the_product_that_posted_it() {
	// The loop the widened variant set exists to enable: a product posts
	// `Actions`, a user triggers one, and the product reads the trigger
	// back. The halves travel different paths -- `post_message` through the
	// chat adapter, `ActionTriggered` through the connection -- so this
	// covers what the core owns: that an `Actions` set reaches the host,
	// and that the trigger naming the returned id arrives unaltered.
	// Reusing that id is the host's half of the contract, documented on
	// `NativeChatCallbacks::post_message` and not enforceable here.
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	let connection = crate::runtime::ActionChannel::chat();

	let posted = futures::executor::block_on(crate::platform::ChatPlatform::post_chat_message(
		&platform,
		&product,
		truapi::latest::HostChatPostMessageRequest {
			room_id: "support".to_string(),
			alt: None,
			payload: v01::ChatMessageContent::Actions(v01::ChatActions {
				text: Some("pick one".to_string()),
				actions: vec![v01::ChatAction {
					action_id: "approve".to_string(),
					title: "Approve".to_string(),
				}],
				layout: v01::ChatActionLayout::Column,
			}),
		},
	))
	.expect("an action set must reach the host");

	let mut actions = connection.subscribe::<truapi::latest::GenericError>(1);
	connection
		.publish(v01::HostChatActionSubscribeItem {
			room_id: "support".to_string(),
			peer: "alice".to_string(),
			payload: v01::ChatActionPayload::ActionTriggered(v01::ActionTrigger {
				message_id: posted.message_id.clone(),
				action_id: "approve".to_string(),
				payload: None,
			}),
		})
		.expect("a trigger on a live subscription must be delivered");

	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	let delivered = match actions.poll_next_unpin(&mut cx) {
		core::task::Poll::Ready(Some(Ok(item))) => item,
		other => panic!("a published trigger must be ready, got {other:?}"),
	};
	let v01::ChatActionPayload::ActionTriggered(trigger) = delivered.payload else {
		panic!("expected an ActionTriggered payload, got {:?}", delivered.payload);
	};

	// The action set really reached the host, in the room it named.
	assert_eq!(callbacks.chat_posted.lock().expect("posted messages mutex poisoned").len(), 1);
	// The id the product must match on to find the message it posted.
	assert_eq!(trigger.message_id, posted.message_id);
	assert_eq!(trigger.action_id, "approve");
}

#[test]
fn native_chat_adapter_surfaces_a_message_rejection() {
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	*callbacks.chat_post_rejection.lock().expect("post rejection mutex poisoned") =
		Some("cannot render a file card".to_string());

	let error = futures::executor::block_on(crate::platform::ChatPlatform::post_chat_message(
		&platform,
		&product,
		truapi::latest::HostChatPostMessageRequest {
			room_id: "support".to_string(),
			alt: None,
			payload: v01::ChatMessageContent::File(v01::ChatFile {
				url: "https://example.invalid/f".to_string(),
				file_name: "f".to_string(),
				mime_type: "text/plain".to_string(),
				size_bytes: 1,
				text: None,
			}),
		},
	))
	.expect_err("a host rejection must not be reported as a stored message");

	// Declining a variant is how a host that cannot render one opts out,
	// so a swallowed rejection would hand the product a message id for
	// something that was never persisted.
	assert_eq!(
		error,
		v01::HostChatPostMessageError::Unknown { reason: "cannot render a file card".to_string() }
	);
	assert!(callbacks.chat_posted.lock().expect("posted messages mutex poisoned").is_empty());
}

#[test]
fn native_chat_adapter_surfaces_a_bot_registration_rejection() {
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	*callbacks.chat_bot_rejection.lock().expect("bot rejection mutex poisoned") =
		Some("keychain locked".to_string());

	let error = futures::executor::block_on(crate::platform::ChatPlatform::register_chat_bot(
		&platform,
		&product,
		v01::HostChatRegisterBotRequest {
			bot_id: "flipper".to_string(),
			name: "Flipper".to_string(),
			icon: String::new(),
		},
	))
	.expect_err("a host rejection must not be reported as a successful registration");

	// A swallowed rejection would reach the product as `New` for a bot
	// that does not exist.
	assert_eq!(
		error,
		v01::HostChatRegisterBotError::Unknown { reason: "keychain locked".to_string() }
	);
	assert!(
		callbacks
			.chat_registered_bots
			.lock()
			.expect("registered bots mutex poisoned")
			.is_empty()
	);
}

#[test]
fn native_chat_adapter_preserves_bot_status_and_leaves_rooms_alone() {
	use crate::runtime::worker_manager::WorkerChatRooms;

	let callbacks = Arc::new(EventCallbacks::new());
	let events = Arc::new(NativeEventBus::default());
	let platform = ChatCallbackPlatform { chat: callbacks.clone(), events: events.clone() };
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	let request = v01::HostChatRegisterBotRequest {
		bot_id: "flipper".to_string(),
		name: "Flipper".to_string(),
		icon: String::new(),
	};

	let mut rooms = crate::platform::ChatPlatform::subscribe_chat_rooms(&platform, &product);
	assert!(ready_rooms(rooms.as_mut(), "initial room list").rooms.is_empty());

	let registered = futures::executor::block_on(crate::platform::ChatPlatform::register_chat_bot(
		&platform,
		&product,
		request.clone(),
	))
	.unwrap();

	*callbacks.chat_bot_status.lock().expect("bot status mutex poisoned") =
		v01::ChatBotRegistrationStatus::Exists;
	let existing = futures::executor::block_on(crate::platform::ChatPlatform::register_chat_bot(
		&platform, &product, request,
	))
	.unwrap();

	assert_eq!(registered.status, v01::ChatBotRegistrationStatus::New);
	assert_eq!(existing.status, v01::ChatBotRegistrationStatus::Exists);
	assert_eq!(
		callbacks
			.chat_registered_bots
			.lock()
			.expect("registered bots mutex poisoned")
			.as_slice(),
		&[
			("flipper".to_string(), "Flipper".to_string(), String::new()),
			("flipper".to_string(), "Flipper".to_string(), String::new()),
		]
	);

	// Registering a bot is not a room change. Polled without blocking so an
	// unexpected replacement fails instead of parking on a live sender.
	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	std::assert_matches!(rooms.as_mut().poll_next(&mut cx), core::task::Poll::Pending);

	// Still live for genuine room changes.
	events.notify_rooms_changed(vec![v01::ChatRoom {
		room_id: "support".to_string(),
		participating_as: v01::ChatRoomParticipation::Bot,
	}]);
	assert_eq!(ready_rooms(rooms.as_mut(), "a genuine room change").rooms.len(), 1);
}

#[test]
fn native_chat_adapter_preserves_room_status_and_message_room() {
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);
	let request = truapi::latest::HostChatCreateRoomRequest {
		room_id_source: "support".to_string(),
		name: "Support".to_string(),
		icon: None,
		config: Default::default(),
	};
	let mut rooms = crate::platform::ChatPlatform::subscribe_chat_rooms(&platform, &product);
	assert!(ready_rooms(rooms.as_mut(), "initial room list").rooms.is_empty());

	let created = futures::executor::block_on(crate::platform::ChatPlatform::create_chat_room(
		&platform,
		&product,
		"support".to_string(),
		request.clone(),
	))
	.unwrap();
	let updated_rooms = ready_rooms(rooms.as_mut(), "the created room replacement");
	*callbacks.chat_room_status.lock().expect("room status mutex poisoned") =
		truapi::latest::ChatRoomRegistrationStatus::Exists;
	let existing = futures::executor::block_on(crate::platform::ChatPlatform::create_chat_room(
		&platform,
		&product,
		"support".to_string(),
		request,
	))
	.unwrap();
	let posted = futures::executor::block_on(crate::platform::ChatPlatform::post_chat_message(
		&platform,
		&product,
		truapi::latest::HostChatPostMessageRequest {
			room_id: "second-room".to_string(),
			alt: None,
			payload: v01::ChatMessageContent::Text { text: "Echo: hello".to_string() },
		},
	))
	.unwrap();

	assert_eq!(created, truapi::latest::ChatRoomRegistrationStatus::New);
	assert_eq!(updated_rooms.rooms.len(), 1);
	assert_eq!(updated_rooms.rooms[0].room_id, "support");
	assert_eq!(existing, truapi::latest::ChatRoomRegistrationStatus::Exists);
	assert_eq!(posted.message_id, "message-1");
	assert_eq!(
		callbacks
			.chat_created_rooms
			.lock()
			.expect("created rooms mutex poisoned")
			.as_slice(),
		&[
			("support".to_string(), "Support".to_string(), None),
			("support".to_string(), "Support".to_string(), None),
		]
	);
	assert_eq!(
		callbacks.chat_posted.lock().expect("posted messages mutex poisoned").as_slice(),
		&[(
			"second-room".to_string(),
			v01::ChatMessageContent::Text { text: "Echo: hello".to_string() },
			None,
		)]
	);
}

fn chat_adapter() -> (Arc<EventCallbacks>, ChatCallbackPlatform, ProductContext) {
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product = ProductContext::new_with_execution(
		ProductId::for_test("chat.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	(callbacks, platform, product)
}

fn room_request(room_id_source: &str) -> truapi::latest::HostChatCreateRoomRequest {
	truapi::latest::HostChatCreateRoomRequest {
		room_id_source: room_id_source.to_string(),
		name: "Support".to_string(),
		icon: None,
		config: Default::default(),
	}
}

fn room_metadata() -> truapi::latest::ChatRoomMetadata {
	truapi::latest::ChatRoomMetadata {
		name: "Support".to_string(),
		description: None,
		icon: truapi::latest::ChatIconChange::Keep,
		placeholder: None,
	}
}

fn room_config() -> truapi::latest::ChatRoomConfig {
	truapi::latest::ChatRoomConfig { product_source: true, ..Default::default() }
}

fn room_preview() -> truapi::latest::ChatRoomPreview {
	truapi::latest::ChatRoomPreview {
		timestamp: Some(5),
		badge: None,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: false,
		activity: None,
	}
}

// The core reads a room before it deletes the room. If the host cannot read
// it, the core must get an error, not a room that does not exist.
#[test]
fn native_chat_adapter_surfaces_a_room_rejection() {
	let (callbacks, platform, product) = chat_adapter();
	*callbacks.chat_list_rejection.lock().expect("list rejection mutex poisoned") =
		Some("store locked".to_string());

	assert_eq!(
		futures::executor::block_on(crate::platform::ChatPlatform::chat_room(
			&platform,
			&product,
			"support".to_string(),
		)),
		Err(truapi::latest::GenericError { reason: "store locked".to_string() })
	);
}

// `create_room` hands the host the configuration in the same call, for a new
// room and for a room that exists, so the room never has a configuration that
// the product did not declare.
#[test]
fn native_chat_adapter_creates_a_room_with_its_configuration() {
	let (callbacks, platform, product) = chat_adapter();
	let create = |config: truapi::latest::ChatRoomConfig| {
		futures::executor::block_on(crate::platform::ChatPlatform::create_chat_room(
			&platform,
			&product,
			"support".to_string(),
			truapi::latest::HostChatCreateRoomRequest { config, ..room_request("support") },
		))
	};
	let read = || {
		futures::executor::block_on(crate::platform::ChatPlatform::chat_room(
			&platform,
			&product,
			"support".to_string(),
		))
	};
	let hosted = |config: truapi::latest::ChatRoomConfig| {
		Ok(crate::platform::ChatRoomState::Hosted { config })
	};

	assert_eq!(read(), Ok(crate::platform::ChatRoomState::Unknown));
	create(room_config()).unwrap();
	assert_eq!(read(), hosted(room_config()));
	*callbacks.chat_room_status.lock().expect("room status mutex poisoned") =
		truapi::latest::ChatRoomRegistrationStatus::Exists;
	create(truapi::latest::ChatRoomConfig::default()).unwrap();
	assert_eq!(read(), hosted(truapi::latest::ChatRoomConfig::default()));
	assert!(
		callbacks.chat_declared.lock().expect("declared mutex poisoned").is_empty(),
		"the configuration reaches the host with `create_room`, in no call of its own"
	);
}

// The host's own refusal of a configuration reaches the product by its name,
// and no room is left behind.
#[test]
fn native_chat_adapter_reports_a_refused_configuration_by_name() {
	let (callbacks, platform, product) = chat_adapter();
	*callbacks.chat_room_refusal.lock().expect("room refusal mutex poisoned") =
		Some(truapi::latest::HostChatCreateRoomError::UnsupportedConfig);

	let created = futures::executor::block_on(crate::platform::ChatPlatform::create_chat_room(
		&platform,
		&product,
		"support".to_string(),
		truapi::latest::HostChatCreateRoomRequest {
			config: room_config(),
			..room_request("support")
		},
	));

	assert_eq!(created, Err(truapi::latest::HostChatCreateRoomError::UnsupportedConfig));
	assert!(
		callbacks
			.chat_created_rooms
			.lock()
			.expect("created rooms mutex poisoned")
			.is_empty(),
		"a room left behind would have a behaviour that the product did not ask for"
	);
}

// A host text reaches the product, so a refusal that `create_room` does not
// declare keeps only the bounded text, as every other host error does.
#[test]
fn native_chat_adapter_bounds_an_undeclared_room_refusal() {
	let thrown = format!("SQLiteFullException\n\tat Foo.bar{}", "e".repeat(400));
	let refusal = <truapi::latest::HostChatCreateRoomError as uniffi::ConvertError<
		crate::UniFfiTag,
	>>::try_convert_unexpected_callback_error(
		uniffi::UnexpectedUniFFICallbackError::new(&thrown)
	)
	.expect("an unexpected foreign error must convert");

	assert_eq!(
		refusal,
		truapi::latest::HostChatCreateRoomError::Unknown {
			reason: crate::logging::bound_host_text(&thrown)
		}
	);
}

#[test]
fn native_chat_adapter_forwards_every_declaration() {
	let (callbacks, platform, product) = chat_adapter();
	let room = || "support".to_string();
	futures::executor::block_on(crate::platform::ChatPlatform::create_chat_room(
		&platform,
		&product,
		"support".to_string(),
		room_request("support"),
	))
	.unwrap();
	let mut rooms = crate::platform::ChatPlatform::subscribe_chat_rooms(&platform, &product);
	assert_eq!(ready_rooms(rooms.as_mut(), "the room list").rooms.len(), 1);

	use crate::platform::ChatPlatform as _;
	let outcomes = futures::executor::block_on(async {
		let metadata = platform
			.set_chat_room_metadata(
				&product,
				truapi::latest::HostChatSetRoomMetadataRequest {
					room_id: room(),
					metadata: room_metadata(),
				},
			)
			.await?;
		let preview = platform
			.set_chat_room_preview(
				&product,
				truapi::latest::HostChatSetRoomPreviewRequest {
					room_id: room(),
					preview: room_preview(),
				},
			)
			.await?;
		let deleted = platform
			.delete_chat_room(
				&product,
				truapi::latest::HostChatDeleteRoomRequest { room_id: room() },
			)
			.await?;
		Ok::<_, truapi::latest::GenericError>([metadata, preview, deleted])
	})
	.expect("every declaration reaches the host");
	let applied = || crate::platform::ChatRoomChangeOutcome::Applied;
	assert_eq!(outcomes, [applied(), applied(), applied()]);

	assert_eq!(
		*callbacks.chat_declared.lock().expect("declared mutex poisoned"),
		["metadata support", "preview support", "delete support"]
	);
	// A deletion publishes the room list again, without the room.
	assert!(
		ready_rooms(rooms.as_mut(), "the list after the delete").rooms.is_empty(),
		"a subscriber would keep showing the deleted room"
	);
}

// A host that does not serve a room change answers `Unsupported`, and the
// product must receive it to tell it from a failure. A delete that the host
// did not apply changes no room, so no room list follows it.
#[test]
fn native_chat_adapter_passes_an_unsupported_change_on() {
	let (callbacks, platform, product) = chat_adapter();
	let room = || "support".to_string();
	futures::executor::block_on(crate::platform::ChatPlatform::create_chat_room(
		&platform,
		&product,
		room(),
		room_request("support"),
	))
	.unwrap();
	let mut rooms = crate::platform::ChatPlatform::subscribe_chat_rooms(&platform, &product);
	assert_eq!(ready_rooms(rooms.as_mut(), "the room list").rooms.len(), 1);
	*callbacks.chat_unserved.lock().expect("unserved mutex poisoned") = true;

	use crate::platform::ChatPlatform as _;
	let outcomes = futures::executor::block_on(async {
		let metadata = platform
			.set_chat_room_metadata(
				&product,
				truapi::latest::HostChatSetRoomMetadataRequest {
					room_id: room(),
					metadata: room_metadata(),
				},
			)
			.await?;
		let preview = platform
			.set_chat_room_preview(
				&product,
				truapi::latest::HostChatSetRoomPreviewRequest {
					room_id: room(),
					preview: room_preview(),
				},
			)
			.await?;
		let deleted = platform
			.delete_chat_room(
				&product,
				truapi::latest::HostChatDeleteRoomRequest { room_id: room() },
			)
			.await?;
		let fed = platform
			.update_chat_feed(
				&product,
				truapi::latest::HostChatUpdateFeedRequest {
					room_id: room(),
					update: truapi::latest::ChatFeedUpdate::Deleted {
						message_id: "m1".to_string(),
					},
				},
				true,
			)
			.await?;
		Ok::<_, truapi::latest::GenericError>(([metadata, preview, deleted], fed))
	})
	.expect("an unsupported change is an answer of the host, not a failure");
	let unsupported = || crate::platform::ChatRoomChangeOutcome::Unsupported;
	assert_eq!(
		outcomes,
		(
			[unsupported(), unsupported(), unsupported()],
			crate::platform::ChatFeedOutcome::Unsupported
		)
	);

	let mut cx = core::task::Context::from_waker(futures::task::noop_waker_ref());
	assert!(
		matches!(rooms.as_mut().poll_next(&mut cx), core::task::Poll::Pending),
		"the room still exists, so a new list would tell a subscriber of a change that did not happen"
	);
}

#[test]
fn native_chat_adapter_reports_feed_outcomes_by_kind() {
	let (callbacks, platform, product) = chat_adapter();
	let update = || truapi::latest::HostChatUpdateFeedRequest {
		room_id: "support".to_string(),
		update: truapi::latest::ChatFeedUpdate::StatusChanged {
			message_id: "m1".to_string(),
			status: truapi::latest::ChatMessageStatus::Read,
		},
	};

	let apply = |persist: bool| {
		futures::executor::block_on(crate::platform::ChatPlatform::update_chat_feed(
			&platform,
			&product,
			update(),
			persist,
		))
	};
	assert_eq!(apply(false), Ok(crate::platform::ChatFeedOutcome::Applied));
	assert_eq!(apply(true), Ok(crate::platform::ChatFeedOutcome::Applied));
	// The host stores the update only when the core says so, so the flag
	// reaches it as the core set it.
	assert_eq!(
		*callbacks.chat_feed.lock().expect("feed mutex poisoned"),
		[
			("support".to_string(), update().update, false),
			("support".to_string(), update().update, true)
		]
	);

	let answered = |answer| {
		*callbacks.chat_feed_answer.lock().expect("feed answer mutex poisoned") = answer;
		apply(true)
	};
	for outcome in [
		crate::platform::ChatFeedOutcome::Refused {
			error: truapi::latest::HostChatUpdateFeedError::UnknownMessage,
		},
		crate::platform::ChatFeedOutcome::Unsupported,
	] {
		assert_eq!(answered(Ok(outcome.clone())), Ok(outcome));
	}
	// A thrown error names no outcome: it is a failure of the host.
	assert_eq!(
		answered(Err(HostRejection::Rejected { reason: "store locked".to_string() })),
		Err(truapi::latest::GenericError { reason: "store locked".to_string() })
	);
}

#[test]
fn native_chat_adapter_hands_the_room_footer_to_the_host() {
	let callbacks = Arc::new(EventCallbacks::new());
	let platform = ChatCallbackPlatform {
		chat: callbacks.clone(),
		events: Arc::new(NativeEventBus::default()),
	};
	let product =
		ProductContext::new_with_execution(ProductId::for_test("chat.dot"), ExecutableKind::Worker);

	futures::executor::block_on(crate::platform::ChatPlatform::set_chat_room_footer(
		&platform,
		&product,
		truapi::latest::HostChatSetRoomFooterRequest {
			room_id: "support".to_string(),
			footer: truapi::latest::ChatRoomFooter::Empty,
		},
	))
	.unwrap();

	assert_eq!(
		*callbacks.chat_room_footers.lock().expect("room footers mutex poisoned"),
		[("support".to_string(), truapi::latest::ChatRoomFooter::Empty)]
	);
}

#[test]
fn native_chain_provider_rejects_an_early_close_and_allows_a_later_retry() {
	let (callbacks, events, platform) = event_platform();
	*callbacks.chain_id.lock().unwrap() = Some(42);
	let closing_events = events.clone();
	*callbacks.on_chain_connect.lock().unwrap() = Some(Box::new(move || {
		closing_events.notify_chain_closed(42);
	}));

	let closed = futures::executor::block_on(ChainProvider::connect(&platform, [9; 32]));
	assert_eq!(
		closed.map(|_| ()),
		Err(ProviderError::Transport {
			reason: "chain connection closed during setup".to_string()
		})
	);
	assert_eq!(*callbacks.chain_closes.lock().unwrap(), vec![42]);

	*callbacks.chain_id.lock().unwrap() = Some(43);
	let connection =
		futures::executor::block_on(ChainProvider::connect(&platform, [9; 32])).unwrap();
	let mut responses = connection.responses();
	events.notify_chain_response(43, "after retry".to_string());
	assert_eq!(futures::executor::block_on(responses.next()), Some("after retry".to_string()));
	events.notify_chain_closed(43);
	assert_eq!(futures::executor::block_on(responses.next()), None);
	drop(connection);
	assert_eq!(*callbacks.chain_closes.lock().unwrap(), vec![42, 43]);
}

#[test]
fn native_chain_provider_keeps_new_setup_when_an_active_connection_closes() {
	let (callbacks, events, platform) = event_platform();
	*callbacks.chain_id.lock().unwrap() = Some(41);
	let previous = futures::executor::block_on(ChainProvider::connect(&platform, [9; 32])).unwrap();
	let mut previous_responses = previous.responses();
	*callbacks.chain_id.lock().unwrap() = Some(42);
	let closing_events = events.clone();
	*callbacks.on_chain_connect.lock().unwrap() = Some(Box::new(move || {
		closing_events.notify_chain_closed(41);
		previous.close();
	}));

	let connection =
		futures::executor::block_on(ChainProvider::connect(&platform, [9; 32])).unwrap();
	let mut responses = connection.responses();
	events.notify_chain_response(42, "new connection".to_string());
	assert_eq!(
		(
			futures::executor::block_on(previous_responses.next()),
			futures::executor::block_on(responses.next()),
		),
		(None, Some("new connection".to_string()))
	);
	drop(connection);
	assert_eq!(*callbacks.chain_closes.lock().unwrap(), vec![41, 42]);
}

#[test]
fn native_chain_provider_forwards_send_response_and_close() {
	let (callbacks, events, platform) = event_platform();
	*callbacks.chain_id.lock().expect("chain id mutex poisoned") = Some(42);
	let genesis = [9; 32];

	let connection = futures::executor::block_on(ChainProvider::connect(&platform, genesis))
		.expect("chain connection should open");
	connection.send(r#"{"jsonrpc":"2.0","id":1}"#.to_string());
	let mut responses = connection.responses();
	events.notify_chain_response(42, r#"{"jsonrpc":"2.0","id":1,"result":true}"#.to_string());
	let response = futures::executor::block_on(responses.next()).unwrap();
	drop(responses);
	drop(connection);

	assert_eq!(
		callbacks
			.chain_connects
			.lock()
			.expect("chain connects mutex poisoned")
			.as_slice(),
		&[genesis.to_vec()]
	);
	assert_eq!(
		callbacks.chain_sends.lock().expect("chain sends mutex poisoned").as_slice(),
		&[(42, r#"{"jsonrpc":"2.0","id":1}"#.to_string())]
	);
	assert_eq!(response, r#"{"jsonrpc":"2.0","id":1,"result":true}"#);
	assert_eq!(
		callbacks.chain_closes.lock().expect("chain closes mutex poisoned").as_slice(),
		&[42]
	);
}

/// A request the host refuses to send is never answered, so the connection
/// ends its response stream and the client fails what it waits on.
#[test]
fn native_chain_provider_closes_when_the_host_refuses_a_send() {
	let (callbacks, _events, platform) = event_platform();
	*callbacks.chain_id.lock().unwrap() = Some(42);
	let connection =
		futures::executor::block_on(ChainProvider::connect(&platform, [9; 32])).unwrap();
	let mut responses = connection.responses();
	*callbacks.chain_send_rejection.lock().unwrap() = Some("socket gone".to_string());

	connection.send(r#"{"jsonrpc":"2.0","id":1}"#.to_string());

	assert_eq!(futures::FutureExt::now_or_never(responses.next()), Some(None));
	assert_eq!(*callbacks.chain_closes.lock().unwrap(), vec![42]);
}

#[test]
fn runtime_config_reports_the_platform_the_library_was_built_for() {
	let resolved = NativeResolvedHostRuntimeConfig::try_from(native_host_runtime_config())
		.expect("config is valid");

	assert_eq!(resolved.host.host_info.platform, native_host_platform());
}

/// A host HTTP client that serves one published descriptor, and passes on
/// each status the core reports.
struct PublishedStack {
	document: Vec<u8>,
	statuses: mpsc::Sender<StackStatus>,
}

#[async_trait::async_trait]
impl NativeStackCallbacks for PublishedStack {
	async fn fetch_stack_descriptor(
		&self,
		_request: StackFetchRequest,
	) -> Result<StackFetchAnswer, HostRejection> {
		Ok(StackFetchAnswer {
			status: 200,
			etag: None,
			location: None,
			body: self.document.clone(),
		})
	}

	fn stack_changed(&self, status: StackStatus) {
		let _ = self.statuses.send(status);
	}

	fn chain_config_changed(&self) {}
}

/// A wiped stack has to reach an installed app without a release: the
/// running core fetches the new descriptor and keeps it in its database, and
/// the next runtime the host builds starts from it instead of the bundle.
#[test]
fn a_rebuilt_runtime_runs_the_descriptor_the_last_one_fetched() {
	let config = HostRuntimeConfig {
		stack: native_bundled_paseo_stack(),
		local_session_secret: None,
		local_session_lite_username: None,
		..native_host_runtime_config()
	};
	let wiped = crate::test_support::published_test_descriptor(
		2,
		"second",
		crate::test_support::TEST_STACK_WIPED_PEOPLE,
	);
	let (told, statuses) = mpsc::channel();
	let published = PublishedStack {
		document: crate::test_support::sign_test_descriptor(&wiped).1,
		statuses: told,
	};
	let next_status = || {
		statuses
			.recv_timeout(std::time::Duration::from_secs(10))
			.expect("the host is told the stack's status")
	};
	let sequence = |status: &StackStatus| {
		serde_json::from_str::<serde_json::Value>(&status.descriptor)
			.expect("the status carries descriptor JSON")["sequence"]
			.clone()
	};

	let first = native_host_runtime(Arc::new(EventCallbacks::new()), config.clone());
	assert!(
		first.set_stack_callbacks(Arc::new(published)),
		"a fresh runtime has no stack callbacks yet, so this install is the first"
	);
	let at_start = next_status();
	let after_fetch = next_status();
	drop(first);
	let rebuilt = native_host_runtime(Arc::new(EventCallbacks::new()), config);

	let rebuilt_status = rebuilt.stack_status();
	assert_eq!(
		(
			sequence(&at_start),
			sequence(&after_fetch),
			after_fetch.restart_required,
			sequence(&rebuilt_status),
			rebuilt_status.generation.as_str(),
		),
		(1.into(), 1.into(), true, 2.into(), "second")
	);
}

/// A host keeps a chain's data under the id it reads by role, before it reads
/// its launch services, so that id is the one the launch services give the
/// chain: the build config's for a role the config lists, and one with the
/// stack's id in it for a role it does not.
#[test]
fn a_bundled_stack_gives_each_role_the_chain_id_its_launch_services_carry() {
	let mut descriptor =
		crate::test_support::test_descriptor("paseo", [0xa2; 32], [0xbb; 32], [0xcc; 32]);
	descriptor["services"] = serde_json::json!([
		{ "kind": "dub", "urls": ["https://dub.invalid/"] },
		{ "kind": "turn", "urls": ["https://turn.invalid/"] },
		{ "kind": "ipfs-gateway", "urls": ["https://ipfs.invalid/ipfs/"] },
	]);
	let content_resolver = format!("0x{}", hex::encode([0xb2; 20]));
	descriptor["dotns"] = serde_json::json!({ "contentResolver": content_resolver });
	descriptor["coinage"] = serde_json::json!({ "chain": "People", "instance": 3 });
	let app_ids = crate::stack::AppIds::try_new(
		BTreeMap::from([("People".to_owned(), "nightly-people".to_owned())]),
		BTreeMap::new(),
	)
	.expect("one role has one id");
	let (link, signed) = crate::test_support::sign_test_descriptor(&descriptor);
	let stack = BundledStack {
		config: crate::test_support::test_build_config(
			&link,
			serde_json::json!({ "allowed": false }),
			&app_ids,
		),
		descriptor: signed,
		imported: None,
	};
	let directory = tempfile::tempdir().expect("a temporary directory");
	let launched = stack
		.launch_services(Some(directory.path().to_string_lossy().into_owned()))
		.expect("the bundled stack gives launch services")
		.chains;

	let by_role: Vec<(String, String)> = launched
		.iter()
		.map(|chain| {
			let role: truapi::latest::ChainIdentifier =
				chain.role.parse().expect("the test stack's roles are chain identifiers");
			let chain_id = stack.chain_id(role).expect("the build config parses");
			(chain.role.clone(), chain_id)
		})
		.collect();
	let launched_ids: Vec<(String, String)> =
		launched.into_iter().map(|chain| (chain.role, chain.chain_id)).collect();
	assert_eq!(by_role, launched_ids);
}

/// The app's own features start before its runtime and must use the stack it
/// will run. After a wipe the runtime starts from the stored copy, so the app
/// must too, or it would call the old DUB while the core runs the new chains.
/// Gaps still come from the bundled copy, and a database that does not open
/// or a host without a database directory gets the bundled services so the
/// app can start. A second runtime in the same process that starts from a copy
/// with other services asks for a restart. Every copy keeps the build config's
/// chain ids, or the app would be told to restart on every launch.
#[test]
fn a_host_takes_its_services_from_the_copy_its_next_runtime_starts_from() {
	let address = |byte: u8| format!("0x{}", hex::encode([byte; 20]));
	let mut bundled =
		crate::test_support::test_descriptor("paseo", [0xa2; 32], [0xbb; 32], [0xcc; 32]);
	bundled["services"] = serde_json::json!([
		{ "kind": "dub", "urls": ["https://dub.bundled.invalid/"] },
		{ "kind": "turn", "urls": ["https://turn.bundled.invalid/"] },
		{ "kind": "ipfs-gateway", "urls": ["https://ipfs.bundled.invalid/ipfs/"] },
	]);
	bundled["dotns"] = serde_json::json!({ "contentResolver": address(0xb2) });
	bundled["coinage"] = serde_json::json!({ "chain": "People", "instance": 3 });
	let app_ids = crate::stack::AppIds::try_new(
		BTreeMap::from([("People".to_owned(), "nightly-people".to_owned())]),
		BTreeMap::new(),
	)
	.expect("one role has one id");
	let (link, signed_bundled) = crate::test_support::sign_test_descriptor(&bundled);
	let config = HostRuntimeConfig {
		stack: BundledStack {
			config: crate::test_support::test_build_config(
				&link,
				serde_json::json!({ "allowed": false }),
				&app_ids,
			),
			descriptor: signed_bundled,
			imported: None,
		},
		local_session_secret: None,
		local_session_lite_username: None,
		..native_host_runtime_config()
	};
	let mut wiped = crate::test_support::published_test_descriptor(
		2,
		"second",
		crate::test_support::TEST_STACK_WIPED_PEOPLE,
	);
	wiped["services"] = serde_json::json!([
		{ "kind": "dub", "urls": ["https://dub.wiped.invalid/"] },
		{ "kind": "turn", "urls": ["https://turn.wiped.invalid/"] },
	]);
	let (told, statuses) = mpsc::channel();
	let published = PublishedStack {
		document: crate::test_support::sign_test_descriptor(&wiped).1,
		statuses: told,
	};
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");
	let launch_services = |directory: Option<&str>| {
		config
			.stack
			.launch_services(directory.map(str::to_owned))
			.expect("the bundled stack opens")
	};
	let before_any_runtime = launch_services(Some(&config.database_directory));
	let first = build_runtime(config.clone()).expect("host runtime config should be valid");
	assert!(
		first.set_stack_callbacks(Arc::new(published)),
		"a fresh runtime has no stack callbacks yet, so this install is the first"
	);
	std::iter::repeat_with(|| {
		statuses
			.recv_timeout(std::time::Duration::from_secs(10))
			.expect("the host is told the stack's status")
	})
	.find(|status| status.restart_required)
	.expect("the fetched copy waits for the next start");
	drop(first);

	let after_the_fetch = launch_services(Some(&config.database_directory));
	let without_a_database = launch_services(Some(&not_a_directory.path().to_string_lossy()));
	let without_a_directory = launch_services(None);
	let next_runtime_keeping = |launch_services: &StackServices| {
		let runtime = build_runtime(HostRuntimeConfig {
			launch_services: Some(launch_services.clone()),
			..config.clone()
		})
		.expect("host runtime config should be valid");
		let status = runtime.stack_status();
		(status.generation, status.restart_required)
	};
	let keeping_the_services_from_before = next_runtime_keeping(&before_any_runtime);
	let keeping_the_services_read_again = next_runtime_keeping(&after_the_fetch);

	let chains_of = |descriptor: &serde_json::Value| {
		let (link, _) = crate::test_support::sign_test_descriptor(descriptor);
		let pointer = Pointer::from_link(&link).expect("test link is a stack link");
		let descriptor: Descriptor =
			serde_json::from_value(descriptor.clone()).expect("a test descriptor parses");
		HostChain::of_stack(&pointer.stack_id(), &descriptor, &app_ids)
	};
	let bundled_services = StackServices {
		chains: chains_of(&bundled),
		hop_nodes: Vec::new(),
		dub: "https://dub.bundled.invalid/".to_owned(),
		turn: "https://turn.bundled.invalid/".to_owned(),
		ipfs_gateway: "https://ipfs.bundled.invalid/ipfs/".to_owned(),
		dotns_content_resolver: [0xb2; 20],
		dotns_registry: None,
		account_data_store: None,
		coinage_instance: 3,
		payment_asset: None,
	};
	assert_eq!(
		(
			before_any_runtime,
			after_the_fetch,
			without_a_database,
			without_a_directory,
			keeping_the_services_from_before,
			keeping_the_services_read_again,
		),
		(
			bundled_services.clone(),
			StackServices {
				chains: chains_of(&wiped),
				dub: "https://dub.wiped.invalid/".to_owned(),
				turn: "https://turn.wiped.invalid/".to_owned(),
				..bundled_services.clone()
			},
			bundled_services.clone(),
			bundled_services,
			("second".to_owned(), true),
			("second".to_owned(), false),
		)
	);
}

/// The account the DUB of [`ClaimHost`] names as its attester.
const CLAIM_ATTESTER: [u8; 32] = [0xa7; 32];

/// The DUB the stack of [`claim_stack`] names.
const CLAIM_DUB: &str = "https://dub.test/";

/// The genesis hash of the People chain of [`claim_stack`].
const CLAIM_PEOPLE: [u8; 32] = [0xa2; 32];

/// The stack a host bundles, on `paseo` with its DUB at [`CLAIM_DUB`].
fn claim_stack() -> crate::native::BundledStack {
	let descriptor =
		crate::test_support::test_descriptor("paseo", CLAIM_PEOPLE, [0xbb; 32], [0xcc; 32]);
	let descriptor = crate::test_support::with_host_services(descriptor, CLAIM_DUB);
	native_bundled_stack(&descriptor, serde_json::json!({ "allowed": false }))
}

/// A host with no runtime yet. Its DUB names [`CLAIM_ATTESTER`], its stack
/// server serves `served`, a descriptor as served, and its People chain,
/// [`CLAIM_PEOPLE`], holds `attestations_left` for the attester, or no entry
/// when `None`.
struct ClaimHost {
	attestations_left: Option<u32>,
	served: Vec<u8>,
}

#[async_trait::async_trait]
impl NativeDubCheckCallbacks for ClaimHost {
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchAnswer, HostRejection> {
		let bytes = if request.url == format!("{CLAIM_DUB}api/v1/attester") {
			crate::test_support::dub_attester_answer(&CLAIM_ATTESTER)
		} else {
			self.served.clone()
		};
		Ok(StackFetchAnswer { status: 200, etag: None, location: None, body: bytes })
	}

	async fn people_storage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
		if key == crate::test_support::block_zero_hash_key() {
			return Ok(Some(CLAIM_PEOPLE.to_vec()));
		}
		let allowance_key = crate::test_support::attestation_allowance_key(&CLAIM_ATTESTER);
		Ok(self
			.attestations_left
			.filter(|_| key == allowance_key)
			.map(|left| left.encode()))
	}
}

/// A host claims usernames before it has a runtime, so the check runs on the
/// host's own callbacks. The claim gets the DUB's attester while People holds
/// attestations for it. When People holds none, the core fetches the stack
/// before it refuses. A newer copy with another DUB is stored and the host is
/// told to restart; one with the same DUB leaves the claim refused.
#[test]
fn a_claim_checks_the_dub_through_the_hosts_callbacks() {
	let newer = |dub| {
		let descriptor = crate::test_support::published_test_descriptor(2, "first", CLAIM_PEOPLE);
		crate::test_support::with_dub(descriptor, dub)
	};
	let check = |attestations_left, served| {
		let directory = tempfile::tempdir().expect("a temporary directory");
		let database_directory = directory.path().to_string_lossy().into_owned();
		let services = claim_stack()
			.launch_services(Some(database_directory.clone()))
			.expect("the bundled copy names every service");
		let served = crate::test_support::sign_test_descriptor(&served).1;
		let host = Arc::new(ClaimHost { attestations_left, served });
		let outcome = futures::executor::block_on(check_stack_dub_for_claim(
			claim_stack(),
			database_directory.clone(),
			services,
			host,
		));
		let next_start = claim_stack().launch_services(Some(database_directory));
		(outcome, next_start.expect("the stored copy names every service").dub)
	};

	assert_eq!(
		[
			check(Some(3), newer("https://other-dub.test/")),
			check(None, newer(CLAIM_DUB)),
			check(None, newer("https://other-dub.test/")),
		],
		[
			(Ok(CLAIM_ATTESTER), CLAIM_DUB.to_owned()),
			(Err(DubCheckError::OutOfService { attester: CLAIM_ATTESTER }), CLAIM_DUB.to_owned()),
			(Err(DubCheckError::RestartRequired), "https://other-dub.test/".to_owned()),
		],
	);
}

/// A record the database refuses must not send the host into a restart: the
/// next runtime would read the old copy and be told to restart again. The
/// status says why the copy waits instead.
#[test]
fn a_record_the_database_refuses_asks_for_no_restart() {
	let config =
		HostRuntimeConfig { stack: native_bundled_paseo_stack(), ..native_host_runtime_config() };
	let wiped = crate::test_support::published_test_descriptor(
		2,
		"second",
		crate::test_support::TEST_STACK_WIPED_PEOPLE,
	);
	let (told, statuses) = mpsc::channel();
	let published = PublishedStack {
		document: crate::test_support::sign_test_descriptor(&wiped).1,
		statuses: told,
	};
	let runtime = build_runtime(config.clone()).expect("host runtime config should be valid");
	rusqlite::Connection::open(
		std::path::Path::new(&config.database_directory).join(crate::store::CORE_DB_FILE),
	)
	.and_then(|db| {
		db.execute_batch(
			"CREATE TRIGGER disk_full BEFORE INSERT ON stack_record
			 BEGIN SELECT RAISE(FAIL, 'disk full'); END;",
		)
	})
	.expect("the test can make the database refuse a record");

	assert!(
		runtime.set_stack_callbacks(Arc::new(published)),
		"a fresh runtime has no stack callbacks yet, so this install is the first"
	);
	let next_status = || {
		statuses
			.recv_timeout(std::time::Duration::from_secs(10))
			.expect("the host is told the stack's status")
	};
	let _at_start = next_status();
	let after_fetch = next_status();

	assert_eq!(
		(
			after_fetch.restart_required,
			matches!(
				&after_fetch.last_refresh,
				Some(StackRefreshOutcome::NotStored { reason }) if reason.contains("disk full")
			),
		),
		(false, true),
		"{:?}",
		after_fetch.last_refresh
	);
}

/// Metadata of Paseo Asset Hub Next, whose `Assets` pallet has index 50.
const ASSET_HUB_METADATA: &[u8] =
	include_bytes!("../../tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale");

/// Stack callbacks that pass on each request to take the chain config again.
struct ChainConfigWatcher {
	chain_configs: mpsc::Sender<()>,
}

#[async_trait::async_trait]
impl NativeStackCallbacks for ChainConfigWatcher {
	async fn fetch_stack_descriptor(
		&self,
		_request: StackFetchRequest,
	) -> Result<StackFetchAnswer, HostRejection> {
		Err(HostRejection::Rejected { reason: "offline".to_owned() })
	}

	fn stack_changed(&self, _status: StackStatus) {}

	fn chain_config_changed(&self) {
		let _ = self.chain_configs.send(());
	}
}

/// Serves `nodes` to `runtime` over `callbacks`, each under the genesis hash
/// it is paired with. The node answers what the core sends, and the paired
/// hash answers `chainSpec_v1_genesisHash`, since every node's own genesis
/// hash is the same. Ends once `callbacks` passes on no more requests.
fn serve_chains(
	callbacks: &EventCallbacks,
	runtime: &Arc<NativeTrUApiHostRuntime>,
	nodes: Vec<([u8; 32], crate::chain::Node)>,
) -> std::thread::JoinHandle<()> {
	let mut nodes: HashMap<u32, ([u8; 32], crate::chain::Node)> = (1..).zip(nodes).collect();
	*callbacks.chain_ids.lock().unwrap() = nodes
		.iter()
		.map(|(connection_id, (genesis, _))| (genesis.to_vec(), *connection_id))
		.collect();
	let (sent, requests) = mpsc::channel();
	*callbacks.on_chain_send.lock().unwrap() = Some(sent);
	let answering = Arc::downgrade(runtime);
	std::thread::spawn(move || {
		for (connection_id, request) in requests {
			let (genesis, node) =
				nodes.get_mut(&connection_id).expect("a connection the test opened");
			let call: serde_json::Value =
				serde_json::from_str(&request).expect("the core sends JSON-RPC");
			let frames = if call["method"] == "chainSpec_v1_genesisHash" {
				let genesis = format!("0x{}", hex::encode(*genesis));
				let answer =
					serde_json::json!({ "jsonrpc": "2.0", "id": call["id"], "result": genesis });
				vec![answer.to_string()]
			} else {
				node.respond(&request)
			};
			let Some(runtime) = answering.upgrade() else { break };
			for frame in frames {
				runtime.notify_chain_response(connection_id, frame);
			}
		}
	})
}

/// The app lists the payment asset and each chain's native token and
/// address prefix as the chains describe them only after the core has read
/// them. Installing the stack callbacks starts those reads for the services
/// the app launched with. Once the core keeps what it read, it tells the app
/// to take its chain config again, which then lists them as the chains do.
#[test]
fn installing_the_stack_callbacks_reads_what_the_chains_say_and_tells_the_host() {
	let address = |byte: u8| format!("0x{}", hex::encode([byte; 20]));
	let mut bundled =
		crate::test_support::test_descriptor("paseo", [0xa2; 32], [0xbb; 32], [0xcc; 32]);
	bundled["services"] = serde_json::json!([
		{ "kind": "dub", "urls": ["https://dub.test.invalid/"] },
		{ "kind": "turn", "urls": ["https://turn.test.invalid/"] },
		{ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/ipfs/"] },
	]);
	bundled["dotns"] = serde_json::json!({ "contentResolver": address(0xb2) });
	bundled["coinage"] = serde_json::json!({ "chain": "People", "instance": 3 });
	bundled["assets"] = serde_json::json!([
		{ "role": "payment", "chain": "AssetHub", "pallet": "Assets", "id": 7 },
	]);
	let app_ids = crate::stack::AppIds::try_new(
		BTreeMap::new(),
		BTreeMap::from([("AssetHub".to_owned(), 3), ("People".to_owned(), 1)]),
	)
	.expect("no chain ids to share");
	let (link, signed_bundled) = crate::test_support::sign_test_descriptor(&bundled);
	let config = HostRuntimeConfig {
		stack: BundledStack {
			config: crate::test_support::test_build_config(
				&link,
				serde_json::json!({ "allowed": false }),
				&app_ids,
			),
			descriptor: signed_bundled,
			imported: None,
		},
		local_session_secret: None,
		local_session_lite_username: None,
		..native_host_runtime_config()
	};
	let services = config
		.stack
		.launch_services(Some(config.database_directory.clone()))
		.expect("the bundled stack opens");
	let asset = services.payment_asset.clone().expect("the stack pays in an asset");
	let chain = |chain_id: &str| {
		services
			.chains
			.iter()
			.find(|chain| chain.chain_id == chain_id)
			.expect("a stack chain")
	};
	let location = crate::stack::AssetLocation::new(&asset, 50);
	let callbacks = Arc::new(EventCallbacks::new());
	let mut asset_hub = crate::chain::Node::new(3, 5);
	asset_hub.metadata = ASSET_HUB_METADATA;
	asset_hub.store_at_every_block(
		assets_key("Metadata", &asset.id.encode()),
		AssetMetadata {
			deposit: 0,
			name: b"Digital Dollar".to_vec(),
			symbol: b"pUSD".to_vec(),
			decimals: 6,
			is_frozen: false,
		}
		.encode(),
	);
	asset_hub.store_at_every_block(
		assets_key("Asset", &asset.id.encode()),
		asset_details(Sufficiency::Sufficient),
	);
	asset_hub.spec_properties = serde_json::json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 });
	let mut people = crate::chain::Node::new(3, 5);
	people.metadata = ASSET_HUB_METADATA;
	people.store_at_every_block(
		assets_key("Asset", &location.encode()),
		asset_details(Sufficiency::Insufficient),
	);
	let runtime = NativeTrUApiHostRuntime::with_runtime_config(
		callbacks.clone(),
		HostRuntimeConfig { launch_services: Some(services.clone()), ..config.clone() },
		no_workers(),
	)
	.expect("host runtime config should be valid");
	let chains = serve_chains(
		&callbacks,
		&runtime,
		vec![
			(chain(&asset.issued.chain_id).genesis_hash, asset_hub),
			(chain(&asset.paid.chain_id).genesis_hash, people),
		],
	);
	let (told, chain_configs) = mpsc::channel();

	assert!(
		runtime.set_stack_callbacks(Arc::new(ChainConfigWatcher { chain_configs: told })),
		"a fresh runtime has no stack callbacks yet, so this install is the first"
	);
	let reads = [
		"the payment asset",
		"Asset Hub's native token",
		"Asset Hub's address prefix",
		"People's address prefix",
	];
	for read in reads {
		chain_configs
			.recv_timeout(std::time::Duration::from_secs(10))
			.unwrap_or_else(|_| {
				panic!("the host is told to take its chain config again after {read}")
			});
	}
	let listed = serde_json::json!([
		{
			"chainId": asset.paid.chain_id,
			"addressPrefix": 42,
			"assets": [{ "assetId": asset.paid.asset_id, "symbol": "SEEDED", "precision": 2 }],
		},
		{
			"chainId": asset.issued.chain_id,
			"addressPrefix": 42,
			"assets": [{ "assetId": 0, "symbol": "PAS", "precision": 12 }],
		},
	]);
	let written = services
		.chain_config(&listed.to_string(), config.database_directory.clone())
		.expect("the config is a chain list");
	*callbacks.on_chain_send.lock().unwrap() = None;
	drop(runtime);
	chains.join().expect("the scripted chains answer without panicking");

	let written: serde_json::Value = serde_json::from_str(&written).expect("the core writes JSON");
	assert_eq!(
		(
			written[1]["assets"][0].clone(),
			written[0]["addressPrefix"].clone(),
			written[1]["addressPrefix"].clone(),
			written[0]["assets"].clone(),
		),
		(
			serde_json::json!({ "assetId": 0, "symbol": "DOT", "precision": 10 }),
			serde_json::json!(0),
			serde_json::json!(0),
			serde_json::json!([{
				"assetId": asset.paid.asset_id,
				"symbol": "pUSD",
				"precision": 6,
				"type": "statemine",
				"typeExtras": {
					"assetId": location.to_string(),
					"palletName": "Assets",
					"isSufficient": false,
				},
			}])
		)
	);
}

/// A runtime the app builds from `config`, or why it was refused. No local
/// session, so building it touches only the stack and the database.
fn build_runtime(
	config: HostRuntimeConfig,
) -> Result<Arc<NativeTrUApiHostRuntime>, NativeRuntimeConfigError> {
	NativeTrUApiHostRuntime::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		HostRuntimeConfig {
			local_session_secret: None,
			local_session_lite_username: None,
			..config
		},
		no_workers(),
	)
}

#[test]
fn runtime_config_takes_an_unsigned_stack_only_without_reserved_values() {
	// A testnet or dev build may ship an unsigned stack, such as a local
	// previewnet-engine network. A build allowed reserved values pins its stack
	// to copies signed with the key in the config's link, so it needs one.
	let descriptor =
		crate::test_support::test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let unsigned = |reserved_values| {
		build_runtime(HostRuntimeConfig {
			stack: crate::native::BundledStack {
				config: crate::test_support::test_build_config(
					&crate::test_support::test_stack_link(None),
					reserved_values,
					&crate::stack::AppIds::default(),
				),
				descriptor: serde_json::to_vec(&descriptor).expect("a JSON value serialises"),
				imported: None,
			},
			..native_host_runtime_config()
		})
	};
	let tld = |runtime: Arc<NativeTrUApiHostRuntime>| {
		serde_json::from_str::<serde_json::Value>(&runtime.stack_status().descriptor)
			.expect("the status carries descriptor JSON")["tld"]
			.clone()
	};

	assert_eq!(
		(
			unsigned(serde_json::json!({ "allowed": false })).map(tld).ok(),
			unsigned(serde_json::json!({ "allowed": true })).err(),
		),
		(
			Some("paseo".into()),
			Some(NativeRuntimeConfigError::Invalid {
				reason: crate::platform::StackError::Unsigned.to_string()
			}),
		),
	);
}

#[test]
fn runtime_config_passes_the_reserved_values_through() {
	// A testnet build must not run a stack on `dot`; a Polkadot build may.
	let on_dot = |reserved_values| {
		let descriptor =
			crate::test_support::test_descriptor("dot", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
		build_runtime(HostRuntimeConfig {
			stack: native_bundled_stack(&descriptor, reserved_values),
			..native_host_runtime_config()
		})
	};
	let refused = on_dot(serde_json::json!({ "allowed": false }));
	let allowed = on_dot(serde_json::json!({ "allowed": true }));
	let tld = |runtime: Arc<NativeTrUApiHostRuntime>| {
		serde_json::from_str::<serde_json::Value>(&runtime.stack_status().descriptor)
			.expect("the status carries descriptor JSON")["tld"]
			.clone()
	};

	assert_eq!(
		(refused.err(), allowed.map(tld).ok()),
		(
			Some(NativeRuntimeConfigError::Invalid {
				reason: "stack uses the reserved tld dot, which this build does not allow"
					.to_string(),
			}),
			Some("dot".into()),
		),
	);
}

#[test]
fn runtime_config_holds_the_stack_to_the_builds_extra_reserved_values() {
	// A build that reserves a TLD or a genesis hash must not start a stack on it.
	let descriptor =
		crate::test_support::test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let reserving = |reserved_values| {
		build_runtime(HostRuntimeConfig {
			stack: native_bundled_stack(&descriptor, reserved_values),
			..native_host_runtime_config()
		})
		.err()
	};
	let refused = |reason: &str| {
		Some(NativeRuntimeConfigError::Invalid {
			reason: format!("{reason}, which this build does not allow"),
		})
	};

	assert_eq!(
		[
			reserving(serde_json::json!({ "allowed": false, "extraTlds": ["paseo"] })),
			reserving(serde_json::json!({
				"allowed": false,
				"extraGenesisHashes": [format!("0x{}", "c3".repeat(32))],
			})),
		],
		[
			refused("stack uses the reserved tld paseo"),
			refused(&format!("stack uses the reserved genesis hash 0x{}", "c3".repeat(32))),
		],
	);
}

/// The app passes a product id as a string, and UniFFI parses it while
/// converting the call's arguments, so an execution can only open under a
/// valid id.
#[test]
fn a_product_id_from_the_app_is_parsed_when_the_call_is_converted() {
	let lift = |product_id: &str| {
		let mut wire = Vec::new();
		<String as uniffi::Lower<crate::UniFfiTag>>::write(product_id.to_string(), &mut wire);
		<ProductId as uniffi::Lift<crate::UniFfiTag>>::try_read(&mut wire.as_slice()).ok()
	};

	assert_eq!((lift("App.DOT"), lift(" ")), (Some(ProductId::for_test("app.dot")), None));
}

#[test]
fn runtime_config_rejects_relative_host_icon() {
	let err = NativeResolvedHostRuntimeConfig::try_from(HostRuntimeConfig {
		host_icon: Some("/dotli.png".to_string()),
		..native_host_runtime_config()
	})
	.err();

	assert_eq!(
		err,
		Some(NativeRuntimeConfigError::Invalid {
			reason: "host_info.icon must be an absolute HTTPS URL: relative URL without a base"
				.to_string(),
		})
	);
}

#[test]
fn runtime_config_rejects_non_https_host_icon() {
	let err = NativeResolvedHostRuntimeConfig::try_from(HostRuntimeConfig {
		host_icon: Some("http://localhost:3000/dotli.png".to_string()),
		..native_host_runtime_config()
	})
	.err();

	assert_eq!(
		err,
		Some(NativeRuntimeConfigError::Invalid {
			reason: r#"host_info.icon must use https scheme, got "http""#.to_string(),
		})
	);
}

/// Calling `start_ws_bridge` twice on the same product execution
/// without an intervening `stop_ws_bridge` is a hard error. The bridge
/// is single-instance per execution, so the second start must surface
/// `AlreadyRunning` rather than silently leaking a worker thread.
#[test]
fn start_ws_bridge_twice_returns_already_running() {
	struct Noop;
	#[async_trait::async_trait]
	impl HostCallbacks for Noop {
		async fn confirm_permission(
			&self,
			_review: UserConfirmationReview,
		) -> Result<PermissionDecision, HostRejection> {
			Ok(PermissionDecision::Deny)
		}

		fn on_core_log(&self, _marker: String, _detail: String) {}

		fn on_core_event(&self, _marker: String, _attributes: Vec<crate::logging::CoreAttribute>) {}
		fn worker_crashing(&self, _product_id: ProductId, _crashes: u32) {}
		fn durable_work_changed(&self, _pending: bool) {}
		fn device_paired(&self, _device: PairedSsoPeer) {}
		async fn current_installation(&self) -> Result<Vec<u8>, HostRejection> {
			Ok(vec![0; 32])
		}
		async fn encrypted_storage_read(
			&self,
			_key: Vec<u8>,
		) -> Result<Option<Vec<u8>>, HostRejection> {
			Ok(None)
		}
		async fn encrypted_storage_write(
			&self,
			_key: Vec<u8>,
			_value: Vec<u8>,
		) -> Result<(), HostRejection> {
			Ok(())
		}

		async fn encrypted_storage_delete(&self, _key: Vec<u8>) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn navigate_to(&self, _url: String) -> Result<(), v01::HostNavigateToError> {
			Ok(())
		}
		async fn push_notification(
			&self,
			_request: truapi::latest::HostPushNotificationRequest,
		) -> Result<u32, HostRejection> {
			Ok(0)
		}
		fn cancel_notification(&self, _id: u32) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn device_permission(
			&self,
			_product: ProductExecutionConfig,
			_request: v01::HostDevicePermissionRequest,
		) -> Result<PermissionDecision, HostRejection> {
			Ok(PermissionDecision::Deny)
		}
		async fn device_permission_status(
			&self,
			_request: v01::HostDevicePermissionRequest,
		) -> Result<DevicePermissionStatus, HostRejection> {
			Ok(DevicePermissionStatus::NotApplicable)
		}
		async fn set_expanded_card_covered(
			&self,
			_covered: bool,
		) -> Result<crate::platform::ExpandedCardCoverOutcome, HostRejection> {
			Ok(crate::platform::ExpandedCardCoverOutcome::Unsupported)
		}
		async fn turn_expanded_card(
			&self,
			_side: truapi::latest::PocketCardSide,
		) -> Result<crate::platform::ExpandedCardTurnOutcome, HostRejection> {
			Ok(crate::platform::ExpandedCardTurnOutcome::Unsupported)
		}
		async fn remote_permission(
			&self,
			_product: ProductExecutionConfig,
			_request: v01::RemotePermission,
		) -> Result<PermissionDecision, HostRejection> {
			Ok(PermissionDecision::Deny)
		}
		fn auth_state_changed(&self, _state: AuthState) {}
		async fn core_storage_read(&self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
			Ok(None)
		}
		async fn core_storage_write(
			&self,
			_key: Vec<u8>,
			_value: Vec<u8>,
		) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn core_storage_clear(&self, _key: Vec<u8>) -> Result<(), HostRejection> {
			Ok(())
		}
		fn chain_connect(&self, _genesis_hash: Vec<u8>) -> Result<Option<u32>, HostRejection> {
			Ok(None)
		}
		fn chain_send(&self, _connection_id: u32, _request: String) -> Result<(), HostRejection> {
			Ok(())
		}
		fn chain_close(&self, _connection_id: u32) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn confirm_user_action(
			&self,
			_review: UserConfirmationReview,
		) -> Result<bool, HostRejection> {
			Ok(false)
		}
		async fn lookup_preimage(&self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
			Ok(None)
		}
		fn current_theme(&self) -> Result<v01::HostThemeSubscribeItem, HostRejection> {
			Ok(v01::HostThemeSubscribeItem {
				name: v01::ThemeName::Default,
				variant: v01::ThemeVariant::Light,
			})
		}
		fn current_locale(&self) -> Result<v01::HostLocaleSubscribeItem, HostRejection> {
			Ok(v01::HostLocaleSubscribeItem { language_tag: "en".to_string() })
		}
		async fn feature_supported(
			&self,
			_request: v01::HostFeatureSupportedRequest,
		) -> Result<bool, HostRejection> {
			Ok(false)
		}

		async fn transaction_extension_versions(
			&self,
		) -> Result<crate::platform::ExtensionVersionMap, HostRejection> {
			Ok(crate::platform::ExtensionVersionMap::default())
		}
		async fn local_storage_read(
			&self,
			_key: String,
		) -> Result<Option<Vec<u8>>, v01::HostLocalStorageReadError> {
			Ok(None)
		}
		async fn local_storage_write(
			&self,
			_key: String,
			_value: Vec<u8>,
		) -> Result<(), v01::HostLocalStorageReadError> {
			Ok(())
		}
		async fn local_storage_clear(
			&self,
			_key: String,
		) -> Result<(), v01::HostLocalStorageReadError> {
			Ok(())
		}
		async fn local_storage_keys(
			&self,
			_prefix: String,
		) -> Result<Vec<String>, v01::HostLocalStorageReadError> {
			Ok(Vec::new())
		}
		async fn clear_product_storage(
			&self,
			_product_id: ProductId,
		) -> Result<(), v01::HostLocalStorageReadError> {
			Ok(())
		}
	}

	let execution = native_product_execution(Arc::new(Noop), "dotli.dot");
	let _first = execution.start_ws_bridge(0).expect("first start must succeed");
	let err = execution.start_ws_bridge(0).expect_err("second start must error");
	std::assert_matches!(err, WsBridgeStartError::AlreadyRunning);
	execution.stop_ws_bridge();
}

/// A permission callback suspends while awaiting the user's decision and
/// holds no executor worker, so an unrelated request on the same
/// connection still round-trips while the decision is pending.
#[test]
fn pending_permission_decision_does_not_stall_bridge() {
	use std::sync::atomic::{AtomicBool, Ordering};

	use futures::SinkExt;
	use parity_scale_codec::Decode;
	use tokio_tungstenite::tungstenite::Message as WsMessage;

	use crate::frame::{Payload, ProtocolMessage, request_ids};

	/// `device_permission` stays pending until the test sends on
	/// `release`; every other callback is a trivial success.
	struct GatedPermissionCallbacks {
		permission_entered: Arc<AtomicBool>,
		release: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<()>>,
	}

	#[async_trait::async_trait]
	impl HostCallbacks for GatedPermissionCallbacks {
		async fn confirm_permission(
			&self,
			_review: UserConfirmationReview,
		) -> Result<PermissionDecision, HostRejection> {
			Ok(PermissionDecision::Deny)
		}

		fn on_core_log(&self, _marker: String, _detail: String) {}

		fn on_core_event(&self, _marker: String, _attributes: Vec<crate::logging::CoreAttribute>) {}
		fn worker_crashing(&self, _product_id: ProductId, _crashes: u32) {}
		fn durable_work_changed(&self, _pending: bool) {}
		fn device_paired(&self, _device: PairedSsoPeer) {}
		async fn current_installation(&self) -> Result<Vec<u8>, HostRejection> {
			Ok(vec![0; 32])
		}
		async fn encrypted_storage_read(
			&self,
			_key: Vec<u8>,
		) -> Result<Option<Vec<u8>>, HostRejection> {
			Ok(None)
		}
		async fn encrypted_storage_write(
			&self,
			_key: Vec<u8>,
			_value: Vec<u8>,
		) -> Result<(), HostRejection> {
			Ok(())
		}

		async fn encrypted_storage_delete(&self, _key: Vec<u8>) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn navigate_to(&self, _url: String) -> Result<(), v01::HostNavigateToError> {
			Ok(())
		}
		async fn push_notification(
			&self,
			_request: truapi::latest::HostPushNotificationRequest,
		) -> Result<u32, HostRejection> {
			Ok(0)
		}
		fn cancel_notification(&self, _id: u32) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn device_permission(
			&self,
			_product: ProductExecutionConfig,
			_request: v01::HostDevicePermissionRequest,
		) -> Result<PermissionDecision, HostRejection> {
			self.permission_entered.store(true, Ordering::SeqCst);
			self.release.lock().await.recv().await.expect("release signal");
			Ok(PermissionDecision::AllowAlways)
		}
		async fn device_permission_status(
			&self,
			_request: v01::HostDevicePermissionRequest,
		) -> Result<DevicePermissionStatus, HostRejection> {
			Ok(DevicePermissionStatus::NotApplicable)
		}
		async fn set_expanded_card_covered(
			&self,
			_covered: bool,
		) -> Result<crate::platform::ExpandedCardCoverOutcome, HostRejection> {
			Ok(crate::platform::ExpandedCardCoverOutcome::Unsupported)
		}
		async fn turn_expanded_card(
			&self,
			_side: truapi::latest::PocketCardSide,
		) -> Result<crate::platform::ExpandedCardTurnOutcome, HostRejection> {
			Ok(crate::platform::ExpandedCardTurnOutcome::Unsupported)
		}
		async fn remote_permission(
			&self,
			_product: ProductExecutionConfig,
			_request: v01::RemotePermission,
		) -> Result<PermissionDecision, HostRejection> {
			Ok(PermissionDecision::Deny)
		}
		fn auth_state_changed(&self, _state: AuthState) {}
		async fn core_storage_read(&self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
			Ok(None)
		}
		async fn core_storage_write(
			&self,
			_key: Vec<u8>,
			_value: Vec<u8>,
		) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn core_storage_clear(&self, _key: Vec<u8>) -> Result<(), HostRejection> {
			Ok(())
		}
		fn chain_connect(&self, _genesis_hash: Vec<u8>) -> Result<Option<u32>, HostRejection> {
			Ok(None)
		}
		fn chain_send(&self, _connection_id: u32, _request: String) -> Result<(), HostRejection> {
			Ok(())
		}
		fn chain_close(&self, _connection_id: u32) -> Result<(), HostRejection> {
			Ok(())
		}
		async fn confirm_user_action(
			&self,
			_review: UserConfirmationReview,
		) -> Result<bool, HostRejection> {
			Ok(false)
		}
		async fn lookup_preimage(&self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
			Ok(None)
		}
		fn current_theme(&self) -> Result<v01::HostThemeSubscribeItem, HostRejection> {
			Ok(v01::HostThemeSubscribeItem {
				name: v01::ThemeName::Default,
				variant: v01::ThemeVariant::Light,
			})
		}
		fn current_locale(&self) -> Result<v01::HostLocaleSubscribeItem, HostRejection> {
			Ok(v01::HostLocaleSubscribeItem { language_tag: "en".to_string() })
		}
		async fn feature_supported(
			&self,
			_request: v01::HostFeatureSupportedRequest,
		) -> Result<bool, HostRejection> {
			Ok(true)
		}

		async fn transaction_extension_versions(
			&self,
		) -> Result<crate::platform::ExtensionVersionMap, HostRejection> {
			Ok(crate::platform::ExtensionVersionMap::default())
		}
		async fn local_storage_read(
			&self,
			_key: String,
		) -> Result<Option<Vec<u8>>, v01::HostLocalStorageReadError> {
			Ok(None)
		}
		async fn local_storage_write(
			&self,
			_key: String,
			_value: Vec<u8>,
		) -> Result<(), v01::HostLocalStorageReadError> {
			Ok(())
		}
		async fn local_storage_clear(
			&self,
			_key: String,
		) -> Result<(), v01::HostLocalStorageReadError> {
			Ok(())
		}
		async fn local_storage_keys(
			&self,
			_prefix: String,
		) -> Result<Vec<String>, v01::HostLocalStorageReadError> {
			Ok(Vec::new())
		}
		async fn clear_product_storage(
			&self,
			_product_id: ProductId,
		) -> Result<(), v01::HostLocalStorageReadError> {
			Ok(())
		}
	}

	let (release_tx, release_rx) = tokio::sync::mpsc::channel::<()>(1);
	let permission_entered = Arc::new(AtomicBool::new(false));
	let execution = native_product_execution(
		Arc::new(GatedPermissionCallbacks {
			permission_entered: permission_entered.clone(),
			release: tokio::sync::Mutex::new(release_rx),
		}),
		"dotli.dot",
	);
	let endpoint = execution.start_ws_bridge(0).expect("start bridge");
	let url = format!("ws://127.0.0.1:{}/?t={}", endpoint.port, endpoint.token);

	let rt = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("test runtime");

	let permission_ids =
		request_ids("permissions_request_device_permission").expect("known request method");
	let feature_ids = request_ids("system_feature_supported").expect("known request method");
	let (feature_response, permission_response) = rt.block_on(async {
		let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("dial");

		let permission_value = truapi::versioned::permissions::HostDevicePermissionRequest::V1(
			v01::HostDevicePermissionRequest::Camera,
		)
		.encode();
		let permission_frame = ProtocolMessage {
			request_id: "p:permission".into(),
			payload: Payload {
				trait_id: permission_ids.trait_id,
				method_id: permission_ids.method_id,
				message_type: crate::frame::MESSAGE_TYPE_REQUEST,
				value: permission_value,
			},
		};
		ws.send(WsMessage::Binary(permission_frame.encode()))
			.await
			.expect("send device permission");

		// Wait until the permission callback is blocked on the decision.
		for _ in 0..1000 {
			if permission_entered.load(Ordering::SeqCst) {
				break;
			}
			tokio::time::sleep(std::time::Duration::from_millis(5)).await;
		}
		assert!(permission_entered.load(Ordering::SeqCst), "permission callback was not invoked");

		let feature_value = truapi::versioned::system::HostFeatureSupportedRequest::V1(
			v01::HostFeatureSupportedRequest::Chain { genesis_hash: vec![0u8; 32] },
		)
		.encode();
		let feature_frame = ProtocolMessage {
			request_id: "p:feature".into(),
			payload: Payload {
				trait_id: feature_ids.trait_id,
				method_id: feature_ids.method_id,
				message_type: crate::frame::MESSAGE_TYPE_REQUEST,
				value: feature_value,
			},
		};
		ws.send(WsMessage::Binary(feature_frame.encode()))
			.await
			.expect("send feature_supported");

		let feature_response = tokio::time::timeout(std::time::Duration::from_secs(10), async {
			loop {
				match ws.next().await {
					Some(Ok(WsMessage::Binary(bytes))) => {
						break ProtocolMessage::decode(&mut &bytes[..]).expect("decode response");
					},
					Some(Ok(_)) => continue,
					Some(Err(err)) => panic!("ws error: {err}"),
					None => panic!("connection closed before response"),
				}
			}
		})
		.await
		.expect("feature_supported must answer while the permission decision is pending");

		release_tx.send(()).await.expect("release permission callback");
		let permission_response = tokio::time::timeout(std::time::Duration::from_secs(10), async {
			loop {
				match ws.next().await {
					Some(Ok(WsMessage::Binary(bytes))) => {
						break ProtocolMessage::decode(&mut &bytes[..]).expect("decode response");
					},
					Some(Ok(_)) => continue,
					Some(Err(err)) => panic!("ws error: {err}"),
					None => panic!("connection closed before response"),
				}
			}
		})
		.await
		.expect("released permission must answer");

		(feature_response, permission_response)
	});

	assert_eq!(feature_response.request_id, "p:feature");
	assert_eq!(feature_response.payload.trait_id, feature_ids.trait_id);
	assert_eq!(feature_response.payload.method_id, feature_ids.method_id);

	assert_eq!(permission_response.request_id, "p:permission");
	assert_eq!(permission_response.payload.trait_id, permission_ids.trait_id);
	assert_eq!(permission_response.payload.method_id, permission_ids.method_id);
	assert_eq!(permission_response.payload.message_type, crate::frame::MESSAGE_TYPE_RESPONSE);
	let expected_permission: Result<
		truapi::versioned::permissions::HostDevicePermissionResponse,
		truapi::CallError<truapi::versioned::permissions::HostDevicePermissionError>,
	> = Ok(truapi::versioned::permissions::HostDevicePermissionResponse::V1(
		v01::HostDevicePermissionResponse { granted: true },
	));
	assert_eq!(permission_response.payload.value, expected_permission.encode());

	execution.stop_ws_bridge();
}

#[test]
fn closing_an_execution_releases_its_callbacks_while_the_host_lives() {
	let host = native_host_runtime_no_session();
	let callbacks = Arc::new(EventCallbacks::new());
	let weak_callbacks = Arc::downgrade(&callbacks);
	let execution = open_app(&host, callbacks, "first.dot");
	execution.start_ws_bridge(0).expect("start bridge");

	execution.shutdown();
	drop(execution);

	assert!(
		weak_callbacks.upgrade().is_none(),
		"the listener must not retain a closed execution's callbacks"
	);
	drop(host);
}

/// Creating a host installs the core's log sink, and the marker the core
/// raises through tracing on the way up proves the layer that forwards marked
/// targets actually reaches a host. Raised at `INFO`, below the console floor,
/// because a host's log must not depend on anyone lowering the trace level.
///
/// The sink is process-wide and nothing makes installing it atomic with the
/// marker, so another test's host can take it in between and collect this
/// one's line. That is retried rather than serialised: a sink that does not
/// route misses every attempt, which is the regression worth catching.
#[test]
fn starting_a_host_proves_the_core_log_channel_reaches_it() {
	let mut last = Vec::new();
	for _ in 0..8 {
		let callbacks = Arc::new(EventCallbacks::new());
		let host = native_host_runtime(callbacks.clone(), native_host_runtime_config());
		let seen = callbacks.logs.lock().expect("logs mutex poisoned").clone();
		drop(host);
		if seen.iter().any(|(marker, _)| marker == "truapi.core.started") {
			return;
		}
		last = seen;
	}
	panic!("the core's start marker never reached the host: {last:?}");
}

/// The core's log sink must not be what keeps a host alive. It is process-wide
/// and nothing clears it, so a strong handle would pin a torn-down host's
/// object graph and go on delivering into it.
#[test]
fn the_core_log_sink_does_not_retain_a_dropped_host() {
	let callbacks = Arc::new(EventCallbacks::new());
	let weak = Arc::downgrade(&callbacks);
	let host = native_host_runtime(callbacks.clone(), native_host_runtime_config());

	drop(host);
	drop(callbacks);

	// Tests share the native executor, so a task still draining can hold the
	// last strong handle for a moment. A sink holding one never lets go.
	crate::test_support::wait_until(
		|| weak.upgrade().is_none(),
		"the core log sink retained the host's callbacks",
	);
}

/// A host that fails to start must not take the running host's log with it.
/// The sink is process-wide and its registration clears the slot as it drops,
/// so it is installed only once this runtime is certain to exist.
#[test]
fn a_failed_host_start_leaves_the_running_host_logging() {
	let callbacks = Arc::new(EventCallbacks::new());
	let host = native_host_runtime(callbacks.clone(), native_host_runtime_config());

	let mut doomed = native_host_runtime_config();
	doomed.database_directory = "/truapi-probe-that-cannot-be-opened".to_string();
	let failed = NativeTrUApiHostRuntime::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		doomed,
		no_workers(),
	);
	assert!(failed.is_err(), "the probe config was supposed to fail");

	assert!(
		crate::logging::host_sink_installed(),
		"a host that failed to start cleared the running host's sink",
	);
	drop(host);
}

#[test]
fn bridge_logs_follow_the_host_and_authenticated_execution() {
	use futures::SinkExt;
	use tokio_tungstenite::tungstenite::Message as WsMessage;

	let callbacks = [
		Arc::new(EventCallbacks::new()),
		Arc::new(EventCallbacks::new()),
		Arc::new(EventCallbacks::new()),
	];
	let host = native_host_runtime(callbacks[0].clone(), native_host_runtime_config());
	let executions = [(1, "first.dot"), (2, "second.dot")]
		.map(|(index, product_id)| open_app(&host, callbacks[index].clone(), product_id));
	executions[0].start_ws_bridge(0).expect("start first");
	let endpoint = executions[1].start_ws_bridge(0).expect("start second");
	let client = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("client runtime");
	let socket = client.block_on(async {
		let (mut socket, _) = tokio_tungstenite::connect_async(format!(
			"ws://127.0.0.1:{}/?t={}",
			endpoint.port, endpoint.token
		))
		.await
		.expect("connect second");
		socket.send(WsMessage::Text("ignored".into())).await.expect("send text");
		socket
	});
	crate::test_support::wait_until(
		|| {
			callbacks.iter().any(|callbacks| {
				callbacks
					.events
					.lock()
					.expect("events mutex poisoned")
					.iter()
					.any(|(marker, _)| marker == "truapi.ws_bridge.text_frame_ignored")
			})
		},
		"connection did not process the text frame",
	);
	let raised = callbacks.map(|callbacks| {
		callbacks
			.events
			.lock()
			.expect("events mutex poisoned")
			.iter()
			.map(|(marker, _)| marker.clone())
			.filter(|marker| marker.starts_with("truapi.ws_bridge."))
			.collect::<Vec<_>>()
	});
	assert_eq!(
		raised,
		[
			vec!["truapi.ws_bridge.started"],
			vec![],
			vec!["truapi.ws_bridge.connection_open", "truapi.ws_bridge.text_frame_ignored"],
		]
	);
	drop(socket);
}

#[test]
fn two_executions_share_one_bridge_through_the_native_api() {
	use futures::SinkExt;
	use parity_scale_codec::Decode;
	use tokio_tungstenite::tungstenite::Message as WsMessage;
	use truapi::versioned::system::HostFeatureSupportedRequest;

	use crate::frame::{Payload, ProtocolMessage, request_ids};

	let chat_host = Arc::new(EventCallbacks::new());
	let (host, _claim, chat) = claimed_worker(
		native_host_runtime_config(),
		"shared.dot",
		chat_host.clone(),
		Some(chat_host),
	);
	let app = open_app(&host, Arc::new(EventCallbacks::new()), "shared.dot");
	let app_endpoint = app.start_ws_bridge(0).expect("start app bridge");
	let chat_endpoint = chat.start_ws_bridge(0).expect("start chat bridge");
	assert_eq!(
		app_endpoint.port, chat_endpoint.port,
		"both executions must share the one listener port"
	);
	assert_ne!(app_endpoint.token, chat_endpoint.token, "each execution must get its own token");

	let feature_ids = request_ids("system_feature_supported").expect("known request method");
	let round_trip = |request_id: &str| ProtocolMessage {
		request_id: request_id.into(),
		payload: Payload {
			trait_id: feature_ids.trait_id,
			method_id: feature_ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_REQUEST,
			value: HostFeatureSupportedRequest::V1(v01::HostFeatureSupportedRequest::Chain {
				genesis_hash: vec![0u8; 32],
			})
			.encode(),
		},
	};
	async fn answer<S>(ws: &mut S) -> ProtocolMessage
	where
		S: futures::Stream<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>> + Unpin,
	{
		tokio::time::timeout(std::time::Duration::from_secs(10), async {
			loop {
				match ws.next().await {
					Some(Ok(WsMessage::Binary(bytes))) => {
						break ProtocolMessage::decode(&mut &bytes[..]).expect("decode response");
					},
					Some(Ok(_)) => continue,
					Some(Err(err)) => panic!("ws error: {err}"),
					None => panic!("connection closed before response"),
				}
			}
		})
		.await
		.expect("must answer")
	}

	let rt = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("test runtime");

	rt.block_on(async {
		let app_url = format!("ws://127.0.0.1:{}/?t={}", app_endpoint.port, app_endpoint.token);
		let chat_url = format!("ws://127.0.0.1:{}/?t={}", chat_endpoint.port, chat_endpoint.token);

		let (mut app_ws, _) = tokio_tungstenite::connect_async(&app_url).await.expect("app dial");
		let (mut chat_ws, _) =
			tokio_tungstenite::connect_async(&chat_url).await.expect("chat dial");

		app_ws
			.send(WsMessage::Binary(round_trip("app:1").encode()))
			.await
			.expect("send on app connection");
		assert_eq!(answer(&mut app_ws).await.request_id, "app:1");

		chat_ws
			.send(WsMessage::Binary(round_trip("chat:1").encode()))
			.await
			.expect("send on chat connection");
		assert_eq!(answer(&mut chat_ws).await.request_id, "chat:1");

		app.stop_ws_bridge();

		chat_ws
			.send(WsMessage::Binary(round_trip("chat:2").encode()))
			.await
			.expect("send on chat connection after App stops");
		assert_eq!(
			answer(&mut chat_ws).await.request_id,
			"chat:2",
			"Chat's connection must keep answering after a sibling execution stops"
		);

		assert!(
			tokio_tungstenite::connect_async(&app_url).await.is_err(),
			"a revoked token must not still be accepted"
		);

		chat.stop_ws_bridge();
	});
}

pub fn native_host_runtime_no_session() -> Arc<NativeTrUApiHostRuntime> {
	let mut config = native_host_runtime_config();
	config.local_session_secret = None;
	config.local_session_lite_username = None;
	native_host_runtime(Arc::new(EventCallbacks::new()), config)
}

#[test]
fn native_sso_binding_verifies_transport_and_retains_its_activation() {
	use crate::{
		host_internal::sso_messages::{
			ProductSubtreeRequest, RemoteMessage, RemoteMessageData, Response, v1,
		},
		host_logic::root_entropy::RootEntropy,
	};
	use parity_scale_codec::Encode;

	let entropy = [7; 32];
	let root_entropy = RootEntropy::new(entropy);
	let statement = root_entropy.derive_identity_keypair("dot").unwrap().public.to_bytes();
	let (_, encryption) = root_entropy.derive_x25519_keypair(b"sso");
	assert!(
		native_host_runtime_no_session()
			.open_sso_service(statement, encryption)
			.is_err()
	);
	for replacement in [vec![8; 32], entropy.to_vec()] {
		let runtime =
			native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());
		assert_eq!(
			(
				runtime.open_sso_service([0; 32], encryption).is_err(),
				runtime.open_sso_service(statement, [0; 32]).is_err(),
			),
			(true, true),
		);
		let service = runtime.open_sso_service(statement, encryption).unwrap();
		let request = RemoteMessage::request(
			"subtree".to_string(),
			ProductSubtreeRequest { product_id: ProductId::for_test("browse.dot") },
		)
		.encode();
		let response = |payload| SsoRequestOutcome::Response {
			message: RemoteMessage {
				message_id: "subtree:response".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::ProductSubtreeResponse(Response {
					responding_to: "subtree".to_string(),
					payload,
				})),
			}
			.encode(),
		};
		let public_key = root_entropy
			.derive_product_subtree_keypair(&ProductId::for_test("browse.dot"))
			.unwrap()
			.public
			.to_bytes();
		assert_eq!(
			futures::executor::block_on(service.handle_sso_request(request.clone())).unwrap(),
			response(Ok(public_key))
		);
		let other_peer = runtime.open_sso_service(statement, encryption).unwrap();
		let cancel = RemoteMessage {
			message_id: "cancel".to_string(),
			data: RemoteMessageData::V1(v1::RemoteMessage::Cancel(
				crate::host_internal::sso_messages::Withdrawal {
					message_id: "subtree".to_string(),
				},
			)),
		}
		.encode();
		assert_eq!(service.handle_sso_control(cancel).unwrap(), Some(SsoRequestOutcome::Ignored));
		assert_eq!(
			futures::executor::block_on(other_peer.handle_sso_request(request.clone())).unwrap(),
			response(Ok(public_key))
		);
		assert_eq!(
			futures::executor::block_on(service.handle_sso_request(request.clone())).unwrap(),
			SsoRequestOutcome::Ignored
		);
		assert_eq!(service.handle_sso_control(request.clone()).unwrap(), None);
		assert!(futures::executor::block_on(service.handle_sso_request(vec![0xff; 3])).is_err());
		assert!(service.handle_sso_control(vec![0xff; 3]).is_err());
		let response_variant = RemoteMessage {
			message_id: "response".to_string(),
			data: RemoteMessageData::V1(v1::RemoteMessage::ProductSubtreeResponse(Response {
				responding_to: "subtree".to_string(),
				payload: Ok(public_key),
			})),
		}
		.encode();
		assert_eq!(
			futures::executor::block_on(service.handle_sso_request(response_variant)).unwrap(),
			SsoRequestOutcome::Ignored
		);
		let disconnected = RemoteMessage {
			message_id: "disconnect".to_string(),
			data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
		}
		.encode();
		assert_eq!(
			futures::executor::block_on(service.handle_sso_request(disconnected)).unwrap(),
			SsoRequestOutcome::Disconnected
		);
		runtime.activate_local_session(replacement, None).unwrap();
		assert_eq!(
			futures::executor::block_on(service.handle_sso_request(request)).unwrap(),
			response(Err("signing host session is not active".to_string()))
		);
	}
}

#[test]
fn prepare_disconnect_request_round_trips_with_fresh_ids() {
	use crate::host_internal::sso_messages::{RemoteMessage, RemoteMessageData, v1};
	use parity_scale_codec::Decode;
	let runtime = native_host_runtime_no_session();
	let bytes = runtime.prepare_disconnect_request();
	let message = RemoteMessage::decode(&mut bytes.as_slice()).expect("valid encoding");
	assert_eq!(message.message_id.len(), 8, "opaque nanoid message id");
	std::assert_matches!(message.data, RemoteMessageData::V1(v1::RemoteMessage::Disconnected));
	let second = RemoteMessage::decode(&mut runtime.prepare_disconnect_request().as_slice())
		.expect("valid encoding");
	assert_ne!(message.message_id, second.message_id, "each disconnect message carries its own id");
}

#[test]
fn bytes32_widens_to_plain_bytes_on_the_wire() {
	let mut buf = Vec::new();
	<Bytes32 as uniffi::Lower<truapi::UniFfiTag>>::write([7; 32], &mut buf);
	assert_eq!(buf[..4], 32i32.to_be_bytes());
	assert_eq!(buf[4..], [7; 32]);
}

#[test]
fn bytes32_lift_rejects_wrong_length() {
	let mut buf = Vec::new();
	<Vec<u8> as uniffi::Lower<crate::UniFfiTag>>::write(vec![7; 31], &mut buf);
	assert!(<Bytes32 as uniffi::Lift<truapi::UniFfiTag>>::try_read(&mut buf.as_slice()).is_err());
}

#[test]
fn bytes32_fields_survive_the_ffi_roundtrip() {
	let review =
		UserConfirmationReview::CreateTransaction(CreateTransactionReview::LegacyAccount {
			account: LegacySigningAccount::Identity,
			payload: LegacyAccountTxPayload {
				signer: [13; 32],
				genesis_hash: [14; 32],
				call_data: vec![15],
				extensions: vec![],
				tx_ext_version: 0,
			},
		});

	let mut buf = Vec::new();
	<UserConfirmationReview as uniffi::Lower<crate::UniFfiTag>>::write(review.clone(), &mut buf);
	let lifted =
		<UserConfirmationReview as uniffi::Lift<crate::UniFfiTag>>::try_read(&mut buf.as_slice())
			.expect("review must lift back");
	assert_eq!(lifted, review);
}

#[test]
fn native_remote_authorization_uses_the_execution_permission_callback() {
	for (answer, granted) in [
		(Ok(PermissionDecision::AllowAlways), true),
		(Ok(PermissionDecision::Deny), false),
		(Err(HostRejection::Rejected { reason: "permission UI unavailable".to_string() }), false),
	] {
		let callbacks =
			Arc::new(EventCallbacks { remote_permission_result: answer, ..EventCallbacks::new() });
		let (_host, _claim, execution) =
			claimed_worker(native_host_runtime_config(), "fetch.dot", callbacks.clone(), None);
		let request = truapi::latest::RemotePermissionRequest {
			permission: truapi::latest::RemotePermission::Remote {
				domains: vec!["api.example.com".to_string()],
			},
		};
		let response =
			futures::executor::block_on(execution.authorize_remote_permission(request)).unwrap();
		assert_eq!(
			(response, callbacks.remote_permission_products.lock().unwrap().clone()),
			(granted, vec![(ProductId::for_test("fetch.dot"), ExecutableKind::Worker)]),
		);
	}
}

#[test]
fn native_permission_confirmation_preserves_consent_lifetime() {
	futures::executor::block_on(async {
		for decision in [
			PermissionDecision::AllowOnce,
			PermissionDecision::AllowAlways,
			PermissionDecision::Deny,
		] {
			let platform = CallbackPlatform {
				callbacks: Arc::new(EventCallbacks {
					permission_confirmation_result: decision,
					..EventCallbacks::new()
				}),
				events: Arc::default(),
				storage_events: Arc::default(),
			};
			let review = UserConfirmationReview::IdentityDisclosure(
				crate::platform::IdentityDisclosureReview {
					product_id: crate::platform::ProductId::for_test("product.dot"),
				},
			);
			assert_eq!(
				(
					platform.confirm_permission(review.clone()).await.unwrap(),
					platform.confirm_user_action(review).await.unwrap(),
				),
				(decision, false),
			);
		}
	});
}

#[test]
fn native_remote_authorization_reuses_stored_product_decisions() {
	for (decision, granted) in
		[(PermissionDecision::AllowAlways, true), (PermissionDecision::Deny, false)]
	{
		let callbacks = Arc::new(EventCallbacks {
			remote_permission_result: Ok(decision),
			..EventCallbacks::new()
		});
		let host = native_host_runtime(callbacks.clone(), native_host_runtime_config());
		let open = |product_id| open_app(&host, callbacks.clone(), product_id);
		let first_execution = open("fetch.dot");
		let next_execution = open("fetch.dot");
		let other_product = open("other.dot");
		let request = truapi::latest::RemotePermissionRequest {
			permission: truapi::latest::RemotePermission::Remote {
				domains: vec!["api.example.com".to_string()],
			},
		};
		futures::executor::block_on(async {
			let first = first_execution.authorize_remote_permission(request.clone()).await.unwrap();
			let next = next_execution.authorize_remote_permission(request.clone()).await.unwrap();
			let prompts_for_product = callbacks.remote_permission_calls.load(Ordering::SeqCst);
			let other = other_product.authorize_remote_permission(request).await.unwrap();
			assert_eq!(
				(
					first,
					next,
					prompts_for_product,
					other,
					callbacks.remote_permission_calls.load(Ordering::SeqCst),
				),
				(granted, granted, 1, granted, 2),
			);
		});
	}
}

#[test]
fn native_remote_authorization_rejects_closed_and_closing_executions() {
	for pending in [false, true] {
		let (reply, response) = futures::channel::oneshot::channel();
		let callbacks = Arc::new(EventCallbacks {
			remote_permission_reply: Mutex::new(Some(response)),
			..EventCallbacks::new()
		});
		let host = native_host_runtime(callbacks.clone(), native_host_runtime_config());
		let execution = open_app(&host, callbacks.clone(), "fetch.dot");
		futures::executor::block_on(async {
			let request =
				execution.authorize_remote_permission(truapi::latest::RemotePermissionRequest {
					permission: truapi::latest::RemotePermission::Remote {
						domains: vec!["api.example.com".to_string()],
					},
				});
			futures::pin_mut!(request);
			if pending {
				assert!(futures::poll!(&mut request).is_pending());
			}
			execution.shutdown();
			reply.send(Ok(PermissionDecision::AllowOnce)).unwrap();
			assert_eq!(
				(
					request.await.err().map(|error| error.to_string()),
					callbacks.remote_permission_calls.load(Ordering::SeqCst),
				),
				(Some("product execution is closed".to_string()), usize::from(pending)),
			);
		});
	}
}

/// Drives the whole native chain for a status read: foreign callback,
/// `CallbackPlatform`, the per-execution connection adapters, and the
/// permission service. Nothing else covers that path, and the adapter is
/// per execution rather than per host runtime, so a host-level installer
/// would silently answer from the wrong object.
#[test]
fn a_native_status_read_follows_the_os_gate() {
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());
	let execution = open_app(
		&host,
		Arc::new(EventCallbacks::refusing(latest::HostDevicePermissionRequest::Camera)),
		"gated.dot",
	);

	let camera = futures::executor::block_on(execution.permission_authorization_status(
		PermissionAuthorizationRequest::Device(v01::HostDevicePermissionRequest::Camera),
	))
	.expect("status read");
	let microphone = futures::executor::block_on(execution.permission_authorization_status(
		PermissionAuthorizationRequest::Device(v01::HostDevicePermissionRequest::Microphone),
	))
	.expect("status read");

	// Camera is refused by the OS; the microphone has no OS gate and no
	// stored decision, so its question is still open.
	assert_eq!(
		(camera, microphone),
		(PermissionAuthorizationStatus::Denied, PermissionAuthorizationStatus::NotDetermined,)
	);
}

/// A face a real product ships, kept here as well as in the iOS host so the
/// reader is measured against the protocol shape rather than against what
/// this code happens to accept. One is enough for that, and the hosts keep
/// the rest of the conformance set.
#[test]
fn reads_the_card_faces_the_hosts_conform_to() {
	let json = std::fs::read_to_string(format!(
		"{}/tests/fixtures/pocket_faces/devicehood.json",
		env!("CARGO_MANIFEST_DIR")
	))
	.expect("fixture");

	let node = parse_renderer_node_json(json).expect("devicehood must read as a renderer tree");

	std::assert_matches!(node, latest::RendererNode::Column { .. });
}

/// Face files spell an inline image's bytes as the generated client does, a
/// `0x` hex string, so a face written by hand and one written by the SDK read alike.
#[test]
fn reads_an_inline_image_from_hex() {
	let image = |value: &str| {
		format!(
			r#"{{"tag":"Image","value":{{"modifiers":[],"props":{{"source":{{"tag":"Inline","value":"{value}"}}}}}}}}"#
		)
	};

	assert_eq!(
		parse_renderer_node_json(image("0x89504e470d0a1a0a")).expect("hex reads"),
		latest::RendererNode::Image {
			modifiers: Vec::new(),
			props: latest::ImageProps {
				source: latest::ImageSource::Inline(b"\x89PNG\r\n\x1a\n".to_vec()),
				fit: None,
			},
		}
	);
	assert!(parse_renderer_node_json(image("not hex")).is_err());
	assert!(parse_renderer_node_json(image("89504e47")).is_err());
}

/// A face file reaches every host through this reader, so a refused inline
/// image is emptied here once, and still takes its place as empty space.
#[test]
fn a_face_file_reads_with_refused_inline_image_bytes_emptied() {
	let svg = "0x3c7376672f3e";
	let json = format!(
		r#"{{"tag":"Image","value":{{"modifiers":[],"props":{{"source":{{"tag":"Inline","value":"{svg}"}}}}}}}}"#
	);

	assert_eq!(
		parse_renderer_node_json(json).expect("the face reads"),
		latest::RendererNode::Image {
			modifiers: Vec::new(),
			props: latest::ImageProps {
				source: latest::ImageSource::Inline(Vec::new()),
				fit: None
			},
		}
	);
}

/// The bridge drops a log whose target is not in the marker table, so an
/// expanded card call logged under any other name is never seen.
#[test]
fn expanded_card_calls_log_registered_markers() {
	let (callbacks, _events, platform) = event_platform();

	futures::executor::block_on(async {
		let _ = crate::platform::ExpandedCardHost::set_expanded_card_covered(&platform, true).await;
		let _ = crate::platform::ExpandedCardHost::turn_expanded_card(
			&platform,
			truapi::latest::PocketCardSide::Back,
		)
		.await;
	});

	let classes: Vec<_> = callbacks
		.logs
		.lock()
		.expect("logs mutex poisoned")
		.iter()
		.map(|(target, _)| markers::class_of(target))
		.collect();
	assert_eq!(classes, vec![Some(markers::MarkerClass::Local); 2]);
}

/// `depth` boxes around an empty node, three brackets per box.
fn nested_boxes(depth: usize) -> String {
	let mut json = String::new();
	for _ in 0..depth {
		json.push_str(r#"{"tag":"Box","value":{"modifiers":[],"props":{},"children":["#);
	}
	json.push_str(r#"{"tag":"Nil"}"#);
	for _ in 0..depth {
		json.push_str("]}}");
	}
	json
}

/// A face deeper than the core will carry is refused rather than half-read,
/// so no host draws one it could not read back.
#[test]
fn refuses_a_face_deeper_than_the_core_carries() {
	assert!(parse_renderer_node_json(nested_boxes(MAX_FACE_DEPTH as usize)).is_ok());
	std::assert_matches!(
		parse_renderer_node_json(nested_boxes(MAX_FACE_DEPTH as usize + 1)),
		Err(NativeRendererError::TooDeep { .. })
	);
}

/// `children` wrapped in a `Materials` node with one layer, in the shape the
/// generated client writes: the ID as hex, numbers as their bit patterns.
fn materials_around(material_hex: &str, children: &str) -> String {
	format!(
		r#"{{"tag":"Materials","value":{{"props":{{"layers":[{{"material":"0x{material_hex}","args":[{{"tag":"Float","value":1069547520}},{{"tag":"Vec2","value":[1,2]}},{{"tag":"SamplerFloat","value":{{"tag":"Noise"}}}},{{"tag":"SamplerVec4","value":{{"tag":"Source","value":{{"tag":"Archive","value":"mask.png"}}}}}}]}}]}},"children":[{children}]}}}}"#
	)
}

#[test]
fn reads_a_materials_node_as_the_client_writes_it() {
	let json = materials_around(&"07".repeat(32), r#"{"tag":"Nil"}"#);

	assert_eq!(
		parse_renderer_node_json(json).expect("a materials face reads"),
		latest::RendererNode::Materials {
			props: latest::MaterialsProps {
				layers: vec![latest::MaterialInstance {
					material: [7; 32],
					args: vec![
						latest::Parameter::Float(1.5f32.to_bits()),
						latest::Parameter::Vec2([1, 2]),
						latest::Parameter::SamplerFloat(latest::ImageRef::Noise),
						latest::Parameter::SamplerVec4(latest::ImageRef::Source(
							latest::ImageSource::Archive("mask.png".to_string()),
						)),
					],
				}],
			},
			children: vec![latest::RendererNode::Nil],
		}
	);
}

#[test]
fn refuses_a_material_id_that_is_not_32_bytes() {
	let json = materials_around(&"07".repeat(31), r#"{"tag":"Nil"}"#);

	std::assert_matches!(parse_renderer_node_json(json), Err(NativeRendererError::Malformed { .. }));
}

/// A `Materials` node holds children like any container, so it cannot hide a
/// tree deeper than the core carries.
#[test]
fn counts_depth_through_a_materials_node() {
	let one_too_deep = nested_boxes(MAX_FACE_DEPTH as usize);

	std::assert_matches!(
		parse_renderer_node_json(materials_around(&"07".repeat(32), &one_too_deep)),
		Err(NativeRendererError::TooDeep { .. })
	);
}

/// `boxes` boxes around a `Materials` node with one layer.
fn materials_under_boxes(boxes: usize) -> String {
	let open = r#"{"tag":"Box","value":{"modifiers":[],"props":{},"children":["#.repeat(boxes);
	format!("{open}{}{}", materials_around(&"07".repeat(32), ""), "]}}".repeat(boxes))
}

/// Whatever face the reader accepts reads back after it is kept, layers
/// included, so a host never draws a face it cannot keep.
#[test]
fn the_deepest_face_with_materials_reads_back_once_kept() {
	let layer_levels = 2;
	let deepest =
		parse_renderer_node_json(materials_under_boxes(MAX_FACE_DEPTH as usize - layer_levels))
			.expect("the deepest materials face reads");

	let (_dir, db) = crate::store::open_temporary_core_db();
	let cards = futures::executor::block_on(crate::pocket_cards::PocketCards::open(db, Vec::new()))
		.unwrap();
	let product = ProductId::for_test("loyalty.dot");
	futures::executor::block_on(cards.add(
		product.clone(),
		"stamps".into(),
		"Stamps".into(),
		deepest.clone(),
	))
	.unwrap();
	assert_eq!(
		futures::executor::block_on(cards.face(
			product,
			"stamps".into(),
			truapi::latest::PocketCardSide::Front,
		))
		.unwrap(),
		Some(deepest)
	);
	std::assert_matches!(
		parse_renderer_node_json(materials_under_boxes(MAX_FACE_DEPTH as usize - layer_levels + 1)),
		Err(NativeRendererError::TooDeep { .. })
	);
}

/// A product chooses how deep its preview nests, and a host reads it before
/// the user approved anything, on whatever thread it happens to be on. The
/// deepest face the bracket bound lets through is refused on a thread with
/// less stack than any host gives one, rather than overflowing it and taking
/// the app down.
#[test]
fn a_face_at_the_nesting_bound_is_refused_on_a_small_host_stack() {
	let json = nested_boxes(MAX_FACE_JSON_NESTING as usize / 3);

	let read = std::thread::Builder::new()
		.stack_size(256 * 1024)
		.spawn(move || parse_renderer_node_json(json))
		.expect("host thread starts")
		.join()
		.expect("host thread survives the read");

	std::assert_matches!(read, Err(NativeRendererError::TooDeep { .. }));
}

/// A host that cannot start the reader's thread, short of memory or of
/// threads, gets an error it can show, not a panic, which a release build
/// turns into an abort of the whole app.
#[cfg(target_pointer_width = "64")]
#[test]
fn a_face_reader_that_cannot_start_is_an_error_not_a_crash() {
	let no_thread_has_this_much_stack = 1 << 47;

	std::assert_matches!(
		read_face_on_stack(nested_boxes(1), no_thread_has_this_much_stack),
		Err(NativeRendererError::ReaderUnavailable { .. })
	);
}

/// A title is drawn and an id is addressed, so they cannot share one rule:
/// the emoji below carries a variation selector, which an id may not.
#[test]
fn a_card_title_accepts_what_a_card_id_refuses() {
	assert_eq!(
		screen_pocket_card_title("\u{2615}\u{fe0f} Coffee".to_string()).unwrap(),
		"\u{2615}\u{fe0f} Coffee"
	);
	assert!(screen_pocket_card_id("\u{2615}\u{fe0f} Coffee".to_string()).is_err());
}

/// A host screening a room icon itself gets the answer the core's own
/// `create_room` would give, so a product cannot pass one path and fail the
/// other.
#[test]
fn a_chat_icon_is_screened_as_create_room_screens_it() {
	assert_eq!(screen_chat_icon("  ".to_string()).unwrap(), "");
	assert_eq!(
		screen_chat_icon("data:image/png;base64,iVBORw0KGgo=".to_string()).unwrap(),
		"data:image/png;base64,iVBORw0KGgo="
	);
	assert_eq!(
		screen_chat_icon("https://example.invalid".to_string()).unwrap(),
		"https://example.invalid/"
	);
	assert!(screen_chat_icon("data:image/svg+xml,<svg onload=alert(1)>".to_string()).is_err());
	assert!(screen_chat_icon(format!("data:image/png;base64,{}", "A".repeat(64 * 1024))).is_err());
}

/// Both sides NFC-normalize, so a host that compares raw bytes against what
/// the core stored would miss a card it holds.
#[test]
fn screening_normalizes_and_trims() {
	assert_eq!(screen_pocket_card_id("  cafe\u{301}  ".to_string()).unwrap(), "caf\u{e9}");
	assert!(screen_pocket_card_id("   ".to_string()).is_err());
}

/// A native funding overlay the user starts at once, recording what the
/// core tells it changed and what it could read back when it was shown.
#[derive(Default)]
struct RecordingNativeFunding {
	host: std::sync::OnceLock<std::sync::Weak<NativeTrUApiHostRuntime>>,
	changes: Mutex<Vec<(Option<String>, super::funding_feed::FundingChangeKind)>>,
	/// Whether the overlay could read its options when it was shown.
	options_when_shown: Mutex<Option<bool>>,
}

#[async_trait::async_trait]
impl super::callbacks::NativeFundingCallbacks for RecordingNativeFunding {
	async fn present_funding(
		&self,
		_product_id: Option<ProductId>,
		intent: String,
		_direction: v01::FundingDirection,
		_amount: Option<u128>,
	) -> Result<crate::platform::FundingPresentOutcome, HostRejection> {
		let host = self.host.get().and_then(std::sync::Weak::upgrade).expect("host alive");
		*self.options_when_shown.lock().expect("options mutex poisoned") =
			Some(host.funding_options(intent).is_some());
		Ok(crate::platform::FundingPresentOutcome::Started)
	}

	async fn present_provider_frame(
		&self,
		_provider_id: ProductId,
		_intent: String,
		_target: v01::FundingFrameTarget,
	) -> Result<v01::FundingFrameOutcome, HostRejection> {
		Ok(v01::FundingFrameOutcome::Closed)
	}

	fn close_provider_frame(&self, _provider_id: ProductId, _intent: String) {}

	fn provider_frame_requested(&self, _provider_id: ProductId, _intent: String) {}

	async fn detected_country(&self) -> Option<String> {
		None
	}

	fn funding_changed(
		&self,
		intent: Option<String>,
		kind: super::funding_feed::FundingChangeKind,
	) {
		self.changes.lock().expect("changes mutex poisoned").push((intent, kind));
	}
}

// The host reads funding state back from the runtime once the core says
// what changed: the overlay's options while it is up, then the started
// session and its progress; no resume marker is left while no
// provider works on a session.
#[test]
fn the_host_reads_back_what_the_core_says_changed() {
	use super::funding_feed::FundingChangeKind;
	let config = native_host_runtime_config();
	let database_directory = config.database_directory.clone();
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), config);
	let funding = Arc::new(RecordingNativeFunding::default());
	assert!(funding.host.set(Arc::downgrade(&host)).is_ok());
	assert!(host.set_funding_callbacks(funding.clone()));

	let intent =
		futures::executor::block_on(host.open_funding(v01::FundingDirection::In, Some(1_000)))
			.expect("opened")
			.expect("started");

	let changes = funding.changes.lock().expect("changes mutex poisoned").clone();
	let session = host.funding_session(intent.clone()).expect("session held");
	assert_eq!(
		(
			host.funding_session_open(intent.clone()),
			host.funding_session_open("unknown".to_string())
		),
		(true, false)
	);
	assert_eq!(
		(
			changes.contains(&(Some(intent.clone()), FundingChangeKind::Options)),
			changes.contains(&(Some(intent.clone()), FundingChangeKind::Session)),
			*funding.options_when_shown.lock().expect("options mutex poisoned"),
			host.funding_options(intent.clone()).is_some(),
			session.intent.clone(),
			host.funding_progress(intent.clone()).map(|progress| progress.status),
			host.funding_entries()
				.into_iter()
				.map(|entry| entry.session.intent)
				.collect::<Vec<_>>(),
			host.funding_quotes(intent.clone()).is_some(),
			super::funding_resume_pending(database_directory),
		),
		(
			true,
			true,
			Some(true),
			false,
			intent.clone(),
			Some(session.progress(crate::unix_time::current_unix_millis()).status),
			vec![intent],
			false,
			false,
		)
	);
}

// Funding is available once the configuration offers a provider, and the
// host hears so only when the list really changed, not on each refresh; a
// list that went empty comes back with the next refresh naming it.
#[test]
fn providers_change_is_announced_only_when_the_list_changes() {
	use super::funding_feed::FundingChangeKind;
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());
	let funding = Arc::new(RecordingNativeFunding::default());
	assert!(host.set_funding_callbacks(funding.clone()));
	let configure = |names: &[&str]| {
		host.set_funding_provider_config(names.iter().map(|name| name.to_string()).collect());
		let changes = funding.changes.lock().expect("changes mutex poisoned");
		let announced =
			changes.iter().filter(|change| **change == (None, FundingChangeKind::Providers));
		(announced.count(), host.funding_available())
	};

	assert_eq!(
		(
			host.funding_available(),
			configure(&["ramp"]),
			configure(&["ramp"]),
			configure(&[]),
			configure(&["ramp"])
		),
		(false, (1, true), (1, true), (2, false), (3, true))
	);
}

/// The bridge hands its markers to a host without passing through the global
/// sink, so the table check is applied on that path too.
mod bridge_lines {
	use super::*;
	use crate::{
		logging::{CORE_EVENT_TEXT_MAX_CHARS, CoreAttributeValue, CoreEvent},
		markers,
		native::runtime::forward_bridge_event,
	};

	fn recorded(event: CoreEvent) -> Vec<(String, Vec<crate::logging::CoreAttribute>)> {
		let callbacks = EventCallbacks::new();
		forward_bridge_event(&callbacks, event);
		callbacks.events.lock().expect("events mutex poisoned").clone()
	}

	#[test]
	fn a_listed_marker_reaches_the_host() {
		let events = recorded(
			CoreEvent::new(markers::WS_BRIDGE_RELISTENED).count("port", 1),
		);
		assert_eq!(events.len(), 1);
		assert_eq!(events[0].0, "truapi.ws_bridge.relistened");
		assert_eq!(events[0].1[0].key, "port");
	}

	#[test]
	fn an_unlisted_marker_is_dropped() {
		let invented = markers::Marker {
			target: "truapi.ws_bridge.invented",
			class: markers::MarkerClass::Local,
			carries: &[],
		};
		assert!(recorded(CoreEvent::new(invented)).is_empty());
	}

	#[test]
	fn a_long_attribute_is_capped_on_this_path_too() {
		let chain = "x".repeat(CORE_EVENT_TEXT_MAX_CHARS * 3);
		let events = recorded(
			CoreEvent::new(markers::CHAIN_CALL_FAILED).text("chain", chain),
		);
		assert_eq!(events.len(), 1);
		let CoreAttributeValue::Text { value } = &events[0].1[0].value else {
			panic!("the chain did not arrive as text");
		};
		assert_eq!(value.chars().count(), CORE_EVENT_TEXT_MAX_CHARS);
	}
}

#[test]
fn the_exported_map_holds_every_entry_and_nothing_else() {
	let exported = core_markers();
	assert_eq!(exported.len(), MARKERS.len(), "the exported map lost or gained an entry");
	for marker in MARKERS {
		assert_eq!(
			exported.get(marker.target),
			Some(&marker.class),
			"{} did not survive the crossing",
			marker.target
		);
	}
}

#[test]
fn the_exported_map_keeps_severity_the_hosts_cannot_see_today() {
	let exported = core_markers();
	assert_eq!(
		exported.get(WIRE_UNKNOWN_DISCRIMINANT.target),
		Some(&MarkerClass::Export { severity: Severity::Error })
	);
	assert_eq!(
		exported.get(CHAIN_FOLLOW_BUDGET_REACHED.target),
		Some(&MarkerClass::Export { severity: Severity::Warn })
	);
	assert_eq!(exported.get(NATIVE_PUSH_NOTIFICATION.target), Some(&MarkerClass::Local));
}

struct WorkerBridge {
	_host: Arc<NativeTrUApiHostRuntime>,
	_claim: Arc<crate::WorkerHold>,
	callbacks: Arc<EventCallbacks>,
	execution: Arc<NativeProductExecution>,
	worker: Arc<crate::WorkerExecution>,
	url: String,
}

fn worker_bridge() -> WorkerBridge {
	let callbacks = Arc::new(EventCallbacks::new());
	let config = HostRuntimeConfig {
		local_session_secret: None,
		local_session_lite_username: None,
		..native_host_runtime_config()
	};
	let (host, claim, attempt) = claimed_attempt(config, "draw.dot");
	let execution = attempt
		.open_execution(ExecutionCallbacks { host: callbacks.clone(), chat: None, game: None })
		.expect("open worker execution");
	let worker = worker_calls(&attempt);
	let endpoint = execution.start_ws_bridge(0).expect("start bridge");
	let url = format!("ws://127.0.0.1:{}/?t={}", endpoint.port, endpoint.token);
	WorkerBridge { _host: host, _claim: claim, callbacks, execution, worker, url }
}

struct IgnoredRender;

impl crate::RendererObserver for IgnoredRender {
	fn on_update(&self, _node: truapi::latest::ProductRendererRenderItem) {}

	fn on_complete(&self) {}

	fn on_error(&self, _reason: String) {}
}

fn render_outcome(worker: &crate::WorkerExecution) -> Result<(), crate::ProductRuntimeError> {
	let request = truapi::latest::ProductRendererRenderRequest {
		context: truapi::latest::RenderContext::ChatMessage {
			room_id: "room".into(),
			message_id: "message".into(),
			message_type: "card".into(),
		},
		payload: Vec::new(),
	};
	worker.render(request, Arc::new(IgnoredRender)).map(drop)
}

pub fn bridge_closed_leaving(callbacks: &EventCallbacks, open: u64) -> bool {
	callbacks.events.lock().expect("events mutex poisoned").iter().any(|(marker, attributes)| {
		marker == markers::WS_BRIDGE_CONNECTION_CLOSED.target &&
			attributes.iter().any(|attribute| {
				attribute.key == "open" &&
					attribute.value == crate::logging::CoreAttributeValue::Count { value: open }
			})
	})
}

fn dial_until_rendering(
	client: &tokio::runtime::Runtime,
	url: &str,
	worker: &crate::WorkerExecution,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
	use futures::SinkExt;

	let (mut ws, _) = client.block_on(tokio_tungstenite::connect_async(url)).expect("dial");
	client
		.block_on(ws.send(handshake_frame(truapi::WIRE_CODEC_VERSION)))
		.expect("handshake");
	crate::test_support::wait_until(
		|| render_outcome(worker).is_ok(),
		"the dialled connection never served a render",
	);
	ws
}

/// Cards draw on an early connection after a later one hangs up.
///
/// A worker that reconnects can open several connections and keep an early one.
#[test]
fn render_uses_an_open_connection_when_the_newest_hung_up() {
	let bridge = worker_bridge();
	let client = bridge_test_runtime();
	let _first = dial_until_rendering(&client, &bridge.url, &bridge.worker);

	client.block_on(async {
		let (mut second, _) =
			tokio_tungstenite::connect_async(&bridge.url).await.expect("dial second");
		second.close(None).await.expect("close second");
	});
	crate::test_support::wait_until(
		|| bridge_closed_leaving(&bridge.callbacks, 1),
		"the second connection never closed",
	);

	let outcome = render_outcome(&bridge.worker);
	assert!(outcome.is_ok(), "a connection is still open, got {outcome:?}");
}

/// A product that hung up reads as not connected until it dials back in.
///
/// Hosts wait out `NotConnected` and give up on `Closed`.
#[test]
fn a_product_that_hung_up_reads_as_not_connected_until_one_dials_in() {
	let bridge = worker_bridge();
	let client = bridge_test_runtime();
	let mut first = dial_until_rendering(&client, &bridge.url, &bridge.worker);

	client.block_on(first.close(None)).expect("close first");
	drop(first);
	crate::test_support::wait_until(
		|| matches!(render_outcome(&bridge.worker), Err(crate::ProductRuntimeError::NotConnected)),
		"a hung up product did not read as not connected",
	);

	let _again = dial_until_rendering(&client, &bridge.url, &bridge.worker);
}

/// A stopped bridge and a closed execution give different answers.
///
/// A stopped bridge waits for a new one, while a closed execution never renders
/// again, so the hosts must keep telling them apart.
#[test]
fn a_stopped_bridge_and_a_closed_execution_keep_their_answers() {
	let bridge = worker_bridge();
	let client = bridge_test_runtime();
	let _first = dial_until_rendering(&client, &bridge.url, &bridge.worker);

	bridge.execution.stop_ws_bridge();
	let stopped = render_outcome(&bridge.worker);
	std::assert_matches!(
		stopped, Err(crate::ProductRuntimeError::NotConnected),
		"a stopped bridge answered {stopped:?}"
	);

	bridge.execution.shutdown();
	let closed = render_outcome(&bridge.worker);
	std::assert_matches!(
		closed, Err(crate::ProductRuntimeError::Closed),
		"a closed execution answered {closed:?}"
	);
}

/// Whether the next frame the product reads on `ws` within `wait` starts a render.
async fn next_frame_starts_a_render<S>(ws: &mut S, wait: std::time::Duration) -> bool
where
	S: futures::Stream<
			Item = Result<
				tokio_tungstenite::tungstenite::Message,
				tokio_tungstenite::tungstenite::Error,
			>,
		> + Unpin,
{
	use parity_scale_codec::Decode;
	use tokio_tungstenite::tungstenite::Message as WsMessage;

	use crate::frame::{MESSAGE_TYPE_START, ProtocolMessage, subscription_ids};

	let render = subscription_ids("renderer_render").expect("known subscription");
	match tokio::time::timeout(wait, ws.next()).await {
		Ok(Some(Ok(WsMessage::Binary(bytes)))) => {
			let frame = ProtocolMessage::decode(&mut &bytes[..]).expect("decode frame");
			frame.payload.trait_id == render.trait_id &&
				frame.payload.method_id == render.method_id &&
				frame.payload.message_type == MESSAGE_TYPE_START
		},
		Ok(Some(Ok(_))) | Err(_) => false,
		Ok(Some(Err(error))) => panic!("bridge error: {error}"),
		Ok(None) => panic!("bridge closed"),
	}
}

/// Cards draw on the newest connection that is still open.
///
/// A reconnecting worker dials a new connection while an older one may linger,
/// and only the newest belongs to the worker that is running now.
#[test]
fn render_uses_the_newest_open_connection() {
	let bridge = worker_bridge();
	let client = bridge_test_runtime();
	let _first = dial_until_rendering(&client, &bridge.url, &bridge.worker);

	let (mut second, _) = client
		.block_on(tokio_tungstenite::connect_async(&bridge.url))
		.expect("dial second");
	client
		.block_on(futures::SinkExt::send(&mut second, handshake_frame(truapi::WIRE_CODEC_VERSION)))
		.expect("handshake");
	let reached_second = (0..40).any(|_| {
		let outcome = render_outcome(&bridge.worker);
		assert!(outcome.is_ok(), "both connections are open, got {outcome:?}");
		client
			.block_on(next_frame_starts_a_render(&mut second, std::time::Duration::from_millis(50)))
	});
	assert!(reached_second, "no render reached the newest connection");
}

/// A `renderer_action_subscribe` Start a product sends as `request_id`.
fn start_renderer_actions(request_id: &str) -> tokio_tungstenite::tungstenite::Message {
	use crate::frame::{MESSAGE_TYPE_START, Payload, ProtocolMessage, subscription_ids};

	let ids = subscription_ids("renderer_action_subscribe").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: request_id.into(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: MESSAGE_TYPE_START,
			value: truapi::versioned::renderer::HostRendererActionSubscribeRequest::V1.encode(),
		},
	};
	tokio_tungstenite::tungstenite::Message::Binary(frame.encode())
}

fn card_press(action_id: &str) -> truapi::latest::HostRendererActionSubscribeItem {
	truapi::latest::HostRendererActionSubscribeItem {
		context: truapi::latest::RenderContext::ChatMessage {
			room_id: "room".into(),
			message_id: "message".into(),
			message_type: "card".into(),
		},
		action_id: action_id.into(),
		payload: Vec::new(),
	}
}

/// The action id of the next press subscription `request_id` hears on `ws`,
/// or `None` if none arrives within `wait`.
///
/// Panics when the subscription ends instead.
async fn next_press<S>(ws: &mut S, request_id: &str, wait: std::time::Duration) -> Option<String>
where
	S: futures::Stream<
			Item = Result<
				tokio_tungstenite::tungstenite::Message,
				tokio_tungstenite::tungstenite::Error,
			>,
		> + Unpin,
{
	use parity_scale_codec::Decode;
	use tokio_tungstenite::tungstenite::Message as WsMessage;
	use truapi::versioned::{IntoLatest, renderer::HostRendererActionSubscribeItem};

	use crate::frame::{MESSAGE_TYPE_RECEIVE, ProtocolMessage};

	let press = async {
		loop {
			match ws.next().await {
				Some(Ok(WsMessage::Binary(bytes))) => {
					let frame = ProtocolMessage::decode(&mut &bytes[..]).expect("decode frame");
					if frame.request_id != request_id {
						continue;
					}
					assert_eq!(
						frame.payload.message_type, MESSAGE_TYPE_RECEIVE,
						"the press subscription ended"
					);
					let item =
						HostRendererActionSubscribeItem::decode(&mut &frame.payload.value[..])
							.expect("decode press");
					return item.into_latest().action_id;
				},
				Some(Ok(_)) => {},
				Some(Err(error)) => panic!("bridge error: {error}"),
				None => panic!("bridge closed"),
			}
		}
	};
	tokio::time::timeout(wait, press).await.ok()
}

/// Presses reach a connection that stays open after another one closes.
///
/// The connections of one execution share its action streams, and a worker
/// opens its press stream once, so a stream another connection's end cut off
/// would leave its cards drawn but deaf to taps.
#[test]
fn presses_reach_an_open_connection_after_another_one_closes() {
	use futures::SinkExt;

	let bridge = worker_bridge();
	let client = bridge_test_runtime();
	let wait = std::time::Duration::from_secs(5);
	let mut first = dial_until_rendering(&client, &bridge.url, &bridge.worker);
	client
		.block_on(first.send(start_renderer_actions("presses")))
		.expect("subscribe");
	bridge
		.worker
		.publish_renderer_action(card_press("subscribed"))
		.expect("publish");
	assert_eq!(
		client.block_on(next_press(&mut first, "presses", wait)),
		Some("subscribed".to_string())
	);

	client.block_on(async {
		let (mut second, _) =
			tokio_tungstenite::connect_async(&bridge.url).await.expect("dial second");
		second.close(None).await.expect("close second");
	});
	crate::test_support::wait_until(
		|| bridge_closed_leaving(&bridge.callbacks, 1),
		"the second connection never closed",
	);

	bridge.worker.publish_renderer_action(card_press("after")).expect("publish");
	assert_eq!(client.block_on(next_press(&mut first, "presses", wait)), Some("after".to_string()));
}

/// A share host names a product by the id the stack serves it under, so a
/// `dot.li` link opens the stack's own product.
#[test]
fn share_hosts_require_a_tld_the_stack_accepts() {
	let stack = crate::test_support::test_stack("testnet", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	for (input, expected) in [
		("BROWSE.TESTNET.LI", Some("browse.testnet")),
		("browse.dot.li", Some("browse.testnet")),
		("browse.paseo.li", None),
		("browse.test.li", None),
		("browse.dot", None),
		("https://browse.dot.li", None),
		("localhost.li", None),
	] {
		assert_eq!(
			stack.parse_product_share_host(input.to_string()),
			expected.map(ProductId::for_test),
			"{input}"
		);
	}
}

/// A host opens the stack its build bundles before the runtime starts and
/// takes its network suffix, share hosts and trusted products from it, so it
/// never supplies a TLD of its own. A copy the build does not allow is refused
/// the same way the runtime refuses it.
#[test]
fn a_host_reads_links_and_trust_from_the_bundled_stack() {
	let open = |tld: &str| {
		let descriptor =
			crate::test_support::test_descriptor(tld, [0xa1; 32], [0xb2; 32], [0xc3; 32]);
		Stack::open_bundled(
			native_bundled_stack(&descriptor, serde_json::json!({ "allowed": false })),
			None,
		)
	};

	let fork = open("fork").expect("a fork's stack opens");
	assert_eq!(
		(
			fork.network_suffix(),
			fork.product_share_hosts(),
			fork.has_trusted_remote_permissions(ProductId::for_test("peopl.fork")),
			fork.has_trusted_remote_permissions(ProductId::for_test("peopl.paseo")),
		),
		(b"fork".to_vec(), vec!["dot.li".to_owned(), "fork.li".to_owned()], true, false)
	);
	std::assert_matches!(open("dot"), Err(NativeRuntimeConfigError::Invalid { .. }));
}

/// A host hands the core a key and a value and is told what to send, so the
/// helpers below build that pair the way a host does.
fn host_text(key: &str, value: &str) -> crate::logging::CoreAttribute {
	crate::logging::CoreAttribute {
		key: key.to_string(),
		value: crate::logging::CoreAttributeValue::Text { value: value.to_string() },
	}
}

fn host_count(key: &str, value: u64) -> crate::logging::CoreAttribute {
	crate::logging::CoreAttribute {
		key: key.to_string(),
		value: crate::logging::CoreAttributeValue::Count { value },
	}
}

fn host_flag(key: &str, value: bool) -> crate::logging::CoreAttribute {
	crate::logging::CoreAttribute {
		key: key.to_string(),
		value: crate::logging::CoreAttributeValue::Flag { value },
	}
}

fn exported_keys(record: &HostEventRecord) -> Vec<&str> {
	record.attributes.iter().map(|attribute| attribute.key.as_str()).collect()
}

/// The names and the table come from one list, so a name cannot stand for an
/// entry the table does not hold. A host spells no target, which is what makes
/// an unlisted one unwritable rather than silently unreported.
#[test]
fn every_name_the_table_offers_stands_for_the_entry_it_lists() {
	for name in markers::CoreMarker::ALL {
		let listed = name.marker();
		assert_eq!(
			markers::marker_of(listed.target),
			Some(listed),
			"{name:?} names {} and the table answers otherwise",
			listed.target
		);
	}

	assert_eq!(
		markers::CoreMarker::ALL.len(),
		markers::MARKERS.len(),
		"a name and an entry stopped being one list"
	);
}

#[test]
fn a_marker_the_table_keeps_on_the_device_is_not_exported() {
	assert!(
		export_host_event(markers::CoreMarker::CoreStarted, vec![]).is_none(),
		"a local marker was handed back for a host to send"
	);
}

/// The severity a host reports at is the table's, which is what stops one
/// signal landing at one level on one platform and another elsewhere.
#[test]
fn the_severity_is_the_tables_rather_than_the_callers() {
	let record = export_host_event(
		markers::CoreMarker::ChainCallFailed,
		vec![host_count("seen", 3)],
	)
	.expect("an exported marker is handed back");

	assert_eq!(record.marker, "truapi.chain.call_failed");
	assert_eq!(record.severity, markers::Severity::Warn);
	assert_eq!(exported_keys(&record), ["seen"]);

	// A second marker at the other severity. One alone cannot tell a table
	// lookup from a constant, and the constant passes every other test here.
	let louder = export_host_event(
		markers::CoreMarker::WireUndecodableFrame,
		vec![host_count("frame_len", 12)],
	)
	.expect("an exported marker is handed back");

	assert_eq!(louder.severity, markers::Severity::Error);
}

/// A field a host added before the table names it costs that field and not the
/// signal, which is how the core's own builder treats one too.
#[test]
fn an_attribute_the_table_does_not_declare_is_dropped_and_the_rest_kept() {
	let record = export_host_event(
		markers::CoreMarker::ChainCallFailed,
		vec![host_count("seen", 1), host_text("invented", "whatever"), host_text("chain", "ab")],
	)
	.expect("an exported marker is handed back");

	assert_eq!(exported_keys(&record), ["seen", "chain"]);
}

/// A label is written in the core's own source, and everything arriving here
/// was handed to the core, so a host cannot fill one however it spells it.
#[test]
fn a_key_declared_as_a_label_cannot_be_filled_by_a_host() {
	let record = export_host_event(
		markers::CoreMarker::ChainCallFailed,
		vec![host_text("kind", "unavailable"), host_text("method", "get_head_header")],
	)
	.expect("an exported marker is handed back");

	assert!(
		record.attributes.is_empty(),
		"a host filled a label by handing the core a string: {:?}",
		exported_keys(&record)
	);
}

/// The kind is read from the value's own shape, so a host cannot satisfy a
/// count by spelling a number into text.
#[test]
fn a_value_whose_shape_is_not_the_declared_kind_is_dropped() {
	let record = export_host_event(
		markers::CoreMarker::ChainCallFailed,
		vec![host_text("seen", "3"), host_count("chain", 7)],
	)
	.expect("an exported marker is handed back");

	assert!(
		record.attributes.is_empty(),
		"a value of the wrong shape was taken: {:?}",
		exported_keys(&record)
	);
}

/// A host's text is escaped as well as bounded, because it travels on to a
/// reporter where a newline or an override reshapes what sits beside it.
///
/// The value is multibyte on purpose: a bound that counted bytes would split a
/// character here and abort, and a host calls this across a boundary an abort
/// takes the process down from.
#[test]
fn host_text_is_escaped_and_bounded() {
	let unruly = format!("one\ntwo\u{202e}{}", "é".repeat(400));
	let record = export_host_event(
		markers::CoreMarker::ChainCallFailed,
		vec![host_text("chain", &unruly)],
	)
	.expect("an exported marker is handed back");

	let crate::logging::CoreAttributeValue::Text { value } = &record.attributes[0].value else {
		panic!("text came back as another kind");
	};
	assert!(!value.contains('\n'), "a newline reached a value the host sends: {value:?}");
	assert!(
		!value.contains('\u{202e}'),
		"a bidirectional override reached a value the host sends: {value:?}"
	);
	assert!(
		value.chars().count() < unruly.chars().count(),
		"a value past the bound came back whole"
	);
}

/// Every marker a host raises, so each is held to the same checks. A marker
/// added to the table joins this list for them to reach it.
const HOST_RAISED: &[(markers::CoreMarker, markers::Marker)] = &[
	(
		markers::CoreMarker::ProductNotificationNotScheduled,
		markers::PRODUCT_NOTIFICATION_NOT_SCHEDULED,
	),
	(
		markers::CoreMarker::ProductNotificationLimitReached,
		markers::PRODUCT_NOTIFICATION_LIMIT_REACHED,
	),
	(markers::CoreMarker::ProductPaymentFailed, markers::PRODUCT_PAYMENT_FAILED),
	(markers::CoreMarker::ProductPaymentRequestFailed, markers::PRODUCT_PAYMENT_REQUEST_FAILED),
	(markers::CoreMarker::ProductPaymentStreamFailed, markers::PRODUCT_PAYMENT_STREAM_FAILED),
];

/// A value of the shape `kind` admits, or `None` for a kind a host cannot
/// fill at all.
fn host_value_of(key: &str, kind: markers::AttributeKind) -> Option<crate::logging::CoreAttribute> {
	match kind {
		markers::AttributeKind::Text => Some(host_text(key, "a")),
		markers::AttributeKind::Count => Some(host_count(key, 1)),
		markers::AttributeKind::Flag => Some(host_flag(key, true)),
		markers::AttributeKind::Label => None,
	}
}

/// Every key a host marker declares is one a host can fill, entry and group
/// alike. A label is written in the core's own source, so a key declared as
/// one is dropped from everything crossing this boundary and the field is
/// absent rather than wrong.
#[test]
fn every_key_a_host_marker_declares_is_one_a_host_can_fill() {
	for (name, listed) in HOST_RAISED {
		let declared: Vec<&str> =
			listed.carries.iter().flat_map(|group| group.iter()).map(|a| a.key).collect();
		let offered: Vec<_> = listed
			.carries
			.iter()
			.flat_map(|group| group.iter())
			.map(|a| {
				host_value_of(a.key, a.kind)
					.unwrap_or_else(|| panic!("{} declares {} as a kind no host can fill", listed.target, a.key))
			})
			.collect();

		let record = export_host_event(*name, offered).expect("an exported marker is handed back");
		assert_eq!(
			exported_keys(&record),
			declared,
			"{} dropped a key it declares",
			listed.target
		);
	}
}

/// Every marker a host raises names the shared group, so one host signal
/// carries the same fields a query groups by as the next. Read against the
/// group rather than against the entry, because an entry that stopped naming
/// it would otherwise agree with itself.
#[test]
fn every_host_marker_names_the_shared_group() {
	for (_, listed) in HOST_RAISED {
		for attribute in markers::HOST_ORIGIN {
			assert!(
				listed.declares(attribute.key, attribute.kind),
				"{} does not carry {}, which a query groups by",
				listed.target,
				attribute.key
			);
		}
	}
}

/// A marker keeps the group's fields only where it names the group, which is
/// what stops one becoming a field only some signals carry.
#[test]
fn a_marker_that_names_no_group_keeps_none_of_its_fields() {
	let offered = markers::HOST_ORIGIN
		.iter()
		.map(|a| host_value_of(a.key, a.kind).expect("the group is fillable"))
		.collect();

	let elsewhere = export_host_event(markers::CoreMarker::ChainCallFailed, offered)
		.expect("an exported marker is handed back");
	assert!(
		exported_keys(&elsewhere).is_empty(),
		"a marker naming no group kept {:?}",
		exported_keys(&elsewhere)
	);
}

/// A refusal and a failure are separate entries, so each carries its own
/// severity and neither can be raised at the other's.
#[test]
fn a_refusal_and_a_failure_carry_their_own_severity() {
	let refused = export_host_event(
		markers::CoreMarker::ProductNotificationLimitReached,
		vec![host_text("product", "notes-worker-demo.paseo")],
	)
	.expect("an exported marker is handed back");
	assert_eq!(refused.severity, markers::Severity::Warn);

	let failed = export_host_event(
		markers::CoreMarker::ProductNotificationNotScheduled,
		vec![host_text("product", "notes-worker-demo.paseo")],
	)
	.expect("an exported marker is handed back");
	assert_eq!(failed.severity, markers::Severity::Error);
}

/// The cap counts what the table admitted rather than what the host offered,
/// so a host sending a cap's worth of keys nobody declared still reports the
/// one key its marker is grouped by.
#[test]
fn attributes_the_table_refuses_do_not_crowd_out_one_it_declares() {
	let mut offered: Vec<_> = (0..crate::logging::CORE_EVENT_MAX_ATTRIBUTES)
		.map(|index| host_text(&format!("invented_{index}"), "whatever"))
		.collect();
	offered.push(host_count("seen", 9));

	let record = export_host_event(markers::CoreMarker::ChainCallFailed, offered)
		.expect("an exported marker is handed back");

	assert_eq!(exported_keys(&record), ["seen"]);
}

/// A flag is a kind a host can fill, so it crosses like a count does.
#[test]
fn a_flag_the_table_declares_is_carried() {
	let record = export_host_event(
		markers::CoreMarker::FundingEndedUnexpectedly,
		vec![host_flag("money_moved", true), host_flag("invented", false)],
	)
	.expect("an exported marker is handed back");

	assert_eq!(exported_keys(&record), ["money_moved"]);
}

/// The table says what a marker carries, not which side raises it, so a host
/// naming one the core raises is answered like any other caller.
///
/// Nothing names one today. This pins the answer so that giving the table an
/// owner is a change a test reports rather than a silent one.
#[test]
fn the_table_does_not_say_which_side_raises_a_marker() {
	let record = export_host_event(
		markers::CoreMarker::WireUndecodableFrame,
		vec![host_count("frame_len", 4)],
	)
	.expect("a marker only the core raises was handed back to a host");

	assert_eq!(record.severity, markers::Severity::Error);
}

/// The record is capped as a core event is, so a host repeating a declared key
/// cannot cost its marker whatever a reporter can group by.
#[test]
fn a_record_carries_no_more_than_the_attribute_cap() {
	let repeated: Vec<_> = (0..crate::logging::CORE_EVENT_MAX_ATTRIBUTES * 2)
		.map(|seen| host_count("seen", seen as u64))
		.collect();
	let record =
		export_host_event(markers::CoreMarker::ChainCallFailed, repeated)
			.expect("an exported marker is handed back");

	assert_eq!(record.attributes.len(), crate::logging::CORE_EVENT_MAX_ATTRIBUTES);
}

/// A host reads the privileged products and the personhood id from the stack
/// it runs, so both name products under the stack's own TLD.
#[test]
fn privileged_products_are_named_under_the_stack_tld() {
	let stack = crate::test_support::test_stack("testnet", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let product_ids: Vec<String> = stack
		.privileged_products()
		.into_iter()
		.map(|entry| entry.product_id.to_string())
		.collect();
	assert_eq!(product_ids, ["peopl.testnet", "dim2.testnet", "stash.testnet"]);
	assert_eq!(stack.personhood_product_id(), ProductId::for_test("peopl.testnet"));
}

/// A host's HTTP client that serves `served`, a descriptor as served, for
/// every fetch.
struct ImportHost {
	served: Vec<u8>,
}

#[async_trait::async_trait]
impl super::callbacks::NativeStackFetcher for ImportHost {
	async fn fetch_stack_descriptor(
		&self,
		_request: StackFetchRequest,
	) -> Result<StackFetchAnswer, HostRejection> {
		Ok(StackFetchAnswer { status: 200, etag: None, location: None, body: self.served.clone() })
	}
}

/// [`claim_stack`] in a build whose config sets `imports` and keeps People
/// under `nightly-people`, running the stack at `imported` when given.
fn importing_stack(accepts_imports: bool, imported: Option<String>) -> BundledStack {
	let bundled = claim_stack();
	let mut config: serde_json::Value =
		serde_json::from_slice(&bundled.config).expect("the test config is JSON");
	config["imports"] = accepts_imports.into();
	config["chainIds"] = serde_json::json!({ "People": "nightly-people" });
	let config = serde_json::to_vec(&config).expect("a JSON value serialises");
	BundledStack { config, imported, ..bundled }
}

/// The unsigned link [`ImportHost`] answers for, at the test stack's URL.
fn unsigned_link() -> String {
	crate::test_support::test_stack_link(None)
}

/// Imports `stack` into `directory`, its stack server serving `served`, an
/// unsigned descriptor.
fn import(
	stack: BundledStack,
	directory: &std::path::Path,
	served: serde_json::Value,
) -> Result<StackImport, StackImportError> {
	import_served(stack, directory, serde_json::to_vec(&served).expect("a JSON value serialises"))
}

/// Imports `stack` into `directory`, its stack server serving `served`.
fn import_served(
	stack: BundledStack,
	directory: &std::path::Path,
	served: Vec<u8>,
) -> Result<StackImport, StackImportError> {
	futures::executor::block_on(super::config::import_stack(
		stack,
		directory.to_string_lossy().into_owned(),
		Arc::new(ImportHost { served }),
	))
}

/// The secret of a signed stack other than the bundled one.
const OTHER_STACK_SECRET: [u8; 32] = [0x77; 32];

/// `descriptor` signed with [`OTHER_STACK_SECRET`], and that stack's link.
fn sign_other_stack(descriptor: &serde_json::Value) -> (String, Vec<u8>) {
	let bytes = serde_json::to_vec(descriptor).expect("a JSON value serialises");
	let signed =
		trinity_stack::sign(&bytes, &OTHER_STACK_SECRET).expect("test descriptor is valid");
	(crate::test_support::test_stack_link(Some(&OTHER_STACK_SECRET)), signed)
}

/// A link a person scans decides what the host runs. A link to the build's
/// own stack opens it in any build, with no prompt and nothing stored. Any
/// other stack runs only in a build that accepts imports and only once the
/// person confirmed what the prompt says, so the core gives the prompt's
/// facts. A stack the app could not launch on, or one past its `expiresAt`,
/// is refused before it is offered, and leaves no record a later start
/// could open. A signed stack imports under its own key.
#[test]
fn a_host_imports_a_stack_only_where_the_build_and_the_app_can_run_it() {
	use crate::platform::StackImportPrompt;

	let runnable = crate::test_support::with_host_services(
		crate::test_support::test_descriptor("paseo", [0xa3; 32], [0xbd; 32], [0xce; 32]),
		CLAIM_DUB,
	);
	let without_services =
		crate::test_support::test_descriptor("paseo", [0xa3; 32], [0xbd; 32], [0xce; 32]);
	let mut expired = runnable.clone();
	expired["expiresAt"] = 1.into();
	let (signed_link, signed) = sign_other_stack(&runnable);
	let own_link = BuildConfig::parse(&claim_stack().config)
		.expect("the test config parses")
		.pointer()
		.to_link("https://dot.li/stack");
	let unused = tempfile::tempdir().expect("a temporary directory");
	let never_created = unused.path().join("never-created");
	let refused = tempfile::tempdir().expect("a temporary directory");
	let expired_into = tempfile::tempdir().expect("a temporary directory");
	let imported_into = tempfile::tempdir().expect("a temporary directory");
	let signed_into = tempfile::tempdir().expect("a temporary directory");

	let outcomes = [
		import(importing_stack(false, Some(own_link)), &never_created, runnable.clone()),
		import(importing_stack(false, Some(unsigned_link())), unused.path(), runnable.clone()),
		import(importing_stack(true, Some(unsigned_link())), refused.path(), without_services),
		import(importing_stack(true, Some(unsigned_link())), expired_into.path(), expired),
		import(importing_stack(true, Some(unsigned_link())), imported_into.path(), runnable),
		import_served(importing_stack(true, Some(signed_link)), signed_into.path(), signed),
	];
	let after_the_refusal = Stack::open_bundled(
		importing_stack(true, Some(unsigned_link())),
		Some(refused.path().to_string_lossy().into_owned()),
	)
	.err();

	assert_eq!(
		(outcomes, never_created.exists(), after_the_refusal),
		(
			[
				Ok(StackImport::Bundled),
				Err(StackImportError::ImportsNotAccepted),
				Err(StackImportError::Refused {
					reason: "stack descriptor names no dub service together with a turn service"
						.to_owned(),
				}),
				Err(StackImportError::Expired),
				Ok(StackImport::Imported {
					prompt: StackImportPrompt {
						name: "Test".to_owned(),
						unsigned: true,
						local_unencrypted: false,
						shares_bundled_tld: true,
					},
				}),
				Ok(StackImport::Imported {
					prompt: StackImportPrompt {
						name: "Test".to_owned(),
						unsigned: false,
						local_unencrypted: false,
						shares_bundled_tld: true,
					},
				}),
			],
			false,
			Some(NativeRuntimeConfigError::NotImported),
		)
	);
}

/// Once imported, the stack is the one every entry point a host calls with
/// the same value runs: the runtime, the launch services, the chain ids, the
/// opened stack and the storage the host keeps it in. Its chain ids come from
/// its own stack id, so the apps never keep its chains under the bundled
/// stack's ids, and are safe as file names, since an unsigned stack's id is
/// a URL. An opened stack needs the database the import stored it in. The
/// storage name depends on the link alone, so a host can still find the
/// storage to delete once its build stops accepting imports. A start then
/// fails on that alone, so the host knows to run its bundled stack.
#[test]
fn an_imported_stack_is_what_every_entry_point_runs() {
	let mut descriptor = crate::test_support::with_host_services(
		crate::test_support::test_descriptor("testnet", [0xa3; 32], [0xbd; 32], [0xce; 32]),
		CLAIM_DUB,
	);
	descriptor["generation"] = "imported".into();
	let stack = importing_stack(true, Some(unsigned_link()));
	let directory = tempfile::tempdir().expect("a temporary directory");
	let database_directory = directory.path().to_string_lossy().into_owned();
	import(stack.clone(), directory.path(), descriptor).expect("the stack imports");
	let stack_id = Pointer::from_link(&unsigned_link()).expect("a stack link").stack_id();
	let people_chain_id = crate::platform::stack_storage_name(&format!("{stack_id}\0People"));

	let runtime = build_runtime(HostRuntimeConfig {
		stack: stack.clone(),
		database_directory: database_directory.clone(),
		..native_host_runtime_config()
	})
	.expect("the imported stack runs");
	let launched_people = stack
		.launch_services(Some(database_directory.clone()))
		.expect("the imported stack gives launch services")
		.chains
		.into_iter()
		.find(|chain| chain.role == "People")
		.map(|chain| chain.chain_id);
	let opened = Stack::open_bundled(stack.clone(), Some(database_directory))
		.expect("the imported stack opens from its database");
	let without_a_directory =
		Stack::open_bundled(stack.clone(), None).err().map(|error| error.to_string());
	let services_without_a_directory =
		stack.launch_services(None).err().map(|error| error.to_string());
	let once_imports_stop = importing_stack(false, Some(unsigned_link()));

	assert_eq!(
		(
			runtime.stack_status().generation,
			stack
				.chain_id(truapi::latest::ChainIdentifier::People)
				.expect("the config parses"),
			launched_people,
			opened.tld().to_owned(),
			without_a_directory,
			services_without_a_directory,
			stack.storage_name().expect("the config parses"),
			once_imports_stop.storage_name().expect("the link reads"),
			once_imports_stop.launch_services(None).err(),
			importing_stack(true, None).storage_name().expect("the config parses"),
			importing_stack(true, None)
				.chain_id(truapi::latest::ChainIdentifier::People)
				.expect("the config parses"),
		),
		(
			"imported".to_owned(),
			people_chain_id.clone(),
			Some(people_chain_id),
			"testnet".to_owned(),
			Some(
				"an imported stack opens from its database directory, and none was given"
					.to_owned()
			),
			Some(
				"an imported stack opens from its database directory, and none was given"
					.to_owned()
			),
			Some(crate::platform::stack_storage_name(&stack_id)),
			Some(crate::platform::stack_storage_name(&stack_id)),
			Some(NativeRuntimeConfigError::ImportsNotAccepted),
			None,
			"nightly-people".to_owned(),
		)
	);
}

/// A username claim on an imported stack checks that stack's DUB, and its
/// refresh fetches from that stack's own link: a newer copy of the imported
/// stack with another DUB is stored for the next start, which the claim
/// stops for.
#[test]
fn a_claim_on_an_imported_stack_checks_that_stacks_dub() {
	let imported = |sequence: u32, dub: &str| {
		let mut descriptor = crate::test_support::with_host_services(
			crate::test_support::test_descriptor("testnet", CLAIM_PEOPLE, [0xbb; 32], [0xcc; 32]),
			dub,
		);
		descriptor["sequence"] = sequence.into();
		sign_other_stack(&descriptor)
	};
	let (link, first) = imported(1, CLAIM_DUB);
	let stack = importing_stack(true, Some(link));
	let directory = tempfile::tempdir().expect("a temporary directory");
	let database_directory = directory.path().to_string_lossy().into_owned();
	import_served(stack.clone(), directory.path(), first).expect("the stack imports");
	let check = |attestations_left, served| {
		let services = stack
			.launch_services(Some(database_directory.clone()))
			.expect("the imported copy names every service");
		let host = Arc::new(ClaimHost { attestations_left, served });
		let outcome = futures::executor::block_on(check_stack_dub_for_claim(
			stack.clone(),
			database_directory.clone(),
			services,
			host,
		));
		let next_start = stack.launch_services(Some(database_directory.clone()));
		(outcome, next_start.expect("the stored copy names every service").dub)
	};

	assert_eq!(
		[
			check(Some(3), imported(1, CLAIM_DUB).1),
			check(None, imported(2, "https://other-dub.test/").1)
		],
		[
			(Ok(CLAIM_ATTESTER), CLAIM_DUB.to_owned()),
			(Err(DubCheckError::RestartRequired), "https://other-dub.test/".to_owned()),
		]
	);
}

/// A record the core database cannot read says nothing about whether the
/// person imported the stack, so a host is told the database failed, not
/// that the stack needs importing again. A broken build is the host's fault,
/// not the stack's, so an import there is invalid rather than refused.
#[test]
fn a_host_tells_a_broken_database_or_build_from_a_stack_to_import() {
	let unreadable = crate::platform::StackError::RecordUnreadable { reason: "corrupt".to_owned() };
	let directory = tempfile::tempdir().expect("a temporary directory");
	let a_file = directory.path().join("file");
	std::fs::write(&a_file, "").expect("the file is written");
	let stack = importing_stack(true, Some(unsigned_link()));
	let broken_build = BundledStack { descriptor: b"{}".to_vec(), ..stack.clone() };

	std::assert_matches!(
		(
			NativeRuntimeConfigError::from(unreadable),
			import(stack, &a_file, serde_json::json!({})),
			import(broken_build, directory.path(), serde_json::json!({})),
		),
		(
			NativeRuntimeConfigError::DatabaseUnavailable { .. },
			Err(StackImportError::StorageUnavailable { .. }),
			Err(StackImportError::Invalid { .. }),
		)
	);
}
