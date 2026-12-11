use core::{iter, ops::ControlFlow, time::Duration};
use std::sync::{
	Arc, Mutex,
	atomic::{AtomicBool, Ordering},
};

use crate::{
	markers,
	platform::{
		AuthPresenter, ChainProvider, CoreStorage, CoreStorageKey, DevicePermissionStatus,
		ExtrinsicVersionHost, Features, JsonRpcConnection, LocaleHost, Navigation, Notifications,
		PermissionDecision, Permissions, PreimageHost, ProductContext, ProductId, ProductStorage,
		ProductStorageKey, ProviderError, StackFetchRequest, StackFetchResponse, StackHost,
		StackStatus, ThemeHost, UserConfirmation, UserConfirmationReview,
	},
};
use futures::{
	FutureExt,
	channel::mpsc,
	stream::{self, BoxStream, StreamExt},
};
use parity_scale_codec::Encode;
use truapi::latest;

use crate::{
	DevicePairingObserver, PairedSsoPeer,
	host_internal::bulletin::preimage_key,
	host_logic::worker::WorkerTransition,
	time::{RealTimer, Timer, retry},
};

use super::{
	callback_stream::{self, BytesObserver, ChatRoomsObserver},
	callbacks::{
		HostCallbacks, NativeChatCallbacks, NativeContactsCallbacks, NativeGameCallbacks,
		NativeScannerCallbacks, NativeStackCallbacks,
	},
	errors::HostRejection,
	events::EventBus,
};

/// [`crate::platform::ContactsPlatform`] served by host-provided
/// [`NativeContactsCallbacks`]; constructed only when the host passed one.
pub struct ContactsCallbackPlatform {
	/// Host contact book and picker.
	pub contacts: Arc<dyn NativeContactsCallbacks>,
}

#[async_trait::async_trait]
impl crate::platform::ContactsPlatform for ContactsCallbackPlatform {
	async fn pick_contact(
		&self,
		product: &ProductContext,
	) -> Result<crate::platform::HostContactPick, latest::GenericError> {
		self.contacts
			.pick_contact(product.clone())
			.await
			.map_err(|error| latest::GenericError { reason: error.to_string() })
	}

	async fn contact_usernames(
		&self,
		product: &ProductContext,
	) -> Result<crate::platform::HostContactUsernames, latest::GenericError> {
		self.contacts
			.contact_usernames(product.clone())
			.await
			.map_err(|error| latest::GenericError { reason: error.to_string() })
	}
}

/// [`crate::platform::ScannerPlatform`] served by host-provided
/// [`NativeScannerCallbacks`]; constructed only when the host passed one.
pub struct ScannerCallbackPlatform {
	/// Host viewfinder.
	pub scanner: Arc<dyn NativeScannerCallbacks>,
}

#[async_trait::async_trait]
impl crate::platform::ScannerPlatform for ScannerCallbackPlatform {
	async fn scan_code(
		&self,
		product: &ProductContext,
		request: &truapi::latest::HostScannerScanRequest,
	) -> Result<crate::platform::HostScan, latest::GenericError> {
		self.scanner
			.scan_code(product.clone(), request.clone())
			.await
			.map_err(|error| latest::GenericError { reason: error.to_string() })
	}
}

/// [`StackHost`] served by host-provided
/// [`NativeStackCallbacks`].
pub struct StackCallbackHost {
	/// Host HTTP client and stack status observer.
	pub stack: Arc<dyn NativeStackCallbacks>,
}

#[async_trait::async_trait]
impl StackHost for StackCallbackHost {
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchResponse, latest::GenericError> {
		Ok(self.stack.fetch_stack_descriptor(request).await?)
	}

	fn stack_changed(&self, status: StackStatus) {
		self.stack.stack_changed(status);
	}
}

