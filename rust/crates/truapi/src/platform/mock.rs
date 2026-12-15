//! In-memory mock [`Platform`] for tests and host simulators.
//!
//! `MockPlatform` implements every capability trait with deterministic,
//! configurable behavior and no OS, device, or network dependency: storage is
//! an in-memory map, permission prompts answer from a fixed per-capability
//! policy (no UI), navigation and notifications are recorded, and chain access
//! returns a configurable connection. Because the protocol logic lives in
//! `truapi`, a `MockPlatform` wired into the core yields a faithful host
//! whose only mocked surface is the OS-primitive seam.
//!
//! Behavior is a [`MockConfig`](crate::platform::mock::MockConfig) read on every call:
//! per-capability permission policy, feature support, theme, confirmation answer,
//! [`ChainBehavior`](crate::platform::mock::ChainBehavior), and
//! [`MockFaults`](crate::platform::mock::MockFaults) error injection. Recordings (`navigations`,
//! `pushed_notifications`, `confirmations`, `auth_states`, `sent_rpc`, …) are
//! the test oracles.
//!
//! Signing and login require a paired wallet answering over the statement-store
//! channel. With [`ChainBehavior::Silent`](crate::platform::mock::ChainBehavior::Silent) the chain
//! connection records outbound requests and never answers, so those flows park; use
//! [`ChainBehavior::Scripted`](crate::platform::mock::ChainBehavior::Scripted) to feed canned
//! response frames.
//!
//! Preimage submission is core-owned on current core (the core builds, signs,
//! and submits the Bulletin `TransactionStorage.store` transaction itself), so
//! the mock only implements host-side content retrieval via `lookup_preimage`.
//! Seed retrievable content with
//! [`MockPlatform::insert_preimage`](crate::platform::mock::MockPlatform::insert_preimage).

use std::{
	collections::{BTreeMap, HashMap},
	pin::Pin,
	sync::{
		Arc, Mutex,
		atomic::{AtomicBool, AtomicU32, Ordering},
	},
	task::{Context, Poll},
};

use futures::{
	Stream, StreamExt,
	channel::mpsc,
	stream::{self, BoxStream},
};

use truapi::latest;

use crate::{
	host_logic::chat_rooms::{
		self, ChatFeedApply, ChatFeedApplyOutcome, ChatFeedMatches, ChatFeedRead,
		ChatFeedRoomSnapshot, ChatFeedWrite, ChatMessageAuthor, ChatStoredMessage,
	},
	platform::{
		AuthPresenter, AuthState, ChainProvider, ChatFeedOutcome, ChatPlatform,
		ChatRoomChangeOutcome, ChatRoomState, CoreStorage, CoreStorageKey, Features, HostScan,
		JsonRpcConnection, LocaleHost, Navigation, Notifications, PermissionDecision, Permissions,
		PreimageHost, ProductContext, ProductId, ProductStorage, ProductStorageKey, ProviderError,
		ScannerPlatform, ThemeHost, UserConfirmation, UserConfirmationReview,
	},
	runtime::ChatFeedStorage,
};

/// How the mock answers a permission prompt for one capability.
#[derive(Clone, Copy, Default)]
pub enum PermissionPolicy {
	/// Grant without prompting.
	#[default]
	AllowAll,
	/// Deny.
	DenyAll,
}

impl PermissionPolicy {
	fn granted(self) -> bool {
		matches!(self, PermissionPolicy::AllowAll)
	}
}

/// The kind of action the core asked the host to confirm. Recorded on every
/// `confirm_user_action` so tests can assert what the core tried to do
/// (e.g. that a sign-payload review fired) even when the chain parks afterward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmKind {
	/// [`UserConfirmationReview::SignPayload`].
	SignPayload,
	/// [`UserConfirmationReview::SignRaw`].
	SignRaw,
	/// [`UserConfirmationReview::CreateTransaction`].
	CreateTransaction,
	/// [`UserConfirmationReview::AccountAlias`].
	AccountAlias,
	/// [`UserConfirmationReview::CreateProof`].
	CreateProof,
	/// [`UserConfirmationReview::ResourceAllocation`].
	ResourceAllocation,
	/// [`UserConfirmationReview::IdentityDisclosure`].
	IdentityDisclosure,
	/// [`UserConfirmationReview::AccountAccess`].
	AccountAccess,
	/// [`UserConfirmationReview::StatementStoreProductSign`].
	StatementStoreProductSign,
	/// [`UserConfirmationReview::SignVrf`].
	SignVrf,
	/// [`UserConfirmationReview::ProductSubtree`].
	ProductSubtree,
	/// [`UserConfirmationReview::NftPurseDrain`].
	NftPurseDrain,
	/// [`UserConfirmationReview::Content`].
	Content,
	/// [`UserConfirmationReview::Honour`].
	Honour,
}

impl ConfirmKind {
	fn of(review: &UserConfirmationReview) -> Self {
		match review {
			UserConfirmationReview::SignPayload(_) => ConfirmKind::SignPayload,
			UserConfirmationReview::SignRaw(_) => ConfirmKind::SignRaw,
			UserConfirmationReview::CreateTransaction(_) => ConfirmKind::CreateTransaction,
			UserConfirmationReview::AccountAlias(_) => ConfirmKind::AccountAlias,
			UserConfirmationReview::CreateProof(_) => ConfirmKind::CreateProof,
			UserConfirmationReview::ResourceAllocation(_) => ConfirmKind::ResourceAllocation,
			UserConfirmationReview::IdentityDisclosure(_) => ConfirmKind::IdentityDisclosure,
			UserConfirmationReview::AccountAccess(_) => ConfirmKind::AccountAccess,
			UserConfirmationReview::StatementStoreProductSign(_) => {
				ConfirmKind::StatementStoreProductSign
			},
			UserConfirmationReview::SignVrf(_) => ConfirmKind::SignVrf,
			UserConfirmationReview::ProductSubtree(_) => ConfirmKind::ProductSubtree,
			UserConfirmationReview::NftPurseDrain(_) => ConfirmKind::NftPurseDrain,
			UserConfirmationReview::Content(_) => ConfirmKind::Content,
			UserConfirmationReview::Honour(_) => ConfirmKind::Honour,
		}
	}
}

/// Which prompt surface a permission decision came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionKind {
	/// An OS capability prompt ([`Permissions::device_permission`]).
	Device,
	/// A remote-capability prompt ([`Permissions::remote_permission`]).
	Remote,
}

/// One permission answer the mock gave, recorded for assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionLogEntry {
	/// The permission's `Display` form, the same key `grant_permission` takes.
	pub tag: String,
	/// What the mock answered.
	pub approved: bool,
	/// Which prompt surface asked.
	pub kind: PermissionKind,
}

/// State of the mock's chain connection, as the host sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChainStatus {
	/// No connection has been opened yet.
	#[default]
	Idle,
	/// At least one connection is open.
	Connected,
	/// [`MockPlatform::simulate_disconnect`] closed the open connections, and
	/// further `connect` calls fail until [`MockPlatform::simulate_reconnect`].
	Disconnected,
}

/// Why [`MockPlatform::store_user_chat_message`] stored nothing.
///
/// Each variant is a case a test can set up and expect. A failed call leaves
/// the room's stored messages as they were.
#[must_use]
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum UserChatMessageError {
	/// The injected chat fault.
	#[error("{reason}")]
	Fault {
		/// The reason the fault was injected with.
		reason: String,
	},
	/// The product hosts no room under this id.
	#[error("the product hosts no chat room {room_id}")]
	UnhostedRoom {
		/// The room asked for.
		room_id: String,
	},
	/// The room holds a message under this id already.
	#[error("chat room {room_id} holds {message_id}")]
	DuplicateId {
		/// The room asked for.
		room_id: String,
		/// The id the room holds.
		message_id: String,
	},
}

/// One chat message the product posted through the mock.
#[derive(Clone)]
pub struct ChatMessageRecord {
	/// Id the mock assigned and returned to the product.
	pub message_id: String,
	/// Room the message was posted to.
	pub room_id: String,
	/// What was posted.
	pub payload: latest::ChatMessageContent,
	/// The product's one-line description of the message.
	pub alt: Option<String>,
}

