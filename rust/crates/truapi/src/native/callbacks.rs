use crate::platform::{
	AuthState, DevicePermissionStatus, NativeChatFileExportRequest, NativeChatFilePickRequest,
	NativeChatPickedFile, NativeCoinageRequest, NativeCoinageResponse, PermissionDecision,
	ProductId, StackFetchRequest, StackFetchResponse, StackStatus, UserConfirmationReview,
};
use truapi::latest;

use crate::{PairedSsoPeer, host_logic::worker::WorkerTransition};

#[cfg(doc)]
use super::NativeTrUApiHostRuntime;
use super::{config::ProductExecutionConfig, errors::HostRejection};
#[cfg(doc)]
use crate::platform::CoreStorageKey;

/// Host-private native Coinage response. It may contain bearer memo material.
#[derive(Clone, uniffi::Record)]
pub struct NativeCoinageCallbackResult {
    /// Typed result, including private memo material when preparing a payment.
    pub response: NativeCoinageResponse,
}

/// Optional process-wide native custody, installed only at runtime construction.
/// Absence selects built-in Rust custody. A registered wallet's failure or
/// unavailability never changes that dependency or permits fallback.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeCoinageCallbacks: Send + Sync {
    /// Host-private wallet operation; bearer material must never reach a product.
    async fn native_coinage(
        &self,
        request: NativeCoinageRequest,
    ) -> Result<NativeCoinageCallbackResult, HostRejection>;
}