/// Every [`crate::platform::Platform`] trait served by one execution's
/// [`HostCallbacks`].
pub struct CallbackPlatform {
	/// Host callbacks this execution was opened with.
	pub callbacks: Arc<dyn HostCallbacks>,
	/// Events scoped to this execution.
	pub events: Arc<EventBus>,
	/// Storage changes are product-wide rather than per-execution: a worker
	/// and the screen share one namespace, so they subscribe and publish on
	/// the runtime-wide bus instead of this execution's own.
	pub storage_events: Arc<EventBus>,
}

impl crate::host_logic::worker::WorkerController for CallbackPlatform {
	fn request_worker_transition(&self, product_id: &ProductId, transition: WorkerTransition) {
		self.callbacks.request_worker_transition(product_id.clone(), transition);
	}

	fn worker_crashing(&self, product_id: &ProductId, crashes: u32) {
		self.callbacks.worker_crashing(product_id.clone(), crashes);
	}
}

impl DevicePairingObserver for CallbackPlatform {
	fn device_paired(&self, device: PairedSsoPeer) {
		self.callbacks.device_paired(device);
	}
}

#[async_trait::async_trait]
impl Navigation for CallbackPlatform {
	async fn navigate_to(&self, url: String) -> Result<(), latest::HostNavigateToError> {
		self.callbacks
			.on_core_log(markers::NATIVE_NAVIGATE_TO.target.to_string(), url.clone());
		self.callbacks.navigate_to(url).await
	}
}

#[async_trait::async_trait]
impl Notifications for CallbackPlatform {
	async fn push_notification(
		&self,
		notification: latest::HostPushNotificationRequest,
	) -> Result<latest::HostPushNotificationResponse, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_PUSH_NOTIFICATION.target.to_string(),
			notification.text.clone(),
		);

		let id = self.callbacks.push_notification(notification).await?;
		Ok(latest::HostPushNotificationResponse { id })
	}

	async fn cancel_notification(&self, id: u32) -> Result<(), latest::GenericError> {
		self.callbacks
			.on_core_log(markers::NATIVE_CANCEL_NOTIFICATION.target.to_string(), id.to_string());
		self.callbacks.cancel_notification(id).await.map_err(latest::GenericError::from)
	}
}

#[async_trait::async_trait]
impl crate::platform::PermissionStatusHost for CallbackPlatform {
	async fn device_permission_status(
		&self,
		request: latest::HostDevicePermissionRequest,
	) -> Result<DevicePermissionStatus, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_DEVICE_PERMISSION_STATUS.target.to_string(),
			format!("{request}"),
		);

		self.callbacks
			.device_permission_status(request)
			.await
			.map_err(latest::GenericError::from)
	}
}

#[async_trait::async_trait]
impl crate::platform::ExpandedCardHost for CallbackPlatform {
	async fn set_expanded_card_covered(
		&self,
		covered: bool,
	) -> Result<crate::platform::ExpandedCardCoverOutcome, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_SET_EXPANDED_CARD_COVERED.target.to_string(),
			format!("{covered}"),
		);

		self.callbacks
			.set_expanded_card_covered(covered)
			.await
			.map_err(latest::GenericError::from)
	}

	async fn turn_expanded_card(
		&self,
		side: latest::PocketCardSide,
	) -> Result<crate::platform::ExpandedCardTurnOutcome, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_TURN_EXPANDED_CARD.target.to_string(),
			format!("{side:?}"),
		);

		self.callbacks
			.turn_expanded_card(side)
			.await
			.map_err(latest::GenericError::from)
	}
}

#[async_trait::async_trait]
impl Permissions for CallbackPlatform {
	async fn device_permission(
		&self,
		product: &ProductContext,
		request: latest::HostDevicePermissionRequest,
	) -> Result<PermissionDecision, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_DEVICE_PERMISSION.target.to_string(),
			format!("{request}"),
		);

		self.callbacks
			.device_permission(product.clone(), request)
			.await
			.map_err(latest::GenericError::from)
	}

	async fn remote_permission(
		&self,
		product: &ProductContext,
		request: latest::RemotePermissionRequest,
	) -> Result<PermissionDecision, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_REMOTE_PERMISSION.target.to_string(),
			format!("{request}"),
		);

		self.callbacks
			.remote_permission(product.clone(), request.permission)
			.await
			.map_err(latest::GenericError::from)
	}
}