/// What the product declared for one chat room through the mock.
///
/// The mock does not tell products apart: it keeps every room by its id alone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatRoomDeclarations {
	/// The configuration of the last `create_chat_room`, or `None` for a room
	/// the product did not create through the mock.
	pub config: Option<latest::ChatRoomConfig>,
	/// The last metadata from `set_chat_room_metadata`.
	pub metadata: Option<latest::ChatRoomMetadata>,
	/// The last chat list preview since the last change of `product_source`.
	pub preview: Option<latest::ChatRoomPreview>,
	/// Every feed update the mock applied since the last change of
	/// `product_source`, in order.
	pub feed: Vec<ChatFeedRecord>,
	/// The messages the mock stores for the room, as the chat room rules see
	/// them: the messages that feed updates inserted and the messages of the
	/// user that a test stored.
	pub messages: Vec<ChatStoredMessage>,
}

/// Whether the product hosts the room `room_id` in `rooms`.
fn hosts_chat_room(rooms: &BTreeMap<String, latest::ChatRoom>, room_id: &str) -> bool {
	rooms
		.get(room_id)
		.is_some_and(|room| room.participating_as == latest::ChatRoomParticipation::RoomHost)
}

/// What the mock holds for `read` in room `room_id`. The mock uses the room
/// id as the chat key. `persist` replaces the one the room's configuration
/// gives, when set.
fn read_chat_feed_locked(
	rooms: &BTreeMap<String, latest::ChatRoom>,
	declarations: &BTreeMap<String, ChatRoomDeclarations>,
	room_id: &str,
	read: &ChatFeedRead,
	persist: Option<bool>,
) -> Option<ChatFeedRoomSnapshot> {
	if !hosts_chat_room(rooms, room_id) {
		return None;
	}
	let stored = declarations
		.get(room_id)
		.map(|room| room.messages.as_slice())
		.unwrap_or_default();
	let find = |id: &str| stored.iter().find(|message| message.stored_id == id).cloned();
	let matches = |message_id: &str| ChatFeedMatches {
		pushed: find(&chat_rooms::chat_stored_message_id(room_id, message_id)),
		bare: find(message_id),
	};
	let product_source = declarations
		.get(room_id)
		.and_then(|room| room.config.as_ref())
		.is_some_and(|config| config.product_source);
	Some(ChatFeedRoomSnapshot {
		chat_key: room_id.to_owned(),
		persist: persist.unwrap_or(!product_source),
		target: matches(&read.message_id),
		reply_to: read.reply_to.as_deref().map(matches).unwrap_or_default(),
	})
}

/// Make `write` in `room`, and record `update` as applied.
fn write_chat_feed(
	room: &mut ChatRoomDeclarations,
	write: ChatFeedWrite,
	update: latest::ChatFeedUpdate,
) {
	let persist = write != ChatFeedWrite::ShowOnly;
	match write {
		ChatFeedWrite::Insert { stored_id, .. } => {
			room.messages
				.push(ChatStoredMessage { stored_id, author: ChatMessageAuthor::Product });
		},
		ChatFeedWrite::Delete { stored_id } => {
			room.messages.retain(|message| message.stored_id != stored_id);
		},
		ChatFeedWrite::Edit { .. } |
		ChatFeedWrite::Replace { .. } |
		ChatFeedWrite::PlaceReaction { .. } |
		ChatFeedWrite::RemoveReaction { .. } |
		ChatFeedWrite::SetStatus { .. } |
		ChatFeedWrite::Nothing |
		ChatFeedWrite::ShowOnly => {},
	}
	room.feed.push(ChatFeedRecord { update, persist });
}

/// One feed update that the product sent through the mock.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatFeedRecord {
	/// The update.
	pub update: latest::ChatFeedUpdate,
	/// The host had to store the update, because it keeps the messages of the
	/// room. Otherwise it only shows the update.
	pub persist: bool,
}

/// How the mock's chain connection behaves.
#[derive(Clone, Default)]
pub enum ChainBehavior {
	/// Record outbound requests without replying. Local transaction creation
	/// needs chain metadata; login and statement-store operations also wait
	/// for chain replies. Run those flows under a timeout or use
	/// [`ChainBehavior::Closed`] to observe a disconnect.
	#[default]
	Silent,
	/// Record outbound requests and replay these response frames in order,
	/// then end the stream.
	Scripted(Vec<String>),
	/// Record outbound requests; the response stream ends immediately, so
	/// disconnect/timeout paths can be asserted (fail-fast) rather than parked.
	Closed,
	/// `connect` fails with this reason.
	ConnectError(String),
}

/// Optional error injection. When a field is `Some`, the matching host call
/// returns that error instead of succeeding, exercising the core's
/// error-handling paths.
#[derive(Clone, Default)]
pub struct MockFaults {
	/// Product and core storage reads/writes/clears fail with this reason.
	pub storage_error: Option<String>,
	/// `navigate_to` fails with this reason.
	pub navigate_error: Option<String>,
	/// `push_notification` fails with this reason.
	pub notification_error: Option<String>,
	/// `confirm_user_action` fails with this reason instead of answering.
	///
	/// Distinct from a declined confirmation: the host could not put the
	/// question to the user at all, which the core must not read as a refusal.
	pub confirmation_error: Option<String>,
	/// Device and remote permission prompts fail with this reason.
	pub permission_error: Option<String>,
	/// `feature_supported` fails with this reason.
	pub feature_error: Option<String>,
	/// Chat room, bot, and message calls fail with this reason.
	pub chat_error: Option<String>,
}

/// Behavior knobs for [`MockPlatform`], read on every call.
#[derive(Clone)]
pub struct MockConfig {
	/// Answer for `device_permission`.
	pub device_permissions: PermissionPolicy,
	/// Answer for `remote_permission`.
	pub remote_permissions: PermissionPolicy,
	/// Whether `feature_supported` reports support.
	pub feature_supported: bool,
	/// When set, `feature_supported` answers from `served_chains`, as a real
	/// host does, so a chain outside that set is unsupported. Set by default;
	/// unset reports every chain as supported. The JS mock's `onlyServedChains`
	/// is the same option.
	pub only_served_chains: bool,
	/// Theme emitted by `subscribe_theme`.
	pub theme: latest::ThemeVariant,
	/// BCP 47 language tag the mock reports.
	pub language_tag: String,
	/// Whether `confirm_user_action` confirms reviewed actions.
	/// [`MockPlatform::set_confirm_user_actions`] changes it for one test.
	pub confirm_user_actions: bool,
	/// The genesis hashes `feature_supported` reports as supported when
	/// [`Self::only_served_chains`] is set.
	///
	/// Defaults to the three [`mock_genesis`] chains, the ones
	/// [`mock_genesis::stack`] names and the TypeScript mock serves, so a suite
	/// written against either one is answered the same way.
	pub served_chains: Vec<truapi::Bytes32>,
	/// Chain connection behavior.
	pub chain: ChainBehavior,
	/// Error injection.
	pub faults: MockFaults,
}

impl Default for MockConfig {
	fn default() -> Self {
		Self {
			device_permissions: PermissionPolicy::AllowAll,
			remote_permissions: PermissionPolicy::AllowAll,
			feature_supported: true,
			only_served_chains: true,
			theme: latest::ThemeVariant::Dark,
			language_tag: "en".to_string(),
			confirm_user_actions: true,
			served_chains: vec![
				mock_genesis::PEOPLE,
				mock_genesis::BULLETIN,
				mock_genesis::ASSET_HUB,
			],
			chain: ChainBehavior::Silent,
			faults: MockFaults::default(),
		}
	}
}

/// Delivers a preimage to a lookup that is waiting on its key.
type PreimageSender = mpsc::UnboundedSender<Option<Vec<u8>>>;

/// Lookups waiting on each preimage key.
type PreimageSubscribers = Arc<Mutex<HashMap<Vec<u8>, Vec<PreimageSender>>>>;

/// One open preimage lookup. Dropping it removes its subscriber, and the key
/// once no lookup waits on it, as the JS mock does on unsubscribe.
struct PreimageLookup {
	receiver: mpsc::UnboundedReceiver<Option<Vec<u8>>>,
	key: Vec<u8>,
	subscribers: PreimageSubscribers,
}

impl Stream for PreimageLookup {
	type Item = Option<Vec<u8>>;

	fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
		self.receiver.poll_next_unpin(cx)
	}
}

impl Drop for PreimageLookup {
	fn drop(&mut self) {
		// Closing first marks this lookup's sender closed, so the sweep below
		// removes it along with any other lookup already dropped.
		self.receiver.close();
		let Ok(mut subscribers) = self.subscribers.lock() else { return };
		if let Some(senders) = subscribers.get_mut(&self.key) {
			senders.retain(|sender| !sender.is_closed());
			if senders.is_empty() {
				subscribers.remove(&self.key);
			}
		}
	}
}