/// Callback surface that iOS and Android implement.
///
/// Threading contract: every callback executes on the shared bridge
/// executor's worker threads, and blocking one of those threads can stall
/// the entire bridge — not just the request being served. Async callbacks
/// (`navigate_to`, `push_notification`, `device_permission`,
/// `remote_permission`, `feature_supported`, `confirm_user_action`, `confirm_permission`,
/// `lookup_preimage`, and the core and local storage callbacks) are awaited by the core.
/// Implementations hop to the main thread for any UI and may keep the future pending arbitrarily
/// long, but must suspend rather than block the polling thread (foreign
/// implementations bridged through UniFFI suspend naturally; the rule
/// chiefly binds Rust implementations). Dropping the returned future
/// cancels the foreign task. The remaining sync callbacks run inline on the
/// dispatcher thread and must return promptly without blocking; in
/// particular `auth_state_changed` should only hand the state to the host
/// UI thread, never wait for the user. `chain_send` and `chain_close` are
/// sync so requests reach the connection in the order the core sent them;
/// they must only enqueue work on the host's connection, never wait on the
/// network.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait HostCallbacks: Send + Sync {
	/// Lifecycle logger. Marker is a stable slug, detail is free-form.
	fn on_core_log(&self, marker: String, detail: String);

	/// Structured lifecycle fact. Marker is the same stable slug
	/// [`Self::on_core_log`] carries, and each attribute is a key the core's
	/// own source names with a label, a count or a condition under it.
	///
	/// Hand these to the host's reporter as attributes, so a marker can be
	/// grouped and filtered by what it carries. Every marker here is listed in
	/// the table [`core_markers`] returns, and its class decides what the host
	/// may do with it, exactly as for a log line.
	///
	/// Runs inline on the dispatcher thread: return promptly.
	///
	/// [`core_markers`]: super::core_markers
	fn on_core_event(&self, marker: String, attributes: Vec<crate::logging::CoreAttribute>);

	/// Open a URL in the system browser.
	async fn navigate_to(&self, url: String) -> Result<(), latest::HostNavigateToError>;

	/// Deliver a push notification.
	async fn push_notification(
		&self,
		request: latest::HostPushNotificationRequest,
	) -> Result<u32, HostRejection>;

	/// Cancel a notification by id.
	fn cancel_notification(&self, id: u32) -> Result<(), HostRejection>;

	/// Runtime callbacks return current host scope, including while products are closed.
	/// Per-execution callbacks return the immutable verified artifact/account scope
	/// captured at execution creation, never the latest replacement scope.
	async fn receiver_authority(
		&self,
		product_id: String,
	) -> Result<Option<crate::platform::ReceivingAuthority>, HostRejection>;

	/// Request consent distinct from OS notification permission.
	async fn receiver_consent(
		&self,
		authority: crate::platform::ReceivingAuthority,
		watches: Vec<crate::latest::ReceivingWatch>,
	) -> Result<bool, HostRejection>;

	/// Wake asynchronous transport synchronization without awaiting network I/O.
	async fn receiver_changed(&self) -> Result<(), HostRejection>;

	/// Optionally forward a trusted product receiving command to its sole owner.
	/// `None` uses the native resident engine; failure must not select another owner.
	async fn receiver_command(
		&self,
		product_id: String,
		action: u8,
		payload: Vec<u8>,
	) -> Result<Option<Vec<u8>>, HostRejection>;

	/// Non-consuming, ordered activation batch for this execution's trusted scope.
	/// Independent of receiving enrollment and OS permission prompts.
	async fn activation_events(&self) -> Result<Vec<latest::NotificationActivation>, HostRejection>;

	/// Acknowledge exactly one sequence in the same trusted execution scope.
	async fn acknowledge_activation(&self, sequence: u64) -> Result<(), HostRejection>;

	/// Prompt the user for a device-level permission (camera, mic, ...)
	/// `product` requested; the host preserves whether approval applies once
	/// or always.
	async fn device_permission(
		&self,
		product: ProductExecutionConfig,
		request: latest::HostDevicePermissionRequest,
	) -> Result<PermissionDecision, HostRejection>;

	/// Report the OS status of a device capability without prompting.
	///
	/// Answer from the platform's own authorization APIs. This must not show
	/// UI: the core calls it before every device-permission request and status
	/// read, and prompting here would re-ask a question the user has already
	/// answered. A host with no OS gate for the capability answers
	/// `NotApplicable`, which leaves the stored product decision governing.
	///
	/// It is async because reading notification authorization on iOS is
	/// `UNUserNotificationCenter.getNotificationSettings(completionHandler:)`.
	async fn device_permission_status(
		&self,
		request: latest::HostDevicePermissionRequest,
	) -> Result<DevicePermissionStatus, HostRejection>;

	/// Uncover (`true`) or cover (`false`) the face under this execution's
	/// page.
	///
	/// Answer `NotPresented` when the execution is not under its card and
	/// `UserMoving` while the user moves the card.
	async fn set_expanded_card_face_shown(
		&self,
		shown: bool,
	) -> Result<crate::platform::ExpandedCardFaceOutcome, HostRejection>;

	/// Turn this execution's expanded card so its back (`true`) or its front
	/// (`false`) is up.
	///
	/// Answer `NoBack` when asked for a back the card does not have to show,
	/// and `NotPresented` and `UserMoving` as for the face. Return without
	/// waiting for the animation to finish.
	async fn set_expanded_card_back_shown(
		&self,
		shown: bool,
	) -> Result<crate::platform::ExpandedCardTurnOutcome, HostRejection>;

	/// Prompt the user for a remote permission `product` requested.
	async fn remote_permission(
		&self,
		product: ProductExecutionConfig,
		request: latest::RemotePermission,
	) -> Result<PermissionDecision, HostRejection>;

	/// Observe an auth state change, in transition order: render `Pairing` as
	/// the pairing QR UI, `Connected`/`Disconnected` as the account badge,
	/// `LoginFailed` as a retryable error unless its `kind` is
	/// `NoFreeAllowanceSlots`, which is unlikely to succeed before the period
	/// rolls over, so retry should not be the primary action. A pairing host
	/// always receives an opening state once the core has restored the
	/// persisted session, `Disconnected` included; later emissions happen
	/// only when the state changes.
	fn auth_state_changed(&self, state: AuthState);

	/// Read a core-owned host-private storage slot by its opaque key bytes.
	/// Ordinary keys encode [`CoreStorageKey`]; migration markers are opaque.
	async fn core_storage_read(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection>;

	/// Persist a core-owned host-private storage slot by its opaque key bytes.
	async fn core_storage_write(&self, key: Vec<u8>, value: Vec<u8>) -> Result<(), HostRejection>;

	/// Clear a core-owned host-private storage slot by its opaque key bytes.
	async fn core_storage_clear(&self, key: Vec<u8>) -> Result<(), HostRejection>;

    /// Atomically compare exact decoded bytes (absent is distinct from empty)
    /// and replace the slot. Serialize with every write and clear to the same
    /// physical storage namespace, across runtime/callback instances, through
    /// durable persistence completion; release storage gates before awaiting
    /// errors or refresh work.
    /// On successful persistence with `notify_on_success`, enqueue
    /// `core_storage_changed` before completion even if the caller is cancelled.
    /// There must be no cancellation point between persistence and enqueue.
    async fn compare_exchange_core_storage(
        &self,
        key: Vec<u8>,
        expected: Option<Vec<u8>>,
        replacement: Vec<u8>,
        notify_on_success: bool,
    ) -> Result<bool, HostRejection>;

    /// Queue a deferred stored-policy refresh for all core groups sharing this
    /// store and exact product, including the writer. Return immediately without
    /// waiting for or reentering a core.
    fn core_storage_changed(&self, key: Vec<u8>);

	/// Enumerate raw keys, including migration checkpoints. Report unavailable
	/// enumeration as an error, never as an empty list.
	async fn core_storage_keys(&self) -> Result<Vec<Vec<u8>>, HostRejection>;

	/// A canonical decision changed. Refresh permission settings and invalidate
	/// legacy one-use decisions for this product. Called on the process bridge.
	fn permission_authorizations_changed(&self, product_id: ProductId);

	/// Open a JSON-RPC connection for a chain. Return a host-assigned
	/// connection id, or `None` when unsupported.
	fn chain_connect(&self, genesis_hash: Vec<u8>) -> Result<Option<u32>, HostRejection>;

	/// Current trusted HOP WSS endpoints for the configured Bulletin chain.
	/// An embedding without HOP configuration returns an empty allowlist.
	async fn allowed_hop_endpoints(
		&self,
		bulletin_genesis_hash: Vec<u8>,
	) -> Result<Vec<String>, HostRejection>;

	/// Open only an exact endpoint from the current trusted Bulletin allowlist.
	/// HOP ids share the chain send/close and response/closed event namespace.
	fn hop_connect(
		&self,
		bulletin_genesis_hash: Vec<u8>,
		endpoint: String,
	) -> Result<Option<u32>, HostRejection>;

	/// Send one JSON-RPC request over a previously opened chain connection.
	/// A rejection loses the request, so the core closes the connection.
	fn chain_send(&self, connection_id: u32, request: String) -> Result<(), HostRejection>;

	/// Close a previously opened chain connection.
	fn chain_close(&self, connection_id: u32) -> Result<(), HostRejection>;

	/// Confirm one user-reviewed core action.
	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, HostRejection>;

    /// Trusted file selection into durable immutable Host custody.
    async fn pick_chat_files(
        &self,
        request: NativeChatFilePickRequest,
    ) -> Result<Vec<NativeChatPickedFile>, HostRejection>;

    /// Exact bounded read from a Host-private immutable source.
    async fn read_chat_file(
        &self,
        source_id: String,
        offset: u64,
        length: u32,
    ) -> Result<Vec<u8>, HostRejection>;

    /// Idempotently release a durable private source.
    async fn release_chat_file(&self, source_id: String) -> Result<(), HostRejection>;

    /// Trusted export consent; `None` means user cancellation.
    async fn begin_chat_file_export(
        &self,
        request: NativeChatFileExportRequest,
    ) -> Result<Option<String>, HostRejection>;

    /// Contiguous bounded write into a partial private export.
    async fn write_chat_file_export(
        &self,
        export_id: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<(), HostRejection>;

    /// Publish an exact-size export through safe native UI.
    async fn finish_chat_file_export(&self, export_id: String) -> Result<(), HostRejection>;

    /// Idempotently discard a partial export, never a completed user export.
    async fn cancel_chat_file_export(&self, export_id: String) -> Result<(), HostRejection>;

	/// Preserve the lifetime of consent for identity and account disclosures.
	async fn confirm_permission(
		&self,
		review: UserConfirmationReview,
	) -> Result<PermissionDecision, HostRejection>;

	/// Look up one preimage value by key. The native shim emits this as the
	/// current item in its subscription stream and calls again after a miss.
	/// Return `None` if the fetch fails. An error ends the lookup.
	async fn lookup_preimage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection>;

    /// Exact-name AccountId32 candidates from the host's configured,
    /// authenticated native username service. Every item must contain 32 bytes;
    /// the core verifies finalized dotNS ownership and the canonical People key.
    async fn identity_username_candidates(
        &self,
        username: String,
        people_chain_genesis_hash: Vec<u8>,
    ) -> Result<Vec<Vec<u8>>, HostRejection>;

	/// Current host theme, named variant included. The native shim emits this
	/// as the current item in its subscription stream.
	fn current_theme(&self) -> Result<latest::HostThemeSubscribeItem, HostRejection>;

	/// Locale the host currently presents its interface in. The native shim
	/// emits this as the current item in its subscription stream.
	fn current_locale(&self) -> Result<crate::latest::HostLocaleSubscribeItem, HostRejection>;

	/// Convert UTC timestamps with the host's calendar and time-zone database.
	async fn localize_timestamps(
		&self,
		request: crate::latest::HostLocaleLocalizeTimestampsRequest,
	) -> Result<crate::latest::HostLocaleLocalizeTimestampsResponse, HostRejection>;

	/// Answer a feature-support query.
	async fn feature_supported(
		&self,
		request: latest::HostFeatureSupportedRequest,
	) -> Result<bool, HostRejection>;

	/// The chains the host builds as V5 general transactions, each with its
	/// transaction extension pipeline. A chain not listed is built as V4.
	async fn transaction_extension_versions(
		&self,
	) -> Result<crate::platform::ExtensionVersionMap, HostRejection>;

	/// Request a product worker transition. `Start` means the host runs the
	/// worker now; `Stop` means it is no longer needed and may stop. Every
	/// transition arrives here, in ledger order: the ones the host asks for
	/// through [`NativeTrUApiHostRuntime::acquire_worker`] and
	/// [`NativeTrUApiHostRuntime::release_worker`], and the ones the core
	/// causes on a product's behalf, such as an open render stream.
	///
	/// Demand is runtime-wide, so this is invoked only on the callbacks the
	/// runtime was built with, never on the per-execution callbacks passed to
	/// [`NativeTrUApiHostRuntime::open_product_execution`]. Can arrive on any
	/// thread, including synchronously on the calling thread during
	/// [`NativeTrUApiHostRuntime::acquire_worker`] and
	/// [`NativeTrUApiHostRuntime::release_worker`], often the caller's own
	/// thread and re-entrantly: hand the transition off rather than blocking
	/// on another thread from inside it.
	fn request_worker_transition(&self, product_id: ProductId, transition: WorkerTransition);

	/// The product's worker crashed `crashes` times in a row while it was
	/// needed: tell the user that product is not working. The core keeps
	/// starting it again, waiting longer each time, so this needs no answer.
	/// Can arrive on any thread.
	fn worker_crashing(&self, product_id: ProductId, crashes: u32);

	/// A device finished pairing with this signing host.
	///
	/// The core has no chat of its own, so announcing the new device to the
	/// user's existing contacts is the host's to do. At least once per
	/// pairing, and the host keeps its own record of which devices it has
	/// already seen: a resumed pairing reports nothing and the core has no
	/// list to replay.
	///
	/// Arrives on the thread answering the handshake, while the pairing call
	/// is still running: hand the device off rather than announcing it
	/// inline.
	fn device_paired(&self, device: PairedSsoPeer);

	/// Whether durable transactions are still awaiting a verdict. `true`
	/// means keep a background task running that awaits
	/// [`NativeTrUApiHostRuntime::run_durable_recovery`]; `false` that
	/// nothing needs it any more. Reported on change, starting with the state
	/// the runtime finds at launch.
	///
	/// Runtime-wide, so invoked only on the callbacks the runtime was built
	/// with. Arrives on a core thread: hand it off rather than blocking.
	fn durable_work_changed(&self, pending: bool);

	/// The 32-byte id of the current app installation, created on first use.
	/// Item keys of NFT purses are derived under it, so it must be the one
	/// the host registers for recovery.
	///
	/// Runtime-wide, so invoked only on the callbacks the runtime was built
	/// with.
	async fn current_installation(&self) -> Result<Vec<u8>, HostRejection>;

	/// Read a value the host keeps encrypted at rest: the Keychain on iOS,
	/// encrypted preferences on Android. Return `None` when nothing is stored
	/// under `key`, and an error when the store cannot be read or the value
	/// no longer decrypts.
	///
	/// Runtime-wide, so invoked only on the callbacks the runtime was built
	/// with.
	async fn encrypted_storage_read(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection>;

	/// Store `value` under `key`, encrypted at rest and excluded from backups,
	/// replacing any earlier value.
	///
	/// Runtime-wide, so invoked only on the callbacks the runtime was built
	/// with.
	async fn encrypted_storage_write(
		&self,
		key: Vec<u8>,
		value: Vec<u8>,
	) -> Result<(), HostRejection>;

	/// Delete the value stored under `key`. Deleting nothing succeeds.
	///
	/// Runtime-wide, so invoked only on the callbacks the runtime was built
	/// with.
	async fn encrypted_storage_delete(&self, key: Vec<u8>) -> Result<(), HostRejection>;

	// The host answers storage calls with v01's error: `latest` names v02's,
	// which UniFFI does not export.
	/// Read a value from the host's scoped key-value store.
	async fn local_storage_read(
		&self,
		key: String,
	) -> Result<Option<Vec<u8>>, truapi::v01::HostLocalStorageReadError>;
	/// Write a value to the host's scoped key-value store.
	async fn local_storage_write(
		&self,
		key: String,
		value: Vec<u8>,
	) -> Result<(), truapi::v01::HostLocalStorageReadError>;
	/// Clear a value from the host's scoped key-value store.
	async fn local_storage_clear(
		&self,
		key: String,
	) -> Result<(), truapi::v01::HostLocalStorageReadError>;
	/// Remove every value `product_id` owns from the host's scoped key-value
	/// store. Idempotent.
	///
	/// Runtime-wide, so invoked only on the callbacks the runtime was built
	/// with, from [`NativeTrUApiHostRuntime::clear_product_state`]: a product
	/// that is not running has no callbacks of its own.
	async fn clear_product_storage(
		&self,
		product_id: ProductId,
	) -> Result<(), truapi::v01::HostLocalStorageReadError>;

	/// Record a pending operation, whose id keeps the product's worker alive
	/// until it ends.
	async fn begin_operation(
		&self,
		product_id: ProductId,
		label: String,
	) -> Result<u32, HostRejection>;
	/// End a pending operation. Idempotent: an unknown or already-ended id
	/// succeeds, so a retry after an ambiguous failure is safe.
	async fn end_operation(&self, product_id: ProductId, id: u32) -> Result<(), HostRejection>;
}

/// Native Chat storage and UI adapter. Hosts that support the Chat modality
/// pass an implementation to
/// [`NativeTrUApiHostRuntime::open_product_execution`]; hosts that do not
/// simply pass `None`. Callbacks run on the process-wide dispatch pool shared by
/// every product execution.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeChatCallbacks: Send + Sync {
	/// Create or resolve a native product Chat room. `room_id` is the id that
	/// the core resolved for the room, and every later call names the room with
	/// it: the id that the core derived, or, for a product built against the
	/// earlier client, the id that the product gave.
	async fn create_room(
		&self,
		room_id: String,
		name: String,
		icon: String,
	) -> Result<latest::ChatRoomRegistrationStatus, HostRejection>;

	/// Register or resolve a native product Chat bot.
	async fn register_bot(
		&self,
		bot_id: String,
		name: String,
		icon: String,
	) -> Result<latest::ChatBotRegistrationStatus, HostRejection>;

	/// Persist a product-authored message in native Chat storage. A host that
	/// cannot render a given content variant returns a rejection for it.
	///
	/// The returned id is [`HostChatPostMessageResponse`]'s `message_id`, which
	/// chat actions carry back for as long as the host stores this message.
	///
	/// `alt` is the product's one-line description of the message, for places
	/// that list it without drawing it, such as a chat list preview.
	///
	/// [`HostChatPostMessageResponse`]: truapi::latest::HostChatPostMessageResponse
	async fn post_message(
		&self,
		room_id: String,
		content: latest::ChatMessageContent,
		alt: Option<String>,
	) -> Result<String, HostRejection>;

	/// Set what a product's native Chat room shows below its messages, and keep
	/// it until the product sets another. The core has already checked the
	/// product created the room. A room the product never set a footer on shows
	/// the text input.
	async fn set_room_footer(
		&self,
		room_id: String,
		footer: latest::ChatRoomFooter,
	) -> Result<(), HostRejection>;

	/// Return the current product-scoped native Chat room list.
	async fn list_rooms(&self) -> Result<Vec<latest::ChatRoom>, HostRejection>;
}

/// Native game-reminder adapter. Hosts that can hold reminders pass an
/// implementation to [`NativeTrUApiHostRuntime::open_product_execution`];
/// hosts without one pass `None`. Both callbacks are async, so a host may hop
/// to its own thread to answer without blocking the core's dispatch pool.
///
/// The execution is bound to one product, so neither call names it. The host
/// owns the reminder: see [`crate::platform::GamePlatform`] for what it must
/// do with one.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeGameCallbacks: Send + Sync {
	/// Hold `starts_at` (Unix milliseconds, UTC) as this product's reminder,
	/// replacing any it holds.
	async fn schedule_reminder(&self, starts_at: u64) -> Result<(), HostRejection>;

	/// Drop this product's reminder. Idempotent.
	async fn cancel_reminder(&self) -> Result<(), HostRejection>;
}