#[async_trait::async_trait]
impl Features for CallbackPlatform {
	async fn feature_supported(
		&self,
		request: latest::HostFeatureSupportedRequest,
	) -> Result<latest::HostFeatureSupportedResponse, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_FEATURE_SUPPORTED.target.to_string(),
			format!("{request:?}"),
		);

		let supported = self.callbacks.feature_supported(request).await?;
		Ok(latest::HostFeatureSupportedResponse { supported })
	}
}

#[async_trait::async_trait]
impl ExtrinsicVersionHost for CallbackPlatform {
	async fn transaction_extension_versions(
		&self,
	) -> Result<crate::platform::ExtensionVersionMap, latest::GenericError> {
		self.callbacks.on_core_log(
			markers::NATIVE_TRANSACTION_EXTENSION_VERSIONS.target.to_string(),
			String::new(),
		);
		self.callbacks
			.transaction_extension_versions()
			.await
			.map_err(latest::GenericError::from)
	}
}

#[async_trait::async_trait]
impl ProductStorage for CallbackPlatform {
	async fn read(
		&self,
		key: String,
	) -> Result<Option<Vec<u8>>, truapi::v01::HostLocalStorageReadError> {
		self.callbacks.local_storage_read(key).await
	}

	async fn write(
		&self,
		key: String,
		value: Vec<u8>,
	) -> Result<(), truapi::v01::HostLocalStorageReadError> {
		self.callbacks.local_storage_write(key.clone(), value.clone()).await?;
		self.storage_events.notify_storage_changed(&key, Some(value));
		Ok(())
	}

	async fn clear(&self, key: String) -> Result<(), truapi::v01::HostLocalStorageReadError> {
		self.callbacks.local_storage_clear(key.clone()).await?;
		self.storage_events.notify_storage_changed(&key, None);
		Ok(())
	}

	async fn clear_product(
		&self,
		product_id: ProductId,
	) -> Result<(), truapi::v01::HostLocalStorageReadError> {
		let owned = ProductStorageKey::owner_prefix(&product_id);
		self.callbacks.clear_product_storage(product_id).await?;
		self.storage_events.notify_storage_cleared_under(&owned);
		Ok(())
	}

	fn subscribe_storage(
		&self,
		key: String,
	) -> BoxStream<'static, Result<latest::HostLocalStorageChangeItem, latest::GenericError>> {
		if let Some(stream) = callback_stream::subscribe(|sender| {
			self.callbacks
				.subscribe_storage(key.clone(), Arc::new(BytesObserver { sender }))
		}) {
			return stream
				.map(|item| item.map(|value| latest::HostLocalStorageChangeItem { value }))
				.boxed();
		}
		// Subscribe before reading, so a change landing between the two repeats
		// rather than being lost. The host pushes later changes via
		// `notify_storage_changed`.
		let rx = self.storage_events.subscribe_storage_changes(key.clone());
		let callbacks = self.callbacks.clone();
		let current = async move {
			callbacks
				.local_storage_read(key)
				.await
				.map(|value| latest::HostLocalStorageChangeItem { value })
				.map_err(|error| latest::GenericError { reason: error.to_string() })
		};
		stream::once(current).chain(rx).boxed()
	}
}

#[async_trait::async_trait]
impl CoreStorage for CallbackPlatform {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, latest::GenericError> {
		self.callbacks
			.core_storage_read(key.encode())
			.await
			.map_err(latest::GenericError::from)
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), latest::GenericError> {
		self.callbacks
			.core_storage_write(key.encode(), value)
			.await
			.map_err(latest::GenericError::from)
	}

	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), latest::GenericError> {
		self.callbacks
			.core_storage_clear(key.encode())
			.await
			.map_err(latest::GenericError::from)
	}
}