/// In-memory mock host platform. Cheap to `clone`; clones share recordings and
/// storage (state is `Arc`ed), so a recording made through one clone is visible
/// through another.
#[derive(Clone)]
pub struct MockPlatform {
	config: Arc<MockConfig>,
	storage: Arc<Mutex<HashMap<String, Vec<u8>>>>,
	preimages: Arc<Mutex<HashMap<Vec<u8>, Vec<u8>>>>,
	navigations: Arc<Mutex<Vec<String>>>,
	notifications: Arc<Mutex<Vec<latest::HostPushNotificationRequest>>>,
	cancelled_notifications: Arc<Mutex<Vec<u32>>>,
	reviews: Arc<Mutex<Vec<UserConfirmationReview>>>,
	auth_states: Arc<Mutex<Vec<AuthState>>>,
	sent_rpc: Arc<Mutex<Vec<String>>>,
	/// Starts at 1: the id is what a product cancels by, and one that treats
	/// 0 as "no id" cannot cancel the first notification it ever schedules.
	next_notification_id: Arc<AtomicU32>,
	/// Explicit per-permission answers, keyed by `Display` form. Set by
	/// `grant_permission` / `revoke_permission`; overrides the config policy.
	permission_decisions: Arc<Mutex<BTreeMap<String, bool>>>,
	/// When set, a permission with no explicit answer is denied instead of
	/// falling back to the config policy.
	enforce_permissions: Arc<AtomicBool>,
	/// The answer reviews get, seeded from `confirm_user_actions`.
	confirming: Arc<AtomicBool>,
	permission_log: Arc<Mutex<Vec<PermissionLogEntry>>>,
	chat_rooms: Arc<Mutex<BTreeMap<String, latest::ChatRoom>>>,
	chat_bots: Arc<Mutex<BTreeMap<String, latest::HostChatRegisterBotRequest>>>,
	chat_messages: Arc<Mutex<Vec<ChatMessageRecord>>>,
	chat_declarations: Arc<Mutex<BTreeMap<String, ChatRoomDeclarations>>>,
	/// Live `subscribe_chat_rooms` streams, fed a fresh list on every change.
	chat_room_subscribers:
		Arc<Mutex<Vec<mpsc::UnboundedSender<latest::HostChatListSubscribeItem>>>>,
	next_chat_message_id: Arc<AtomicU32>,
	/// Current theme. Seeded from the config and replaced by `set_theme`.
	theme: Arc<Mutex<latest::ThemeVariant>>,
	theme_subscribers: Arc<Mutex<Vec<mpsc::UnboundedSender<latest::HostThemeSubscribeItem>>>>,
	/// What the next scan answers. Starts as a dismissal.
	scan_answer: Arc<Mutex<HostScan>>,
	storage_subscribers:
		Arc<Mutex<HashMap<String, Vec<mpsc::UnboundedSender<latest::HostLocalStorageChangeItem>>>>>,
	preimage_subscribers: PreimageSubscribers,
	chain_status: Arc<Mutex<ChainStatus>>,
	/// One per live connection; sending ends that connection's response stream.
	chain_disconnectors: Arc<Mutex<Vec<mpsc::UnboundedSender<()>>>>,
}

impl Default for MockPlatform {
	fn default() -> Self {
		Self::new()
	}
}

impl MockPlatform {
	/// Build a mock platform with default behavior (allow-all permissions,
	/// feature support on, dark theme, auto-confirm, silent chain, no faults).
	pub fn new() -> Self {
		Self::with_config(MockConfig::default())
	}

	/// Build a mock platform with explicit behavior.
	pub fn with_config(config: MockConfig) -> Self {
		let theme = config.theme;
		let confirming = config.confirm_user_actions;
		Self {
			config: Arc::new(config),
			storage: Arc::new(Mutex::new(HashMap::new())),
			preimages: Arc::new(Mutex::new(HashMap::new())),
			navigations: Arc::new(Mutex::new(Vec::new())),
			notifications: Arc::new(Mutex::new(Vec::new())),
			cancelled_notifications: Arc::new(Mutex::new(Vec::new())),
			reviews: Arc::new(Mutex::new(Vec::new())),
			auth_states: Arc::new(Mutex::new(Vec::new())),
			sent_rpc: Arc::new(Mutex::new(Vec::new())),
			next_notification_id: Arc::new(AtomicU32::new(1)),
			permission_decisions: Arc::new(Mutex::new(BTreeMap::new())),
			enforce_permissions: Arc::new(AtomicBool::new(false)),
			confirming: Arc::new(AtomicBool::new(confirming)),
			permission_log: Arc::new(Mutex::new(Vec::new())),
			chat_rooms: Arc::new(Mutex::new(BTreeMap::new())),
			chat_bots: Arc::new(Mutex::new(BTreeMap::new())),
			chat_messages: Arc::new(Mutex::new(Vec::new())),
			chat_declarations: Arc::new(Mutex::new(BTreeMap::new())),
			chat_room_subscribers: Arc::new(Mutex::new(Vec::new())),
			next_chat_message_id: Arc::new(AtomicU32::new(0)),
			theme: Arc::new(Mutex::new(theme)),
			theme_subscribers: Arc::new(Mutex::new(Vec::new())),
			scan_answer: Arc::new(Mutex::new(HostScan::Dismissed)),
			storage_subscribers: Arc::new(Mutex::new(HashMap::new())),
			preimage_subscribers: Arc::new(Mutex::new(HashMap::new())),
			chain_status: Arc::new(Mutex::new(ChainStatus::Idle)),
			chain_disconnectors: Arc::new(Mutex::new(Vec::new())),
		}
	}

	/// URLs the core asked the host to open, in order.
	pub fn navigations(&self) -> Vec<String> {
		self.navigations.lock().expect("navigations poisoned").clone()
	}

	/// Notifications the core asked the host to show, in order.
	pub fn pushed_notifications(&self) -> Vec<latest::HostPushNotificationRequest> {
		self.notifications.lock().expect("notifications poisoned").clone()
	}

	/// Notification ids the core asked the host to cancel, in order.
	pub fn cancelled_notifications(&self) -> Vec<u32> {
		self.cancelled_notifications.lock().expect("cancellations poisoned").clone()
	}

	/// Full confirmation reviews the core requested, in order.
	///
	/// Carries the reviewed payload, not just its kind: a `SignRaw` review
	/// holds the bytes the product asked to have signed, so a test can assert
	/// *what* was put to the user rather than only that something was.
	pub fn reviews(&self) -> Vec<UserConfirmationReview> {
		self.reviews.lock().expect("reviews poisoned").clone()
	}

	/// Confirmation kinds the core requested, in order.
	///
	/// The kind-only view of [`MockPlatform::reviews`], for assertions that
	/// only care that a given prompt fired.
	pub fn confirmations(&self) -> Vec<ConfirmKind> {
		self.reviews
			.lock()
			.expect("reviews poisoned")
			.iter()
			.map(ConfirmKind::of)
			.collect()
	}

	/// Permission answers the mock gave, in order.
	pub fn permission_log(&self) -> Vec<PermissionLogEntry> {
		self.permission_log.lock().expect("permission log poisoned").clone()
	}

	/// Permissions with an explicit grant, in `Display` order.
	pub fn granted_permissions(&self) -> Vec<String> {
		self.permission_decisions
			.lock()
			.expect("permission decisions poisoned")
			.iter()
			.filter(|(_, granted)| **granted)
			.map(|(permission, _)| permission.clone())
			.collect()
	}

	/// Answer `permission` with a grant, whatever the configured policy says.
	///
	/// The key is the permission's SCALE variant tag -- `"Camera"`, or
	/// `"Remote"` for a [`latest::RemotePermission::Remote`] whatever domains
	/// it names.
	pub fn grant_permission(&self, permission: impl Into<String>) {
		self.permission_decisions
			.lock()
			.expect("permission decisions poisoned")
			.insert(permission.into(), true);
	}

	/// Answer `permission` with a denial, whatever the configured policy says.
	pub fn revoke_permission(&self, permission: impl Into<String>) {
		self.permission_decisions
			.lock()
			.expect("permission decisions poisoned")
			.insert(permission.into(), false);
	}

	/// Drop the explicit answer for `permission`, restoring policy fallback.
	pub fn reset_permission(&self, permission: &str) {
		self.permission_decisions
			.lock()
			.expect("permission decisions poisoned")
			.remove(permission);
	}

	/// When enforcing, deny every permission without an explicit grant instead
	/// of falling back to the configured policy. Off by default.
	pub fn set_enforce_permissions(&self, enforce: bool) {
		self.enforce_permissions.store(enforce, Ordering::SeqCst);
	}