/// Native contacts adapter. A host with a contact list and a picker passes an
/// implementation to [`NativeTrUApiHostRuntime::set_contacts_callbacks`]; one
/// without leaves `contacts.pick` answering `Unsupported`.
///
/// The lookup and the usernames run inline, because each is a store read the
/// host already has in hand. Presenting the picker is async, because it is the
/// user.
///
/// No account reaches a product, and the accounts on the list never reach the
/// core: it asks only about the handles a transaction names, and the picker
/// returns the one person the user chose. Usernames reach the core only
/// through [`Self::contact_usernames`], for the game product.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeContactsCallbacks: Send + Sync {
	/// Resolve `lookup.handles` to the contacts they name: one entry per
	/// handle, in order, `None` where no current, unblocked contact hashes to
	/// it. See [`crate::platform::HostContactLookup`] for the hash.
	fn contacts(
		&self,
		lookup: crate::platform::HostContactLookup,
	) -> Result<crate::platform::HostContactMatches, HostRejection>;

	/// Present the picker on behalf of `product_id` and report what the user
	/// did. A host with no contacts answers `NoContacts`
	/// instead of drawing an empty overlay.
	async fn pick_contact(
		&self,
		product_id: ProductId,
	) -> Result<crate::platform::HostContactPick, HostRejection>;

	/// Edit the complete selected audience in host-owned UI.
	async fn pick_contacts(
		&self,
		product_id: ProductId,
		selection: crate::platform::ContactSelection,
	) -> Result<crate::platform::HostContactsPick, HostRejection>;

	/// Replace the names drawn over a product surface without returning names.
	async fn place_contact_labels(
		&self,
		product_id: ProductId,
		placed: crate::platform::PlacedContactLabels,
	) -> Result<(), crate::latest::HostContactsPlaceLabelsError>;

	/// List the dotNS usernames of the unblocked contacts the picker would
	/// offer, asked on behalf of `product_id`.
	///
	/// The core asks only for the game product. A host that does not list
	/// usernames answers `Unsupported`.
	fn contact_usernames(
		&self,
		product_id: ProductId,
	) -> Result<crate::platform::HostContactUsernames, HostRejection>;
}