struct CallbackJsonRpcConnection {
	id: u32,
	callbacks: Arc<dyn HostCallbacks>,
	events: Arc<EventBus>,
	response_rx: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
	closed: AtomicBool,
}

impl JsonRpcConnection for CallbackJsonRpcConnection {
	fn send(&self, request: String) {
		if self.closed.load(Ordering::Relaxed) {
			return;
		}
		if let Err(err) = self.callbacks.chain_send(self.id, request) {
			self.callbacks
				.on_core_log(markers::NATIVE_CHAIN_SEND_FAILED.target.to_string(), err.to_string());
			// The request is lost, so end the response stream and let the
			// client fail what it is still waiting on.
			self.close();
		}
	}

	fn responses(&self) -> BoxStream<'static, String> {
		let mut guard = self.response_rx.lock().unwrap();
		match guard.take() {
			Some(rx) => rx.boxed(),
			None => {
				self.callbacks.on_core_log(
					markers::NATIVE_CHAIN_RESPONSES_REUSED.target.to_string(),
					"responses() called more than once".to_string(),
				);
				stream::empty().boxed()
			},
		}
	}

	fn close(&self) {
		if self.closed.swap(true, Ordering::Relaxed) {
			return;
		}
		self.events.unregister_chain(self.id);
		self.callbacks.on_core_log(
			markers::NATIVE_CHAIN_CLOSING.target.to_string(),
			format!("connection {}", self.id),
		);
		if let Err(err) = self.callbacks.chain_close(self.id) {
			self.callbacks.on_core_log(
				markers::NATIVE_CHAIN_CLOSE_FAILED.target.to_string(),
				err.to_string(),
			);
		}
	}
}

impl Drop for CallbackJsonRpcConnection {
	fn drop(&mut self) {
		self.close();
	}
}

/// Lowercase hex for a hash in a log line.
fn hex_lower(bytes: &[u8]) -> String {
	bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[async_trait::async_trait]
impl ChainProvider for CallbackPlatform {
	async fn connect(
		&self,
		genesis_hash: [u8; 32],
	) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
		let close_generation = self.events.chain_close_generation();
		let Some(connection_id) =
			self.callbacks.chain_connect(genesis_hash.to_vec()).await.map_err(|rejection| {
				ProviderError::Host { reason: latest::GenericError::from(rejection).reason }
			})?
		else {
			return Err(ProviderError::Host { reason: "chain provider unavailable".to_string() });
		};
		let response_rx = self.events.register_chain(connection_id, close_generation);
		let registered = response_rx.is_some();
		let connection = CallbackJsonRpcConnection {
			id: connection_id,
			callbacks: self.callbacks.clone(),
			events: self.events.clone(),
			response_rx: Mutex::new(response_rx),
			closed: AtomicBool::new(false),
		};
		// The socket closed before the connection was set up, so a later
		// attempt can still open it.
		if !registered {
			return Err(ProviderError::Transport {
				reason: "chain connection closed during setup".to_string(),
			});
		}
		// The core opens one connection per chain per caller scope, so the
		// count of these for one genesis hash is the count of live scopes
		// using that chain. Logged on the host's own channel because the
		// core's tracing level stays at ERROR unless a host raises it.
		self.callbacks.on_core_log(
			markers::NATIVE_CHAIN_CONNECTED.target.to_string(),
			format!("connection {connection_id} for chain {}", hex_lower(&genesis_hash)),
		);
		Ok(Box::new(connection))
	}
}

impl AuthPresenter for CallbackPlatform {
	fn auth_state_changed(&self, state: crate::platform::AuthState) {
		self.callbacks
			.on_core_log(markers::NATIVE_AUTH_STATE_CHANGED.target.to_string(), String::new());
		self.callbacks.auth_state_changed(state);
	}
}