	/// Answer one permission prompt and record what was answered.
	fn decide_permission(
		&self,
		kind: PermissionKind,
		permission: String,
		policy: PermissionPolicy,
	) -> bool {
		let explicit = self
			.permission_decisions
			.lock()
			.expect("permission decisions poisoned")
			.get(&permission)
			.copied();
		let granted = match explicit {
			Some(decision) => decision,
			None if self.enforce_permissions.load(Ordering::SeqCst) => false,
			None => policy.granted(),
		};
		self.permission_log
			.lock()
			.expect("permission log poisoned")
			.push(PermissionLogEntry { tag: permission, approved: granted, kind });
		granted
	}

	/// Auth state transitions the core emitted, in order.
	pub fn auth_states(&self) -> Vec<AuthState> {
		self.auth_states.lock().expect("auth states poisoned").clone()
	}

	/// Raw JSON-RPC requests the core sent over the chain connection.
	pub fn sent_rpc(&self) -> Vec<String> {
		self.sent_rpc.lock().expect("sent rpc poisoned").clone()
	}

	/// Seed a preimage so a later [`PreimageHost::lookup_preimage`] resolves it.
	///
	/// On main the core (not the host) builds, signs, and submits the Bulletin
	/// `TransactionStorage.store` transaction; the host's only preimage duty is
	/// content retrieval. This helper lets tests and host simulators pre-load
	/// the content-addressed store the mock's `lookup_preimage` reads from, and
	/// returns the blake2b-256 content address of the value, which is the key
	/// the core looks it up under. Lookups already open for that key receive
	/// the value.
	pub fn insert_preimage(&self, value: Vec<u8>) -> Vec<u8> {
		let key = preimage_key(&value);
		// Held across the store and the push, as `lookup_preimage` holds it
		// across its read and its registration, so no lookup falls between them.
		let mut subscribers =
			self.preimage_subscribers.lock().expect("preimage subscribers poisoned");
		let previous = self
			.preimages
			.lock()
			.expect("preimages poisoned")
			.insert(key.clone(), value.clone());
		// A key names its content, so a value already held is already what every
		// open lookup was given.
		if previous.is_some() {
			return key;
		}
		if let Some(senders) = subscribers.get_mut(&key) {
			senders.retain(|sender| sender.unbounded_send(Some(value.clone())).is_ok());
			if senders.is_empty() {
				subscribers.remove(&key);
			}
		}
		key
	}

	/// Store `value` under `stored_key`, the key the core reads product storage
	/// by, as an entry persisted from an earlier session would be, and notify
	/// that key's subscribers.
	pub fn write_product_storage(&self, stored_key: String, value: Vec<u8>) {
		self.storage
			.lock()
			.expect("storage poisoned")
			.insert(product_key(&stored_key), value.clone());
		self.publish_storage(&stored_key, Some(value));
	}

	/// Drop the recorded navigations.
	pub fn clear_navigations(&self) {
		self.navigations.lock().expect("navigations poisoned").clear();
	}

	/// Drop the recorded shown and cancelled notifications.
	pub fn clear_notifications(&self) {
		self.notifications.lock().expect("notifications poisoned").clear();
		self.cancelled_notifications.lock().expect("cancellations poisoned").clear();
	}

	/// Drop the recorded confirmation reviews.
	pub fn clear_reviews(&self) {
		self.reviews.lock().expect("reviews poisoned").clear();
	}

	/// Drop the recorded permission answers, keeping explicit grants.
	pub fn clear_permission_log(&self) {
		self.permission_log.lock().expect("permission log poisoned").clear();
	}

	/// Drop every explicit permission grant and denial, restoring policy
	/// fallback for all permissions.
	pub fn clear_permission_decisions(&self) {
		self.permission_decisions.lock().expect("permission decisions poisoned").clear();
	}

	/// Drop the recorded auth-state transitions.
	pub fn clear_auth_states(&self) {
		self.auth_states.lock().expect("auth states poisoned").clear();
	}

	/// Drop the recorded outbound JSON-RPC requests.
	pub fn clear_sent_rpc(&self) {
		self.sent_rpc.lock().expect("sent rpc poisoned").clear();
	}

	/// Drop the seeded preimages.
	pub fn clear_preimages(&self) {
		self.preimages.lock().expect("preimages poisoned").clear();
	}

	/// Drop the product and core storage contents.
	pub fn clear_storage(&self) {
		self.storage.lock().expect("storage poisoned").clear();
	}

	/// Product-scoped storage the core has written, as `(key, value)` in key
	/// order, with the internal namespace prefix stripped.
	///
	/// A test asserting what the product stored should read it here rather
	/// than reach into whatever the host keeps underneath: the namespacing is
	/// an implementation detail and tying a suite to it is what makes a host
	/// impossible to replace.
	pub fn product_storage(&self) -> Vec<(String, Vec<u8>)> {
		let prefix = product_key("");
		let mut entries: Vec<(String, Vec<u8>)> = self
			.storage
			.lock()
			.expect("storage poisoned")
			.iter()
			.filter_map(|(key, value)| {
				key.strip_prefix(&prefix).map(|bare| (bare.to_string(), value.clone()))
			})
			.collect();
		entries.sort_by(|(left, _), (right, _)| left.cmp(right));
		entries
	}

	/// Seeded preimages as `(key, value)`, in key order.
	pub fn preimages(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
		let mut entries: Vec<(Vec<u8>, Vec<u8>)> = self
			.preimages
			.lock()
			.expect("preimages poisoned")
			.iter()
			.map(|(key, value)| (key.clone(), value.clone()))
			.collect();
		entries.sort_by(|(left, _), (right, _)| left.cmp(right));
		entries
	}

	/// The theme the mock currently reports.
	pub fn theme(&self) -> latest::ThemeVariant {
		*self.theme.lock().expect("theme poisoned")
	}

	/// Set what the next product scan answers.
	pub fn set_scan_answer(&self, answer: HostScan) {
		*self.scan_answer.lock().expect("scan answer poisoned") = answer;
	}

	/// Answer reviews from now on with `confirm`. A review already answered
	/// keeps its answer, and so does a permission the core has cached.
	/// [`MockPlatform::reset`] restores the configured value.
	pub fn set_confirm_user_actions(&self, confirm: bool) {
		self.confirming.store(confirm, Ordering::SeqCst);
	}

	/// Replace the reported theme and push it to every live subscriber.
	pub fn set_theme(&self, variant: latest::ThemeVariant) {
		*self.theme.lock().expect("theme poisoned") = variant;
		let item = latest::HostThemeSubscribeItem { name: latest::ThemeName::Default, variant };
		self.theme_subscribers
			.lock()
			.expect("theme subscribers poisoned")
			.retain(|subscriber| subscriber.unbounded_send(item.clone()).is_ok());
	}

	/// State of the mock's chain connection.
	pub fn chain_status(&self) -> ChainStatus {
		*self.chain_status.lock().expect("chain status poisoned")
	}

	/// End every live chain connection's response stream and fail subsequent
	/// `connect` calls, as a dropped transport would.
	pub fn simulate_disconnect(&self) {
		*self.chain_status.lock().expect("chain status poisoned") = ChainStatus::Disconnected;
		// Dropping each sender completes the `take_until` future on that
		// connection's response stream, which is what ends it.
		self.chain_disconnectors.lock().expect("chain disconnectors poisoned").clear();
	}

	/// Allow `connect` to succeed again after a simulated disconnect.
	///
	/// Connections closed by the disconnect stay closed: the core reconnects
	/// by opening a new one, which is what this makes possible.
	pub fn simulate_reconnect(&self) {
		*self.chain_status.lock().expect("chain status poisoned") = ChainStatus::Idle;
	}

	/// Chat rooms the product registered, in room-id order.
	pub fn chat_rooms(&self) -> Vec<latest::ChatRoom> {
		self.chat_rooms.lock().expect("chat rooms poisoned").values().cloned().collect()
	}

	/// Chat bots the product registered, in bot-id order.
	pub fn chat_bots(&self) -> Vec<latest::HostChatRegisterBotRequest> {
		self.chat_bots.lock().expect("chat bots poisoned").values().cloned().collect()
	}

	/// Messages the product posted, in order, with the ids the mock assigned.
	pub fn posted_chat_messages(&self) -> Vec<ChatMessageRecord> {
		self.chat_messages.lock().expect("chat messages poisoned").clone()
	}