/// Native payment engine, which pays from the user's balance to an account.
/// A host passes an implementation to
/// [`NativeTrUApiHostRuntime::set_payment_callbacks`]. The core decides which
/// payments to follow and asks through [`Self::follow_payment`]; the host
/// pushes what its engine reports with
/// [`NativeTrUApiHostRuntime::notify_payment_status`].
///
/// [`NativeTrUApiHostRuntime::set_payment_callbacks`]: super::NativeTrUApiHostRuntime::set_payment_callbacks
/// [`NativeTrUApiHostRuntime::notify_payment_status`]: super::NativeTrUApiHostRuntime::notify_payment_status
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativePaymentCallbacks: Send + Sync {
	/// Ask the user to approve payment `request` for `product_id`, returning
	/// once the user has decided: `Ok` when they authorized it and the host
	/// took it on. Its id is unique across products. Its amount is a decimal
	/// string of CASH units.
	async fn request_payment(
		&self,
		product_id: ProductId,
		request: latest::HostPaymentRequest,
	) -> Result<(), latest::HostPaymentError>;

	/// Follow `product_id`'s payment `id` on the engine, pushing each status
	/// it reports through `notify_payment_status`, and return when the
	/// engine's stream ends. `PaymentNotFound` when the engine holds no such
	/// payment. The core drops the call once it has a final status.
	async fn follow_payment(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
	) -> Result<(), latest::HostPaymentStatusSubscribeError>;
}