#[async_trait::async_trait]
impl UserConfirmation for CallbackPlatform {
	async fn confirm_permission(
		&self,
		review: UserConfirmationReview,
	) -> Result<PermissionDecision, latest::GenericError> {
		self.callbacks
			.on_core_log(markers::NATIVE_CONFIRM_PERMISSION.target.to_string(), String::new());
		self.callbacks
			.confirm_permission(review)
			.await
			.map_err(latest::GenericError::from)
	}

	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, latest::GenericError> {
		self.callbacks
			.on_core_log(markers::NATIVE_CONFIRM_USER_ACTION.target.to_string(), String::new());
		self.callbacks
			.confirm_user_action(review)
			.await
			.map_err(latest::GenericError::from)
	}
}

impl ThemeHost for CallbackPlatform {
	fn subscribe_theme(
		&self,
	) -> BoxStream<'static, Result<latest::HostThemeSubscribeItem, latest::GenericError>> {
		let current = self.callbacks.current_theme().map_err(latest::GenericError::from);
		self.events.subscribe_theme(current)
	}
}

impl LocaleHost for CallbackPlatform {
	fn subscribe_locale(
		&self,
	) -> BoxStream<'static, Result<latest::HostLocaleSubscribeItem, latest::GenericError>> {
		let current = self.callbacks.current_locale().map_err(latest::GenericError::from);
		self.events.subscribe_locale(current)
	}
}

// Pauses between retries of a preimage lookup that missed. The first retries
// use the CLI host's poll interval and cover the 30 seconds the product SDK's
// lookup helpers wait. Later retries are slower, to limit requests for lookups
// a product keeps open.
#[cfg(not(test))]
const PREIMAGE_RETRY_PAUSE_FAST: Duration = Duration::from_secs(6);
#[cfg(not(test))]
const PREIMAGE_RETRY_PAUSE_SLOW: Duration = Duration::from_secs(30);
#[cfg(test)]
const PREIMAGE_RETRY_PAUSE_FAST: Duration = Duration::from_millis(1);
#[cfg(test)]
const PREIMAGE_RETRY_PAUSE_SLOW: Duration = Duration::from_millis(4);
const PREIMAGE_FAST_RETRIES: usize = 5;

impl PreimageHost for CallbackPlatform {
	fn lookup_preimage(
		&self,
		key: [u8; 32],
	) -> BoxStream<'static, Result<Option<Vec<u8>>, latest::GenericError>> {
		if let Some(stream) = callback_stream::subscribe(|sender| {
			self.callbacks
				.subscribe_preimage(key.to_vec(), Arc::new(BytesObserver { sender }))
		}) {
			return stream;
		}
		// Register the change receiver first so no event between the lookup
		// and the subscription is lost, then await the current value lazily.
		let rx = self.events.subscribe_preimage_changes(key.to_vec());
		let callbacks = self.callbacks.clone();
		async move {
			let current = callbacks.lookup_preimage(key.to_vec()).await;
			// A miss can mean the fetch failed, and hosts are not required to
			// notify the value later, so retry until the bytes hash to the key.
			// An error is final: apps answer a failed fetch with `None`, and
			// `HostRejection` has no case for a failure worth retrying.
			let retry = match &current {
				Ok(Some(value)) => preimage_key(value) != key,
				Ok(None) => true,
				Err(HostRejection::Rejected { .. }) => false,
			};
			let found = stream::iter(retry.then_some(key))
				.then(move |key| lookup_until_found(callbacks.clone(), key))
				.map(|found| found.map(Some).map_err(latest::GenericError::from));
			let current = current.map_err(latest::GenericError::from);
			stream::once(core::future::ready(current)).chain(stream::select(rx.map(Ok), found))
		}
		.flatten_stream()
		.boxed()
	}
}