	/// What the product declared for `room_id`, or `None` for a room it
	/// declared nothing for or deleted.
	pub fn chat_room_declarations(&self, room_id: &str) -> Option<ChatRoomDeclarations> {
		self.chat_declarations
			.lock()
			.expect("chat declarations poisoned")
			.get(room_id)
			.cloned()
	}

	/// Apply `change` to the declarations of `room_id`, or fail with the
	/// injected chat fault. A room that is not in the room list, for example
	/// one deleted while the call was on its way, keeps no declarations.
	fn declare_chat_room(
		&self,
		room_id: String,
		change: impl FnOnce(&mut ChatRoomDeclarations),
	) -> Result<(), latest::GenericError> {
		if let Some(reason) = &self.config.faults.chat_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		// The room list stays locked until the change lands, so a delete cannot
		// run in between and leave declarations behind.
		let rooms = self.chat_rooms.lock().expect("chat rooms poisoned");
		if !rooms.contains_key(&room_id) {
			return Ok(());
		}
		let mut declarations = self.chat_declarations.lock().expect("chat declarations poisoned");
		change(declarations.entry(room_id).or_default());
		Ok(())
	}

	/// Store a message of the host's user in `room_id`, under `message_id`, as
	/// a host stores a message the user sent.
	///
	/// Later feed updates find the message by that id, authored by the user.
	/// Fails with [`UserChatMessageError::Fault`] while a chat fault is
	/// injected, [`UserChatMessageError::UnhostedRoom`] for a room the product
	/// does not host, and [`UserChatMessageError::DuplicateId`] for an id the
	/// room holds already.
	pub fn store_user_chat_message(
		&self,
		room_id: &str,
		message_id: &str,
	) -> Result<(), UserChatMessageError> {
		if let Some(reason) = &self.config.faults.chat_error {
			return Err(UserChatMessageError::Fault { reason: reason.clone() });
		}
		let rooms = self.chat_rooms.lock().expect("chat rooms poisoned");
		if !hosts_chat_room(&rooms, room_id) {
			return Err(UserChatMessageError::UnhostedRoom { room_id: room_id.to_string() });
		}
		let mut declarations = self.chat_declarations.lock().expect("chat declarations poisoned");
		let room = declarations.entry(room_id.to_string()).or_default();
		if room.messages.iter().any(|message| message.stored_id == message_id) {
			return Err(UserChatMessageError::DuplicateId {
				room_id: room_id.to_string(),
				message_id: message_id.to_string(),
			});
		}
		room.messages.push(ChatStoredMessage {
			stored_id: message_id.to_string(),
			author: ChatMessageAuthor::User,
		});
		Ok(())
	}

	/// Keep `config` as the configuration of `room_id`. A change of
	/// `product_source` drops the messages, the feed updates and the preview
	/// of the room, as `chat_room_config_decision` decides for a host.
	fn configure_chat_room(&self, room_id: &str, config: latest::ChatRoomConfig) {
		let source_changed = {
			let mut declarations =
				self.chat_declarations.lock().expect("chat declarations poisoned");
			let room = declarations.entry(room_id.to_string()).or_default();
			let product_source = room.config.as_ref().is_some_and(|config| config.product_source);
			let source_changed = product_source != config.product_source;
			if source_changed {
				room.feed.clear();
				room.messages.clear();
				room.preview = None;
			}
			room.config = Some(config);
			source_changed
		};
		if source_changed {
			self.chat_messages
				.lock()
				.expect("chat messages poisoned")
				.retain(|message| message.room_id != room_id);
		}
	}

	/// Drop the registered rooms and bots and the posted-message log.
	///
	/// Live `subscribe_chat_rooms` streams stay open and see the emptied list,
	/// the same as they would see any other replacement.
	pub fn clear_chat_state(&self) {
		self.chat_rooms.lock().expect("chat rooms poisoned").clear();
		self.chat_bots.lock().expect("chat bots poisoned").clear();
		self.chat_messages.lock().expect("chat messages poisoned").clear();
		self.chat_declarations.lock().expect("chat declarations poisoned").clear();
		self.publish_chat_rooms();
	}

	/// Send the current room list to every live subscriber, dropping the ones
	/// whose stream has been closed.
	fn publish_chat_rooms(&self) {
		let item = latest::HostChatListSubscribeItem { rooms: self.chat_rooms() };
		self.chat_room_subscribers
			.lock()
			.expect("chat subscribers poisoned")
			.retain(|subscriber| subscriber.unbounded_send(item.clone()).is_ok());
	}

	/// Push a product key's new value to every live subscriber of that key.
	fn publish_storage(&self, key: &str, value: Option<Vec<u8>>) {
		let item = latest::HostLocalStorageChangeItem { value };
		let mut subscribers =
			self.storage_subscribers.lock().expect("storage subscribers poisoned");
		let Some(senders) = subscribers.get_mut(key) else {
			return;
		};
		senders.retain(|sender| sender.unbounded_send(item.clone()).is_ok());
		if senders.is_empty() {
			subscribers.remove(key);
		}
	}

	/// Return the mock to its freshly-constructed state, keeping the
	/// [`MockConfig`] it was built with.
	///
	/// Tests reset between cases; doing it in one call is what keeps a
	/// recording from one case out of the assertions of the next.
	pub fn reset(&self) {
		self.clear_navigations();
		self.clear_notifications();
		self.clear_reviews();
		self.clear_permission_log();
		self.clear_permission_decisions();
		self.clear_auth_states();
		self.clear_sent_rpc();
		self.clear_preimages();
		self.clear_storage();
		self.clear_chat_state();
		self.set_theme(self.config.theme);
		self.simulate_reconnect();
		self.set_enforce_permissions(false);
		self.set_confirm_user_actions(self.config.confirm_user_actions);
		self.next_notification_id.store(1, Ordering::SeqCst);
		self.next_chat_message_id.store(0, Ordering::SeqCst);
	}
}

/// Product keys are namespaced from core slots so neither can shadow the other.
fn product_key(key: &str) -> String {
	format!("product:{key}")
}