/// Native top-up engine, which claims a source's funds into the user's
/// balance. A host passes an implementation to
/// [`NativeTrUApiHostRuntime::set_top_up_callbacks`]. The core decides which
/// top-ups to follow and asks through [`Self::follow_top_up`]; the host pushes
/// what its engine reports with
/// [`NativeTrUApiHostRuntime::notify_top_up_status`].
///
/// [`NativeTrUApiHostRuntime::set_top_up_callbacks`]: super::NativeTrUApiHostRuntime::set_top_up_callbacks
/// [`NativeTrUApiHostRuntime::notify_top_up_status`]: super::NativeTrUApiHostRuntime::notify_top_up_status
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeTopUpCallbacks: Send + Sync {
	/// Start top-up `request` for `product_id`, returning once the host has
	/// accepted it. Its amount is a decimal string of CASH units.
	async fn top_up(
		&self,
		product_id: ProductId,
		request: latest::HostPaymentTopUpRequest,
	) -> Result<(), latest::HostPaymentTopUpError>;

	/// Follow `product_id`'s top-up `id` on the engine, pushing each status
	/// it reports through `notify_top_up_status`, and return when the
	/// engine's stream ends. `TopUpNotFound` when the engine holds no such
	/// top-up. The core drops the call once it has a final status.
	async fn follow_top_up(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
	) -> Result<(), latest::HostPaymentTopUpStatusSubscribeError>;
}