/// Retry a host lookup that missed until it returns bytes that hash to
/// `digest` or an error.
async fn lookup_until_found(
	callbacks: Arc<dyn HostCallbacks>,
	digest: [u8; 32],
) -> Result<Vec<u8>, HostRejection> {
	let key_hex = hex_lower(&digest);
	callbacks.on_core_log(markers::NATIVE_PREIMAGE_RETRYING.target.to_string(), key_hex.clone());
	let mut fast_pauses = iter::repeat_n(PREIMAGE_RETRY_PAUSE_FAST, PREIMAGE_FAST_RETRIES);
	let mut next_pause = move || fast_pauses.next().unwrap_or(PREIMAGE_RETRY_PAUSE_SLOW);
	// The first lookup already missed, so even the first retry waits.
	RealTimer.sleep(next_pause()).await;
	let mut retries = 0u32;
	let found = retry(
		|| {
			retries += 1;
			async {
				match callbacks.lookup_preimage(digest.to_vec()).await {
					Ok(Some(value)) if preimage_key(&value) == digest => {
						ControlFlow::Break(Ok(value))
					},
					Ok(_) => ControlFlow::Continue(()),
					Err(rejection) => ControlFlow::Break(Err(rejection)),
				}
			}
		},
		|()| next_pause(),
	)
	.await;
	if found.is_ok() {
		callbacks.on_core_log(
			markers::NATIVE_PREIMAGE_FOUND.target.to_string(),
			format!("{key_hex} on retry {retries}"),
		);
	}
	found
}

/// [`crate::platform::ChatPlatform`] served by host-provided
/// [`NativeChatCallbacks`]; constructed only when the host passed one.
pub struct ChatCallbackPlatform {
	/// Host Chat storage and UI.
	pub chat: Arc<dyn NativeChatCallbacks>,
	/// Product-scoped room-list changes shared by the host executions.
	pub events: Arc<EventBus>,
}