/// Lowercase hex for a 32-byte key used in a storage slot name.
fn hex_key(bytes: &[u8; 32]) -> String {
	bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Stable string key for a typed core-storage slot.
fn core_key(key: &CoreStorageKey) -> String {
	match key {
		CoreStorageKey::AuthSession => "core:auth-session".to_string(),
		CoreStorageKey::PairingDeviceIdentity => "core:pairing-device-identity".to_string(),
		CoreStorageKey::PermissionAuthorization { scope, request } => {
			format!("core:permission:{scope}:{request:?}")
		},
		CoreStorageKey::AutoSigningKey { product_id } => {
			format!("core:auto-signing-key:{product_id}")
		},
		CoreStorageKey::AutoSigningKeys => "core:auto-signing-keys".to_string(),
		CoreStorageKey::RingVrfRegistry { root_public_key } => {
			format!("core:ring-vrf-registry:{}", hex_key(root_public_key))
		},
		CoreStorageKey::StatementRenewalTargets => "core:statement-renewal-targets".to_string(),
		CoreStorageKey::DeviceEncryptionKey => "core:device-encryption-key".to_string(),
		CoreStorageKey::ProductSubtree { session_id, product_id } => {
			format!("core:product-subtree:{session_id}:{product_id}")
		},
		CoreStorageKey::SsoResponderRequestLedger {
			root_public_key,
			peer_statement_account_id,
			peer_encryption_public_key,
		} => {
			format!(
				"core:sso-responder-ledger:{}:{}:{}",
				hex_key(root_public_key),
				hex_key(peer_statement_account_id),
				hex_key(peer_encryption_public_key)
			)
		},
		CoreStorageKey::ProductManifest { product_label } => {
			format!("core:product-manifest:{product_label}")
		},
		CoreStorageKey::WorkerManifest { product_label } => {
			format!("core:worker-manifest:{product_label}")
		},
		CoreStorageKey::FundingSupport => "core:funding-support".to_string(),
		CoreStorageKey::AppManifest { product_label } => {
			format!("core:app-manifest:{product_label}")
		},
		CoreStorageKey::AllowanceKeys { session_id } => {
			format!("core:allowance-keys:{session_id}")
		},
		CoreStorageKey::LastProcessedPairingStatement => {
			"core:last-processed-pairing-statement".to_string()
		},
		CoreStorageKey::StackRecord { stack_id } => format!("core:stack-record:{stack_id}"),
		CoreStorageKey::SessionTimes => "core:session-times".to_string(),
		CoreStorageKey::PendingSessionRotation => "core:pending-session-rotation".to_string(),
		CoreStorageKey::UndeliveredGrants => "core:undelivered-grants".to_string(),
	}
}

/// Content address of a preimage value: blake2b-256 of the raw bytes.
///
/// This is the same key the core derives before it asks the host to look a
/// preimage up, and the core discards any value whose hash does not match the
/// key it asked for. A key computed any other way is therefore unreachable
/// through the core, however well it round-trips against the mock alone.
fn preimage_key(value: &[u8]) -> Vec<u8> {
	sp_crypto_hashing::blake2_256(value).to_vec()
}

#[async_trait::async_trait]
impl ProductStorage for MockPlatform {
	async fn read(
		&self,
		key: String,
	) -> Result<Option<Vec<u8>>, truapi::v01::HostLocalStorageReadError> {
		if let Some(reason) = &self.config.faults.storage_error {
			return Err(truapi::v01::HostLocalStorageReadError::Unknown { reason: reason.clone() });
		}
		Ok(self.storage.lock().expect("storage poisoned").get(&product_key(&key)).cloned())
	}

	async fn write(
		&self,
		key: String,
		value: Vec<u8>,
	) -> Result<(), truapi::v01::HostLocalStorageReadError> {
		if let Some(reason) = &self.config.faults.storage_error {
			return Err(truapi::v01::HostLocalStorageReadError::Unknown { reason: reason.clone() });
		}
		self.storage
			.lock()
			.expect("storage poisoned")
			.insert(product_key(&key), value.clone());
		self.publish_storage(&key, Some(value));
		Ok(())
	}

	async fn clear(&self, key: String) -> Result<(), truapi::v01::HostLocalStorageReadError> {
		if let Some(reason) = &self.config.faults.storage_error {
			return Err(truapi::v01::HostLocalStorageReadError::Unknown { reason: reason.clone() });
		}
		self.storage.lock().expect("storage poisoned").remove(&product_key(&key));
		self.publish_storage(&key, None);
		Ok(())
	}

	async fn clear_product(
		&self,
		product_id: ProductId,
	) -> Result<(), truapi::v01::HostLocalStorageReadError> {
		if let Some(reason) = &self.config.faults.storage_error {
			return Err(truapi::v01::HostLocalStorageReadError::Unknown { reason: reason.clone() });
		}
		let owned = ProductStorageKey::owner_prefix(&product_id);
		self.storage
			.lock()
			.expect("storage poisoned")
			.retain(|key, _| !key.starts_with(&product_key(&owned)));
		let subscribed: Vec<String> = self
			.storage_subscribers
			.lock()
			.expect("storage subscribers poisoned")
			.keys()
			.filter(|key| key.starts_with(&owned))
			.cloned()
			.collect();
		for key in subscribed {
			self.publish_storage(&key, None);
		}
		Ok(())
	}

	fn subscribe_storage(
		&self,
		key: String,
	) -> BoxStream<'static, Result<latest::HostLocalStorageChangeItem, latest::GenericError>> {
		let (sender, receiver) = mpsc::unbounded();
		// Seed the current value before registering, so a subscriber that never
		// sees a write still sees what it subscribed to.
		sender
			.unbounded_send(latest::HostLocalStorageChangeItem {
				value: self
					.storage
					.lock()
					.expect("storage poisoned")
					.get(&product_key(&key))
					.cloned(),
			})
			.expect("a fresh receiver is open");
		self.storage_subscribers
			.lock()
			.expect("storage subscribers poisoned")
			.entry(key)
			.or_default()
			.push(sender);
		Box::pin(receiver.map(Ok))
	}
}

#[async_trait::async_trait]
impl CoreStorage for MockPlatform {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, latest::GenericError> {
		if let Some(reason) = &self.config.faults.storage_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		Ok(self.storage.lock().expect("storage poisoned").get(&core_key(&key)).cloned())
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), latest::GenericError> {
		if let Some(reason) = &self.config.faults.storage_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		self.storage.lock().expect("storage poisoned").insert(core_key(&key), value);
		Ok(())
	}

	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), latest::GenericError> {
		if let Some(reason) = &self.config.faults.storage_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		self.storage.lock().expect("storage poisoned").remove(&core_key(&key));
		Ok(())
	}
}

#[async_trait::async_trait]
impl Navigation for MockPlatform {
	async fn navigate_to(&self, url: String) -> Result<(), latest::HostNavigateToError> {
		if let Some(reason) = &self.config.faults.navigate_error {
			return Err(latest::HostNavigateToError::Unknown { reason: reason.clone() });
		}
		self.navigations.lock().expect("navigations poisoned").push(url);
		Ok(())
	}
}

#[async_trait::async_trait]
impl Notifications for MockPlatform {
	async fn push_notification(
		&self,
		notification: latest::HostPushNotificationRequest,
	) -> Result<latest::HostPushNotificationResponse, latest::GenericError> {
		if let Some(reason) = &self.config.faults.notification_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		self.notifications.lock().expect("notifications poisoned").push(notification);
		let id = self.next_notification_id.fetch_add(1, Ordering::SeqCst);
		Ok(latest::HostPushNotificationResponse { id })
	}

	async fn cancel_notification(&self, id: u32) -> Result<(), latest::GenericError> {
		self.cancelled_notifications.lock().expect("cancellations poisoned").push(id);
		Ok(())
	}
}

/// A stack for tests that need particular genesis hashes: network `mock`
/// under the `paseo` TLD, without a relay.
pub fn mock_stack(
	people: truapi::Bytes32,
	bulletin: truapi::Bytes32,
	asset_hub: truapi::Bytes32,
) -> crate::platform::Stack {
	let identity =
		crate::platform::StackIdentity { id: "mock".to_string(), generation: "mock".to_string() };
	let chains = crate::platform::StackChains { relay: None, asset_hub, people, bulletin };
	let reserved_values = crate::platform::ReservedValuesPolicy::default();
	crate::platform::Stack::new(
		identity,
		"mock".to_string(),
		"paseo".to_string(),
		chains,
		Vec::new(),
		&reserved_values,
	)
	.expect("a mock stack names no reserved value")
}

/// Placeholder genesis hashes for the chains a mock host serves.
///
/// The TypeScript mock exports the same three under `MOCK_GENESIS`, byte for
/// byte, so a fixture naming a chain by hash means the same chain to both.
/// They are placeholders and match no real network.
pub mod mock_genesis {
	/// Genesis hash the mock reports for the people chain.
	pub const PEOPLE: truapi::Bytes32 = [0x11; 32];
	/// Genesis hash the mock reports for the bulletin chain.
	pub const BULLETIN: truapi::Bytes32 = [0x22; 32];
	/// Genesis hash the mock reports for the asset hub chain.
	pub const ASSET_HUB: truapi::Bytes32 = [0x33; 32];

	/// The stack a mock host runs: [`super::mock_stack`] over the three mock
	/// chains.
	pub fn stack() -> crate::platform::Stack {
		super::mock_stack(PEOPLE, BULLETIN, ASSET_HUB)
	}
}

/// A mock policy is two-valued, so a grant is durable and a refusal is durable.
/// `AllowOnce` is a host answer the mock has no knob to ask for.
fn decision(granted: bool) -> PermissionDecision {
	if granted { PermissionDecision::AllowAlways } else { PermissionDecision::Deny }
}

#[async_trait::async_trait]
impl Permissions for MockPlatform {
	async fn device_permission(
		&self,
		_product: &ProductContext,
		request: latest::HostDevicePermissionRequest,
	) -> Result<PermissionDecision, latest::GenericError> {
		if let Some(reason) = &self.config.faults.permission_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		// Keyed by variant name, not the prose `Display`, so a grant can be set
		// ahead of the request. The generated TypeScript mock uses the same keys.
		let key: &'static str = (&request).into();
		Ok(decision(self.decide_permission(
			PermissionKind::Device,
			key.to_string(),
			self.config.device_permissions,
		)))
	}

	async fn remote_permission(
		&self,
		_product: &ProductContext,
		request: latest::RemotePermissionRequest,
	) -> Result<PermissionDecision, latest::GenericError> {
		if let Some(reason) = &self.config.faults.permission_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		let key: &'static str = (&request.permission).into();
		Ok(decision(self.decide_permission(
			PermissionKind::Remote,
			key.to_string(),
			self.config.remote_permissions,
		)))
	}
}

impl crate::platform::ExtrinsicVersionHost for MockPlatform {}