/// Native balance view, which shares the user's spendable balance with a
/// product. A host passes an implementation to
/// [`NativeTrUApiHostRuntime::set_balance_callbacks`]. The core follows the
/// balance while a product does, through [`Self::follow_balance`]; the host
/// pushes each balance with [`NativeTrUApiHostRuntime::notify_balance`].
///
/// [`NativeTrUApiHostRuntime::set_balance_callbacks`]: super::NativeTrUApiHostRuntime::set_balance_callbacks
/// [`NativeTrUApiHostRuntime::notify_balance`]: super::NativeTrUApiHostRuntime::notify_balance
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeBalanceCallbacks: Send + Sync {
	/// Follow the user's spendable balance, pushing the current one and each
	/// change through `notify_balance`, and return when the stream ends. The
	/// core drops the call once no product follows the balance, and calls
	/// again when one does.
	async fn follow_balance(&self) -> Result<(), HostRejection>;
}

/// Native form of [`crate::platform::ScannerPlatform`], whose rules it follows.
/// Installed with [`NativeTrUApiHostRuntime::set_scanner_callbacks`].
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeScannerCallbacks: Send + Sync {
	/// Open the viewfinder on behalf of `product_id`'s execution of
	/// `execution_kind` and report how it ended.
	async fn scan_code(
		&self,
		product_id: ProductId,
		execution_kind: crate::platform::ExecutableKind,
		request: latest::HostScannerScanRequest,
	) -> Result<crate::platform::HostScan, HostRejection>;
}