#[async_trait::async_trait]
impl crate::platform::ChatPlatform for ChatCallbackPlatform {
	async fn create_chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
		request: truapi::latest::HostChatCreateRoomRequest,
	) -> Result<truapi::latest::ChatRoomRegistrationStatus, truapi::latest::HostChatCreateRoomError>
	{
		let status: truapi::latest::ChatRoomRegistrationStatus = self
			.chat
			.create_room(
				product.clone(),
				room_id,
				request.room_id_source,
				request.name,
				request.icon,
				request.config,
			)
			.await?;

		if status == truapi::latest::ChatRoomRegistrationStatus::New &&
			let Ok(rooms) = self.chat.list_rooms(product.clone()).await
		{
			self.events.notify_chat_rooms_changed(&product.product_id, rooms);
		}

		Ok(status)
	}

	async fn register_chat_bot(
		&self,
		product: &ProductContext,
		request: latest::HostChatRegisterBotRequest,
	) -> Result<latest::HostChatRegisterBotResponse, latest::HostChatRegisterBotError> {
		let status = self
			.chat
			.register_bot(product.clone(), request.bot_id, request.name, request.icon)
			.await
			.map_err(|error| latest::HostChatRegisterBotError::Unknown {
				reason: error.to_string(),
			})?;

		// No room-list republish: a bot identity is not a room. A host that
		// joins the bot to one signals that via `notify_chat_rooms_changed`.
		Ok(latest::HostChatRegisterBotResponse { status })
	}

	async fn post_chat_message(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostChatPostMessageRequest,
	) -> Result<truapi::latest::HostChatPostMessageResponse, truapi::latest::HostChatPostMessageError>
	{
		let message_id = self
			.chat
			.post_message(product.clone(), request.room_id, request.payload, request.alt)
			.await
			.map_err(|error| truapi::latest::HostChatPostMessageError::Unknown {
				reason: error.to_string(),
			})?;
		Ok(truapi::latest::HostChatPostMessageResponse { message_id })
	}

	async fn set_chat_room_footer(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostChatSetRoomFooterRequest,
	) -> Result<(), latest::GenericError> {
		self.chat
			.set_room_footer(product.clone(), request.room_id, request.footer)
			.await
			.map_err(latest::GenericError::from)
	}

	fn subscribe_chat_rooms(
		&self,
		product: &ProductContext,
	) -> BoxStream<'static, Result<latest::HostChatListSubscribeItem, latest::GenericError>> {
		if let Some(stream) = callback_stream::subscribe(|sender| {
			self.chat
				.subscribe_rooms(product.clone(), Arc::new(ChatRoomsObserver { sender }))
		}) {
			return stream;
		}
		// Registered before the snapshot: a change landing while the host answers
		// must be queued, not dropped.
		let changes = self.events.chat_room_changes(product.product_id.clone());
		let chat = Arc::clone(&self.chat);
		let product: ProductContext = product.clone();
		stream::once(async move {
			chat.list_rooms(product)
				.await
				.map(|rooms| latest::HostChatListSubscribeItem { rooms })
				.map_err(latest::GenericError::from)
		})
		.chain(changes.map(Ok))
		.boxed()
	}

	async fn chat_room(
		&self,
		product: &ProductContext,
		room_id: String,
	) -> Result<crate::platform::ChatRoomState, truapi::latest::GenericError> {
		self.chat
			.room(product.clone(), room_id)
			.await
			.map_err(truapi::latest::GenericError::from)
	}

	async fn set_chat_room_metadata(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostChatSetRoomMetadataRequest,
	) -> Result<crate::platform::ChatRoomChangeOutcome, truapi::latest::GenericError> {
		self.chat
			.set_room_metadata(product.clone(), request.room_id, request.metadata)
			.await
			.map_err(truapi::latest::GenericError::from)
	}

	async fn set_chat_room_preview(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostChatSetRoomPreviewRequest,
	) -> Result<crate::platform::ChatRoomChangeOutcome, truapi::latest::GenericError> {
		self.chat
			.set_room_preview(product.clone(), request.room_id, request.preview)
			.await
			.map_err(truapi::latest::GenericError::from)
	}

	async fn delete_chat_room(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostChatDeleteRoomRequest,
	) -> Result<crate::platform::ChatRoomChangeOutcome, truapi::latest::GenericError> {
		let outcome = self
			.chat
			.delete_room(product.clone(), request.room_id)
			.await
			.map_err(truapi::latest::GenericError::from)?;
		if outcome == crate::platform::ChatRoomChangeOutcome::Applied &&
			let Ok(rooms) = self.chat.list_rooms(product.clone()).await
		{
			self.events.notify_chat_rooms_changed(&product.product_id, rooms);
		}
		Ok(outcome)
	}

	async fn update_chat_feed(
		&self,
		product: &ProductContext,
		request: truapi::latest::HostChatUpdateFeedRequest,
		persist: bool,
	) -> Result<crate::platform::ChatRoomChangeOutcome, truapi::latest::GenericError> {
		self.chat
			.update_feed(product.clone(), request.room_id, request.update, persist)
			.await
			.map_err(truapi::latest::GenericError::from)
	}
}

/// [`crate::platform::GamePlatform`] served by host-provided
/// [`NativeGameCallbacks`]; constructed only when the host passed one.
pub struct GameCallbackPlatform {
	/// Host game-reminder surface.
	pub game: Arc<dyn NativeGameCallbacks>,
}

#[async_trait::async_trait]
impl crate::platform::GamePlatform for GameCallbackPlatform {
	async fn schedule_game_reminder(
		&self,
		product: &ProductContext,
		starts_at: u64,
	) -> Result<latest::HostRemindNextGameResponse, latest::GenericError> {
		self.game
			.schedule_reminder(product.clone(), starts_at)
			.await
			.map_err(latest::GenericError::from)
	}

	async fn cancel_game_reminder(
		&self,
		product: &ProductContext,
	) -> Result<(), latest::GenericError> {
		self.game
			.cancel_reminder(product.clone())
			.await
			.map_err(latest::GenericError::from)
	}
}