#[async_trait::async_trait]
impl Features for MockPlatform {
	async fn feature_supported(
		&self,
		request: latest::HostFeatureSupportedRequest,
	) -> Result<latest::HostFeatureSupportedResponse, latest::GenericError> {
		if let Some(reason) = &self.config.faults.feature_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		let served = match request {
			latest::HostFeatureSupportedRequest::Chain { genesis_hash } => {
				!self.config.only_served_chains ||
					self.config
						.served_chains
						.iter()
						.any(|served| served.as_slice() == genesis_hash.as_slice())
			},
			// The core answers the materials question, never a platform.
			latest::HostFeatureSupportedRequest::Materials { .. } => false,
		};
		Ok(latest::HostFeatureSupportedResponse {
			supported: self.config.feature_supported && served,
		})
	}
}

/// A configurable chain connection: records outbound requests, and either
/// stays silent (`responses` `None`) or replays canned frames.
struct MockConnection {
	sent: Arc<Mutex<Vec<String>>>,
	responses: Option<Vec<String>>,
	/// Taken by the first `responses()` call; firing ends that stream.
	disconnected: Mutex<Option<mpsc::UnboundedReceiver<()>>>,
}

impl JsonRpcConnection for MockConnection {
	fn send(&self, request: String) {
		self.sent.lock().expect("sent rpc poisoned").push(request);
	}

	fn responses(&self) -> BoxStream<'static, String> {
		let base: BoxStream<'static, String> = match &self.responses {
			None => Box::pin(stream::pending()),
			Some(frames) => Box::pin(stream::iter(frames.clone())),
		};
		let Some(disconnected) =
			self.disconnected.lock().expect("disconnect signal poisoned").take()
		else {
			// Only the first stream carries the signal; later ones behave as
			// before, which is enough for the single-stream core.
			return base;
		};
		Box::pin(base.take_until(disconnected.into_future()))
	}

	// No real transport to release. A `None` (silent) `responses()` stream stays
	// pending after close(); scripted/`Closed` behaviors terminate on their own.
	fn close(&self) {}
}

#[async_trait::async_trait]
impl ChainProvider for MockPlatform {
	async fn connect(
		&self,
		_genesis_hash: [u8; 32],
	) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
		if self.chain_status() == ChainStatus::Disconnected {
			return Err(ProviderError::Host { reason: "mock chain is disconnected".to_string() });
		}
		if let ChainBehavior::ConnectError(reason) = &self.config.chain {
			return Err(ProviderError::Host { reason: reason.clone() });
		}
		let responses = match &self.config.chain {
			ChainBehavior::Silent => None,
			ChainBehavior::Scripted(frames) => Some(frames.clone()),
			ChainBehavior::Closed => Some(Vec::new()),
			ChainBehavior::ConnectError(_) => unreachable!("handled above"),
		};
		let (disconnector, disconnected) = mpsc::unbounded();
		self.chain_disconnectors
			.lock()
			.expect("chain disconnectors poisoned")
			.push(disconnector);
		*self.chain_status.lock().expect("chain status poisoned") = ChainStatus::Connected;
		Ok(Box::new(MockConnection {
			sent: self.sent_rpc.clone(),
			responses,
			disconnected: Mutex::new(Some(disconnected)),
		}))
	}
}

impl AuthPresenter for MockPlatform {
	fn auth_state_changed(&self, state: AuthState) {
		self.auth_states.lock().expect("auth states poisoned").push(state);
	}
}

#[async_trait::async_trait]
impl UserConfirmation for MockPlatform {
	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, latest::GenericError> {
		self.reviews.lock().expect("reviews poisoned").push(review);
		if let Some(reason) = &self.config.faults.confirmation_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		Ok(self.confirming.load(Ordering::SeqCst))
	}
}

impl ThemeHost for MockPlatform {
	fn subscribe_theme(
		&self,
	) -> BoxStream<'static, Result<latest::HostThemeSubscribeItem, latest::GenericError>> {
		let (sender, receiver) = mpsc::unbounded();
		// Seed the current theme before registering, so a subscriber that
		// never sees a change still sees what it subscribed to.
		sender
			.unbounded_send(latest::HostThemeSubscribeItem {
				name: latest::ThemeName::Default,
				variant: self.theme(),
			})
			.expect("a fresh receiver is open");
		self.theme_subscribers.lock().expect("theme subscribers poisoned").push(sender);
		Box::pin(receiver.map(Ok))
	}
}

impl LocaleHost for MockPlatform {
	fn subscribe_locale(
		&self,
	) -> BoxStream<'static, Result<latest::HostLocaleSubscribeItem, latest::GenericError>> {
		let item =
			latest::HostLocaleSubscribeItem { language_tag: self.config.language_tag.clone() };
		Box::pin(
			stream::once(async move {
				Ok::<latest::HostLocaleSubscribeItem, latest::GenericError>(item)
			})
			.chain(stream::pending::<
				Result<latest::HostLocaleSubscribeItem, latest::GenericError>,
			>()),
		)
	}
}

impl PreimageHost for MockPlatform {
	fn lookup_preimage(
		&self,
		key: [u8; 32],
	) -> BoxStream<'static, Result<Option<Vec<u8>>, latest::GenericError>> {
		let key = key.to_vec();
		let (sender, receiver) = mpsc::unbounded();
		// The subscribers lock is held across the read and the registration, so
		// an insert cannot land between them unseen.
		let mut subscribers =
			self.preimage_subscribers.lock().expect("preimage subscribers poisoned");
		sender
			.unbounded_send(self.preimages.lock().expect("preimages poisoned").get(&key).cloned())
			.expect("a fresh receiver is open");
		subscribers.entry(key.clone()).or_default().push(sender);
		drop(subscribers);
		Box::pin(
			PreimageLookup { receiver, key, subscribers: self.preimage_subscribers.clone() }
				.map(Ok),
		)
	}
}

#[async_trait::async_trait]
impl ScannerPlatform for MockPlatform {
	async fn scan_code(
		&self,
		_product: &ProductContext,
		_request: &latest::HostScannerScanRequest,
	) -> Result<HostScan, latest::GenericError> {
		Ok(self.scan_answer.lock().expect("scan answer poisoned").clone())
	}
}

#[async_trait::async_trait]
impl ChatPlatform for MockPlatform {
	async fn create_chat_room(
		&self,
		_product: &ProductContext,
		room_id: String,
		request: latest::HostChatCreateRoomRequest,
	) -> Result<latest::ChatRoomRegistrationStatus, latest::HostChatCreateRoomError> {
		if let Some(reason) = &self.config.faults.chat_error {
			return Err(latest::HostChatCreateRoomError::Unknown { reason: reason.clone() });
		}
		let status = {
			let mut rooms = self.chat_rooms.lock().expect("chat rooms poisoned");
			let status = if rooms.contains_key(&room_id) {
				latest::ChatRoomRegistrationStatus::Exists
			} else {
				rooms.insert(
					room_id.clone(),
					latest::ChatRoom {
						room_id: room_id.clone(),
						// A product that creates a room hosts it; a product
						// reaching a room as a bot registers the bot instead.
						participating_as: latest::ChatRoomParticipation::RoomHost,
					},
				);
				latest::ChatRoomRegistrationStatus::New
			};
			// The mock keeps every configuration, in the same call that
			// creates the room, for a new room and for a room that exists. The
			// room list stays locked, so a delete cannot run in between.
			self.configure_chat_room(&room_id, request.config);
			status
		};
		if status == latest::ChatRoomRegistrationStatus::New {
			self.publish_chat_rooms();
		}
		Ok(status)
	}

	async fn register_chat_bot(
		&self,
		_product: &ProductContext,
		request: latest::HostChatRegisterBotRequest,
	) -> Result<latest::HostChatRegisterBotResponse, latest::HostChatRegisterBotError> {
		if let Some(reason) = &self.config.faults.chat_error {
			return Err(latest::HostChatRegisterBotError::Unknown { reason: reason.clone() });
		}
		let mut bots = self.chat_bots.lock().expect("chat bots poisoned");
		let status = if bots.contains_key(&request.bot_id) {
			latest::ChatBotRegistrationStatus::Exists
		} else {
			bots.insert(request.bot_id.clone(), request);
			latest::ChatBotRegistrationStatus::New
		};
		Ok(latest::HostChatRegisterBotResponse { status })
	}