/// Native side of the stack's descriptor refresh. A host passes an
/// implementation to [`NativeTrUApiHostRuntime::set_stack_callbacks`]; without
/// one the core stays on the copy it started from.
///
/// [`NativeTrUApiHostRuntime::set_stack_callbacks`]: super::NativeTrUApiHostRuntime::set_stack_callbacks
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeStackCallbacks: Send + Sync {
	/// Fetch the stack's descriptor over HTTP, as `request` describes, with
	/// the host's HTTP client. Fail when the server gave no usable answer:
	/// the status reports the failure's reason. The core awaits this on a
	/// background thread, and counts a fetch that takes too long as failed.
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchResponse, HostRejection>;

	/// The stack's status, once when the callbacks are installed and again
	/// whenever it changes. Arrives on a core thread: hand it off rather than
	/// blocking.
	fn stack_changed(&self, status: StackStatus);
}

/// Native funding overlay. A host with a funding modality passes an
/// implementation to [`NativeTrUApiHostRuntime::set_funding_callbacks`];
/// without one, funding requests answer `Unsupported`.
///
/// [`NativeTrUApiHostRuntime::set_funding_callbacks`]: super::NativeTrUApiHostRuntime::set_funding_callbacks
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeFundingCallbacks: Send + Sync {
	/// Show the funding overlay for session `intent`, which `product_id`
	/// opened, or the host itself when `None`, on the screen `direction`
	/// names, and report whether the user started or dismissed it. `amount`
	/// is a decimal string of CASH units. A `cancel_funding` while the
	/// overlay is up drops this call, which cancels the Swift `Task` or the
	/// Kotlin coroutine running it: take the overlay down on cancellation
	/// (`withTaskCancellationHandler`, `invokeOnCancellation`).
	async fn present_funding(
		&self,
		product_id: Option<ProductId>,
		intent: String,
		direction: latest::FundingDirection,
		amount: Option<u128>,
	) -> Result<crate::platform::FundingPresentOutcome, HostRejection>;

	/// Provider `provider_id` asked to show a screen for session `intent`.
	/// The core holds it until the host calls `open_provider_frame(intent)`:
	/// at once while the user looks at the session, otherwise once the user
	/// taps a notice that the provider wants to show something.
	fn provider_frame_requested(&self, provider_id: ProductId, intent: String);

	/// Show `target` for provider `provider_id`'s session `intent` in a frame
	/// the host owns, and report how it closed. Called only once the host
	/// opened the request `provider_frame_requested` announced. A page is a
	/// checked https URL: answer `Returned` when it reaches its return URL.
	/// The core closes the frame through `close_provider_frame` once the
	/// session's payment moved.
	async fn present_provider_frame(
		&self,
		provider_id: ProductId,
		intent: String,
		target: latest::FundingFrameTarget,
	) -> Result<latest::FundingFrameOutcome, HostRejection>;

	/// Close the frame `present_provider_frame` shows for provider
	/// `provider_id`'s session `intent`, answering that call `Closed`. Does
	/// nothing when no frame is open for it.
	fn close_provider_frame(&self, provider_id: ProductId, intent: String);

	/// The country the user is likely in, as an ISO 3166-1 alpha-2 code:
	/// the device's coarse location when already permitted, then its SIM or
	/// network country, then its locale's region. Never asks for a
	/// permission. `None` when nothing says.
	async fn detected_country(&self) -> Option<String>;

	/// Funding state the host reads back from the runtime changed: `kind`
	/// says what, `intent` which session, `None` for `Providers`. The core has updated what the
	/// runtime answers before it calls.
	fn funding_changed(&self, intent: Option<String>, kind: super::funding_feed::FundingChangeKind);
}