	async fn post_chat_message(
		&self,
		_product: &ProductContext,
		request: latest::HostChatPostMessageRequest,
	) -> Result<latest::HostChatPostMessageResponse, latest::HostChatPostMessageError> {
		if let Some(reason) = &self.config.faults.chat_error {
			return Err(latest::HostChatPostMessageError::Unknown { reason: reason.clone() });
		}
		// Posting to a room the product never registered is a product bug, and
		// a mock that silently accepted it would hide one. The room list stays
		// locked through every write, in the order a delete takes the locks, so
		// a delete cannot leave part of the post behind.
		let rooms = self.chat_rooms.lock().expect("chat rooms poisoned");
		if !rooms.contains_key(&request.room_id) {
			return Err(latest::HostChatPostMessageError::Unknown {
				reason: format!("unknown chat room {}", request.room_id),
			});
		}
		let mut declarations = self.chat_declarations.lock().expect("chat declarations poisoned");
		// A feed update finds a message by its scoped id, then by its bare id,
		// so a new id is free in both forms: one message, one author.
		let stored = declarations
			.get(&request.room_id)
			.map(|room| room.messages.as_slice())
			.unwrap_or_default();
		let message_id = loop {
			let candidate = format!(
				"mock-message:{}",
				self.next_chat_message_id.fetch_add(1, Ordering::SeqCst)
			);
			let scoped = chat_rooms::chat_stored_message_id(&request.room_id, &candidate);
			if !stored
				.iter()
				.any(|message| message.stored_id == candidate || message.stored_id == scoped)
			{
				break candidate;
			}
		};
		// A host stores a posted message as one the product wrote, under the id
		// it answers, so later feed updates find it by that id.
		if hosts_chat_room(&rooms, &request.room_id) {
			declarations.entry(request.room_id.clone()).or_default().messages.push(
				ChatStoredMessage {
					stored_id: message_id.clone(),
					author: ChatMessageAuthor::Product,
				},
			);
		}
		self.chat_messages
			.lock()
			.expect("chat messages poisoned")
			.push(ChatMessageRecord {
				message_id: message_id.clone(),
				room_id: request.room_id,
				payload: request.payload,
				alt: request.alt,
			});
		Ok(latest::HostChatPostMessageResponse { message_id })
	}

	async fn set_chat_room_footer(
		&self,
		_product: &ProductContext,
		_request: latest::HostChatSetRoomFooterRequest,
	) -> Result<(), latest::GenericError> {
		match &self.config.faults.chat_error {
			Some(reason) => Err(latest::GenericError { reason: reason.clone() }),
			None => Ok(()),
		}
	}

	fn subscribe_chat_rooms(
		&self,
		_product: &ProductContext,
	) -> BoxStream<'static, Result<latest::HostChatListSubscribeItem, latest::GenericError>> {
		// The other chat calls fail with this reason, so the subscription
		// reports it too rather than handing back a stream that looks healthy
		// and never carries the rooms a failing host would refuse to list.
		if let Some(reason) = &self.config.faults.chat_error {
			return Box::pin(stream::iter([Err(latest::GenericError { reason: reason.clone() })]));
		}
		let (sender, receiver) = mpsc::unbounded();
		// Seed the current list before registering, so a subscriber that never
		// sees a change still sees the state it subscribed to.
		sender
			.unbounded_send(latest::HostChatListSubscribeItem { rooms: self.chat_rooms() })
			.expect("a fresh receiver is open");
		self.chat_room_subscribers
			.lock()
			.expect("chat subscribers poisoned")
			.push(sender);
		Box::pin(receiver.map(Ok))
	}

	async fn chat_room(
		&self,
		_product: &ProductContext,
		room_id: String,
	) -> Result<ChatRoomState, latest::GenericError> {
		if let Some(reason) = &self.config.faults.chat_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		let Some(room) =
			self.chat_rooms.lock().expect("chat rooms poisoned").get(&room_id).cloned()
		else {
			return Ok(ChatRoomState::Unknown);
		};
		Ok(match room.participating_as {
			latest::ChatRoomParticipation::Bot => ChatRoomState::Bot,
			latest::ChatRoomParticipation::RoomHost => ChatRoomState::Hosted {
				config: self
					.chat_room_declarations(&room_id)
					.and_then(|declarations| declarations.config)
					.unwrap_or_default(),
			},
		})
	}

	async fn set_chat_room_metadata(
		&self,
		_product: &ProductContext,
		request: latest::HostChatSetRoomMetadataRequest,
	) -> Result<ChatRoomChangeOutcome, latest::GenericError> {
		self.declare_chat_room(request.room_id, |room| room.metadata = Some(request.metadata))?;
		Ok(ChatRoomChangeOutcome::Applied)
	}

	async fn set_chat_room_preview(
		&self,
		_product: &ProductContext,
		request: latest::HostChatSetRoomPreviewRequest,
	) -> Result<ChatRoomChangeOutcome, latest::GenericError> {
		self.declare_chat_room(request.room_id, |room| room.preview = Some(request.preview))?;
		Ok(ChatRoomChangeOutcome::Applied)
	}

	async fn delete_chat_room(
		&self,
		_product: &ProductContext,
		request: latest::HostChatDeleteRoomRequest,
	) -> Result<ChatRoomChangeOutcome, latest::GenericError> {
		if let Some(reason) = &self.config.faults.chat_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		let removed = {
			let mut rooms = self.chat_rooms.lock().expect("chat rooms poisoned");
			self.chat_declarations
				.lock()
				.expect("chat declarations poisoned")
				.remove(&request.room_id);
			self.chat_messages
				.lock()
				.expect("chat messages poisoned")
				.retain(|message| message.room_id != request.room_id);
			rooms.remove(&request.room_id).is_some()
		};
		if removed {
			self.publish_chat_rooms();
		}
		Ok(ChatRoomChangeOutcome::Applied)
	}

	/// The mock serves the update through the core's feed decision, as a
	/// connection with a feed store does, but with the `persist` the core
	/// passes rather than the configuration the mock holds now.
	async fn update_chat_feed(
		&self,
		product: &ProductContext,
		request: latest::HostChatUpdateFeedRequest,
		persist: bool,
	) -> Result<ChatFeedOutcome, latest::GenericError> {
		let storage = MockFeedStorage { mock: self, persist: Some(persist) };
		crate::runtime::update_feed_through_storage(&storage, product, request).await
	}
}

/// The mock's store of room messages. `persist` replaces the one the room's
/// configuration gives, for a direct `update_chat_feed` call.
struct MockFeedStorage<'a> {
	mock: &'a MockPlatform,
	persist: Option<bool>,
}

#[async_trait::async_trait]
impl ChatFeedStorage for MockFeedStorage<'_> {
	fn records_noop_updates(&self) -> bool {
		true
	}

	async fn read_chat_feed(
		&self,
		_product: &ProductContext,
		room_id: &str,
		read: ChatFeedRead,
	) -> Result<Option<ChatFeedRoomSnapshot>, latest::GenericError> {
		if let Some(reason) = &self.mock.config.faults.chat_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		let rooms = self.mock.chat_rooms.lock().expect("chat rooms poisoned");
		let declarations = self.mock.chat_declarations.lock().expect("chat declarations poisoned");
		Ok(read_chat_feed_locked(&rooms, &declarations, room_id, &read, self.persist))
	}

	async fn apply_chat_feed(
		&self,
		_product: &ProductContext,
		room_id: &str,
		apply: ChatFeedApply,
	) -> Result<ChatFeedApplyOutcome, latest::GenericError> {
		if let Some(reason) = &self.mock.config.faults.chat_error {
			return Err(latest::GenericError { reason: reason.clone() });
		}
		// Both locks stay held from the read to the write, as a host keeps
		// one write transaction around both.
		let rooms = self.mock.chat_rooms.lock().expect("chat rooms poisoned");
		let mut declarations =
			self.mock.chat_declarations.lock().expect("chat declarations poisoned");
		let current = read_chat_feed_locked(&rooms, &declarations, room_id, &apply.read, self.persist);
		if current != apply.expected {
			return Ok(ChatFeedApplyOutcome::Changed { current });
		}
		write_chat_feed(
			declarations.entry(room_id.to_owned()).or_default(),
			apply.write,
			apply.update,
		);
		Ok(ChatFeedApplyOutcome::Committed)
	}
}

#[async_trait::async_trait]
impl ChatFeedStorage for MockPlatform {
	fn records_noop_updates(&self) -> bool {
		true
	}

	async fn read_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		read: ChatFeedRead,
	) -> Result<Option<ChatFeedRoomSnapshot>, latest::GenericError> {
		MockFeedStorage { mock: self, persist: None }.read_chat_feed(product, room_id, read).await
	}

	async fn apply_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		apply: ChatFeedApply,
	) -> Result<ChatFeedApplyOutcome, latest::GenericError> {
		MockFeedStorage { mock: self, persist: None }.apply_chat_feed(product, room_id, apply).await
	}
}

#[cfg(test)]
mod tests;
