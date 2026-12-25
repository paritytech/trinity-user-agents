//! Stable host-embedding API for the TrUAPI server runtime.
//!
//! `ProductRuntime` is the target-neutral boundary embedders should use.
//! Platform adapters provide:
//! - a [`crate::platform::Platform`] implementation for host callbacks,
//! - a task [`Spawner`] for runtime-owned async work,
//! - a [`FrameSink`] for outgoing protocol frames.
//!
//! Target-specific shells such as wasm-bindgen, iOS FFI, or desktop IPC should
//! keep their conversion code outside this module.

use std::{
	collections::HashMap,
	sync::{
		Arc, Mutex, OnceLock, Weak,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::Duration,
};

use crate::platform::{
	BalancePlatform, ChatPlatform, CoinageWalletHost, ContactsPlatform, CoreAdmin, ExecutableKind,
	ExpandedCardHost, FundingPlatform, GamePlatform, MediaPlatform, PairingHostAdmin,
	PairingHostConfig, PaymentPlatform, PermissionAuthorizationRequest,
	PermissionAuthorizationStatus, PermissionStatusHost, Platform, PocketPlatform, ProductContext,
	ProductId, ProfilePlatform, ScannerPlatform, SigningHostConfig, Stack, TopUpPlatform,
};
use futures::{
	StreamExt,
	future::{AbortHandle, Abortable, BoxFuture},
};
use parity_scale_codec::{Decode, Encode};
use thiserror::Error;
use tracing::{instrument, warn};
use truapi::{
	latest, v01,
	versioned::{FromLatest, IntoLatest},
};

use crate::{
	CoreRemoteConfigTable, Spawner, WorkerExecution,
	frame::ProtocolMessage,
	host_logic::root_entropy::RootEntropy,
	runtime::{
		AccountHolder, ActionChannel, AuthorityError, DEFAULT_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
		DevicePairingObserver, FundingProviderLink, HostAccounts, HostRole, HostSession,
		LocalActivation, PairedSsoPeer, PairingHost, ProductConnection, ProductRuntimeAdmin,
		ProductRuntimeHost, ResponderExit, ResumePairingError, RuntimeServices, SigningHost,
		SsoAccountHolderService,
		worker_manager::{self, WorkerChatRooms, WorkerManager, WorkerOpenError},
	},
	subscription::HostInitiatedSubscriptionManager,
	transport::Transport,
	truapi_core::TrUApiCore,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
	device_transfer::{
		CoreDeviceTransferBatch, CoreDeviceTransferEntityKey, DeviceTransferError,
		TransferrableFeatures, apply_core_data, export_core_data,
	},
	installation::InstallationStatus,
	nft::ReadDeviceTransferError,
};

/// Outgoing frame sink owned by a host adapter.
///
/// Implementations bridge encoded TrUAPI protocol frames to their target
/// transport: JS callbacks, native callbacks, IPC, channels, or another
/// host-specific mechanism.
pub trait FrameSink: Send + Sync {
	/// Emit one SCALE-encoded [`ProtocolMessage`] frame.
	fn emit_frame(&self, frame: Vec<u8>);
}

/// Receives each tree delivered by one Pocket render. Dropping it flushes the last face.
pub type PocketFaceRecorder = Box<dyn FnMut(&latest::RendererNode) + Send>;

/// Storage for the latest rendered faces that Pocket displays offline.
pub trait PocketFaceStore: Send + Sync {
	/// Start recording one side of a card until its render ends.
	fn open_recorder(
		&self,
		product_id: &ProductId,
		card_id: &str,
		side: latest::PocketCardSide,
		spawner: &Spawner,
	) -> PocketFaceRecorder;
}

/// Dev-only sink that observes host debug events at the core's two frame choke
/// points. A host that does not enable the debugger leaves it unset and the tap
/// is inert. Fire-and-forget by construction: [`DebugSink::emit`] must not block
/// the frame path and must not fail the operation that produced the event, so a
/// slow, absent, or crashed debugger only loses the trace, never a session.
pub trait DebugSink: Send + Sync {
	/// Hand one event to the sink. Serialize and enqueue only; never block.
	fn emit(&self, event: DebugEvent);
}

/// Hand one event to a sink, containing a panic rather than letting it unwind
/// into the frame path that called it.
///
/// `catch_unwind` is a no-op under `panic = "abort"` (the shipping `release`
/// profile, which `codegen` inherits, and `wasm32`, which cannot unwind at all).
/// It is not dead code, because the profiles that *do* unwind are the ones the
/// debugger is used from: the workspace defines no `[profile.dev]`, so `dev`
/// keeps the default `panic = "unwind"`, and the Makefile builds
/// `truapi-host-cli` without `--release`. It also protects any downstream crate
/// that compiles this one under its own unwinding profile.
///
/// No in-process test can prove the protection - Cargo ignores the `panic`
/// setting for test profiles, so a test asserting "the guard saved the dispatch"
/// would pass even with the guard removed. The guard is kept because it costs
/// nothing when nothing panics, not because a test can demonstrate it.
fn emit_debug(sink: Arc<dyn DebugSink>, event: DebugEvent) {
	let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
		sink.emit(event);
		// Dropped INSIDE the guard, which is why this takes the `Arc` by value.
		// The frame path holds its own clone, so when `set_debug_sink` has
		// concurrently replaced the sink this binding is the last reference and
		// the out-of-repo destructor runs here - not at the caller's scope end,
		// where it would unwind into a live dispatch.
		drop(sink);
	}));
	if result.is_err() {
		tracing::warn!("debug sink panicked; frame dropped, dispatch unaffected");
	}
}

/// Identifies which product channel on a host a debug event belongs to, so one
/// debugger app can demultiplex several channels.
#[derive(Clone, PartialEq, Eq)]
pub struct ChannelId(pub String);

/// Direction of a tapped frame relative to the host core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameDirection {
	/// Product to core (inbound to the host).
	In,
	/// Core to product (outbound from the host).
	Out,
}

impl FrameDirection {
	/// The wire direction string, from the **product's** vantage - the vantage
	/// the debugger app and the design doc use: `"out"` = the frame left the
	/// product, `"in"` = it arrived at the product. This is the inverse of the
	/// enum's host-vantage variants (`In` = product to core, i.e. it *left* the
	/// product), so every sink serializes the same product-vantage string
	/// instead of re-deriving (and risking inverting) it.
	pub fn wire_str(self) -> &'static str {
		match self {
			FrameDirection::In => "out",
			FrameDirection::Out => "in",
		}
	}
}

/// One observable host debug event. Frame bytes are the untouched
/// `ProtocolMessage`; the debugger decodes them, so the core never does. The
/// enum leaves room for host-internal events (e.g. SSO) that have no wire frame,
/// so it is `#[non_exhaustive]`: adding a variant is not a breaking change.
#[derive(Clone)]
#[non_exhaustive]
pub enum DebugEvent {
	/// A SCALE wire frame crossing a product channel.
	Frame {
		/// Which product channel on this host.
		channel_id: ChannelId,
		/// Product to core, or core to product.
		dir: FrameDirection,
		/// Untouched encoded `ProtocolMessage` bytes.
		bytes: Vec<u8>,
	},
}

/// Errors returned while routing work through a product runtime.
#[derive(Debug, Clone, Error)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Error))]
pub enum ProductRuntimeError {
	/// No connected product runtime is available.
	#[error("product is not connected")]
	NotConnected,
	/// Incoming bytes did not decode as a protocol frame.
	#[error("invalid frame: {reason}")]
	InvalidFrame {
		/// Decode failure reason.
		reason: String,
	},
	/// The connection execution kind does not allow the operation.
	#[error("operation denied for this execution")]
	Denied,
	/// The product connection has already closed.
	#[error("product connection is closed")]
	Closed,
	/// The product or native host did not install the requested surface.
	#[error("operation is unsupported")]
	Unsupported,
	/// The bounded pre-subscription action queue is full.
	#[error("connection action buffer is full")]
	BufferFull,
}

fn product_context(product_id: &ProductId) -> ProductContext {
	ProductContext::new_with_execution(product_id.clone(), ExecutableKind::App)
}

/// The statement allowance a settings edit withdraws, if any: a denial or a
/// reset of a `StatementStoreAllowance` grant ends its background renewal.
pub(crate) fn withdrawn_statement_allowance(
	request: &PermissionAuthorizationRequest,
	status: PermissionAuthorizationStatus,
) -> Option<Option<v01::DerivationIndex>> {
	match request {
		PermissionAuthorizationRequest::StatementStoreAllowance { derivation_index }
			if status != PermissionAuthorizationStatus::Authorized =>
		{
			Some(derivation_index.clone())
		},
		_ => None,
	}
}

/// Services shared by every product connection on a host.
///
/// Use [`PairingHost`] for a paired wallet or [`SigningHost`] for a local wallet.
/// The role supplies the accounts and session for each connection.
pub struct HostRuntime<Role> {
	services: Arc<RuntimeServices>,
	role: Arc<Role>,
	image_loader: crate::image_loader::ImageLoader,
}

impl<Role> HostRuntime<Role> {
	fn from_role(services: Arc<RuntimeServices>, role: Arc<Role>) -> Self {
		let image_loader = crate::image_loader::ImageLoader::new(
			services.clone(),
			Arc::new(crate::time::RealTimer),
		);
		Self { services, role, image_loader }
	}

	/// Host-only receiving engine, independent of product execution lifetime.
	pub fn receiving(&self) -> &Arc<crate::runtime::receiving::ReceivingService> {
		&self.services.receiving
	}

	/// The image `reference` names, checked against its CID and the image policy.
	///
	/// Unsupported CIDs, unavailable bytes and image policy failures return errors.
	/// Dropping the future cancels the load.
	pub async fn load_image(
		&self,
		reference: crate::ImageReference,
	) -> Result<crate::LoadedImage, crate::ImageError> {
		self.image_loader.load(reference).await
	}

	/// Install the host's [`PermissionStatusHost`], which carries the reasoning
	/// for what it changes.
	///
	/// Set-once, so the capability cannot be swapped under a running product.
	/// Returns whether this call installed it. Call it before serving any
	/// product runtime.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_permission_status_host"))]
	pub fn set_permission_status_host(&self, host: Arc<dyn PermissionStatusHost>) -> bool {
		self.services.install_permission_status_host(host)
	}

	/// Install the host's [`PocketPlatform`], which owns the card collection.
	///
	/// Set-once, so the collection cannot change hands under a running
	/// product. Returns whether this call installed it. Call it before serving
	/// any product runtime.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_pocket_platform"))]
	pub fn set_pocket_platform(&self, platform: Arc<dyn PocketPlatform>) -> bool {
		self.services.install_pocket_platform(platform)
	}

	/// Install the host's [`ProfilePlatform`], which renders product-referenced
	/// profiles in host-owned UI.
	///
	/// Set-once. Returns whether this call installed it. Call it before
	/// serving any product runtime.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_profile_platform"))]
	pub fn set_profile_platform(&self, platform: Arc<dyn ProfilePlatform>) -> bool {
		self.services.install_profile_platform(platform)
	}

	/// Install storage for Pocket renders started after this call. Returns whether this
	/// call installed the store. A host keeps the same store for its lifetime.
	pub fn set_pocket_face_store(&self, store: Arc<dyn PocketFaceStore>) -> bool {
		self.services.install_pocket_face_store(store)
	}

	/// Install the host's [`FundingPlatform`], the native funding overlay.
	///
	/// Set-once. Returns whether this call installed it. Call it before
	/// serving any product runtime.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_funding_platform"))]
	pub fn set_funding_platform(&self, platform: Arc<dyn FundingPlatform>) -> bool {
		self.services.install_funding_platform(platform)
	}

	/// Open a funding session on the host's own behalf, as the Balance card's
	/// Add and Withdraw do, and show the overlay. Returns the session id, or
	/// `None` when the user dismissed the overlay without starting.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.open_funding"))]
	pub async fn open_funding(
		&self,
		direction: v01::FundingDirection,
		amount: Option<u128>,
	) -> Result<Option<String>, v01::GenericError> {
		self.services.open_host_funding(direction, amount).await
	}

	/// Install the host's [`GamePlatform`], which holds each product's game
	/// reminder.
	///
	/// Set-once, so reminders cannot change hands under a running product.
	/// Returns whether this call installed it. Call it before serving any
	/// product runtime.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_game_platform"))]
	pub fn set_game_platform(&self, platform: Arc<dyn GamePlatform>) -> bool {
		self.services.install_game_platform(platform)
	}

	/// Install the host's [`TopUpPlatform`], which claims funds into the
	/// balance. Set-once. Returns whether this call installed it.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_top_up_platform"))]
	pub fn set_top_up_platform(&self, platform: Arc<dyn TopUpPlatform>) -> bool {
		self.services.install_top_up_platform(platform)
	}

	/// Install the host's [`PaymentPlatform`], which pays from the user's
	/// balance once the user approves. Set-once; returns whether this call
	/// installed it.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_payment_platform"))]
	pub fn set_payment_platform(&self, platform: Arc<dyn PaymentPlatform>) -> bool {
		self.services.install_payment_platform(platform)
	}

	/// Install the host's [`BalancePlatform`], which shares the user's
	/// balance with products. Set-once; returns whether this call installed
	/// it.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_balance_platform"))]
	pub fn set_balance_platform(&self, platform: Arc<dyn BalancePlatform>) -> bool {
		self.services.install_balance_platform(platform)
	}

	/// Install the host's [`ScannerPlatform`] before serving any product
	/// runtime. Set-once: returns whether this call installed it.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_scanner_platform"))]
	pub fn set_scanner_platform(&self, platform: Arc<dyn ScannerPlatform>) -> bool {
		self.services.install_scanner_platform(platform)
	}

	/// Install the host's [`MediaPlatform`], which captures, connects and draws
	/// calls, before serving any product runtime. Set-once: returns whether
	/// this call installed it.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_media_platform"))]
	pub fn set_media_platform(&self, platform: Arc<dyn MediaPlatform>) -> bool {
		self.services.install_media_platform(platform)
	}

	/// Install the host's [`ContactsPlatform`], which owns the contact list and
	/// draws the picker.
	///
	/// Set-once, so the picker cannot change hands under a running product.
	/// Returns whether this call installed it. Call it before serving any
	/// product runtime.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_contacts_platform"))]
	pub fn set_contacts_platform(&self, platform: Arc<dyn ContactsPlatform>) -> bool {
		self.services.install_contacts_platform(platform)
	}

	/// Invalidate contact handles and refresh avatars after the host's contacts change.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.notify_contacts_changed"))]
	pub fn notify_contacts_changed(&self) {
		self.services.invalidate_contacts();
		self.services.contact_avatars.contacts_changed(&self.services.spawner);
	}

	/// Install the core's Remote Config values.
	///
	/// The host fills the table and the core reads it. Set-once: returns
	/// whether this call installed them. A host that installs none runs with
	/// every key at its fallback.
	pub fn set_remote_config(&self, remote_config: Arc<CoreRemoteConfigTable>) -> bool {
		self.services.install_remote_config(remote_config)
	}

	/// The stack this host runs.
	pub fn stack(&self) -> &Stack {
		self.services.stack()
	}

	/// Whether `product_id` has trusted remote permissions: a privileged
	/// product under an id the stack serves or a funding provider the host
	/// currently lists. Scoped Calling and JAM peer access still require consent.
	pub fn has_trusted_remote_permissions(&self, product_id: &ProductId) -> bool {
		self.services.has_trusted_remote_permissions(product_id)
	}

	/// The worker manager shared by all connections and core operations on this host.
	pub fn workers(&self) -> &Arc<WorkerManager> {
		self.services.workers()
	}

	/// Hold the product's worker until this reference is dropped.
	///
	/// The first reference requests startup and the last release requests a stop.
	/// A product the stack does not serve, or any product once the workers
	/// shut down, is logged and gets no hold.
	pub fn hold_worker(&self, product_id: &ProductId) -> Option<crate::WorkerHold> {
		crate::WorkerHold::acquire(&self.services, product_id)
			.inspect_err(|error| tracing::warn!(%product_id, %error, "no worker to hold"))
			.ok()
	}
}

/// Chain-backed resource readiness for trusted host settings, without secret keys.
#[derive(Clone, Debug)]
pub struct ProductResourceStatus {
	/// Public key of the product's Bulletin allowance account.
	pub bulletin_account: [u8; 32],
	/// Whether the current Bulletin authorization has usable capacity.
	pub bulletin_available: bool,
	/// Public key of the product's index-zero smart-contract account.
	pub contract_account: [u8; 32],
	/// Whether that account has any remaining PGAS, including a partly spent claim.
	pub contract_funded: bool,
	/// Whether the active local session permits automatic signing for this product.
	pub auto_signing: bool,
}

impl<Role: HostRole> HostRuntime<Role> {
	/// Before serving products, require review even for products trusted by the
	/// stack. Cross-product signatures never reuse an earlier confirmation.
	pub fn require_explicit_product_consent(&self) {
		self.role.accounts().consent().require_explicit();
	}

	/// Route profile presentation to this execution's trusted window only.
	pub fn product_runtime_with_profile(
		&self,
		product: ProductContext,
		profile: Arc<dyn ProfilePlatform>,
		sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		let mut adapters = ConnectionAdapters::from_services(&self.services);
		adapters.profile_platform = Some(profile);
		self.connect_product(product, adapters, sink)
	}

	/// Keep preimage submissions in the core instead of the Bulletin chain.
	///
	/// For test hosts only, with the `test-host` feature enabled.
	#[cfg(feature = "test-host")]
	pub fn set_submit_preimages_locally(&self, local: bool) {
		self.role.accounts().resource_controls().set_submit_preimages_locally(local);
	}

	/// Build a product-facing runtime from this host.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.product_runtime"))]
	pub fn product_runtime(
		&self,
		product: ProductContext,
		sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		self.connect_product(product, ConnectionAdapters::from_services(&self.services), sink)
	}

	/// Build one product connection with execution-local adapters while
	/// sharing this runtime's authentication and services.
	pub fn product_runtime_with(
		&self,
		product: ProductContext,
		adapters: ConnectionAdapters,
		sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		self.connect_product(product, adapters, sink)
	}

	fn connect_product(
		&self,
		product: ProductContext,
		adapters: ConnectionAdapters,
		sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		let runtime = self.new_product(product, adapters, sink);
		runtime.activity.link_funding(&self.services);
		runtime
	}

	fn new_product(
		&self,
		product: ProductContext,
		adapters: ConnectionAdapters,
		sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		ProductRuntime::new(
			self.services.clone(),
			self.role.accounts().clone(),
			self.role.host_session(),
			product,
			adapters,
			sink,
		)
	}

	/// Build a product-scoped administration handle from this host.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.product_admin"))]
	pub fn product_admin(&self, product: ProductContext) -> HostAdmin {
		self.admin_for_product(product, ConnectionAdapters::from_services(&self.services))
	}

	fn admin_for_product(
		&self,
		product: ProductContext,
		adapters: ConnectionAdapters,
	) -> HostAdmin {
		HostAdmin::new(
			self.services.clone(),
			self.role.accounts().clone(),
			self.role.host_session(),
			product,
			adapters,
		)
	}

	/// Disconnect the active account-authority session.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.disconnect_session"))]
	pub async fn disconnect_session(&self) {
		self.role.host_session().disconnect().await;
	}

	/// Registered providers available for an internal well-known-ring feature.
	pub async fn ring_vrf_providers(
		&self,
		ring: &v01::RingLocation,
	) -> Result<Vec<v01::ProductAccountId>, v01::GenericError> {
		self.role
			.accounts()
			.ring_vrf_providers(ring)
			.await
			.map_err(ring_vrf_admin_error)
	}

	/// Current provider selected for an internal well-known-ring feature.
	pub async fn selected_ring_vrf_provider(
		&self,
		ring: &v01::RingLocation,
	) -> Result<Option<v01::ProductAccountId>, v01::GenericError> {
		self.role
			.accounts()
			.selected_ring_vrf_provider(ring)
			.await
			.map_err(ring_vrf_admin_error)
	}

	/// Select a registered provider for an internal well-known-ring feature.
	pub async fn select_ring_vrf_provider(
		&self,
		ring: v01::RingLocation,
		handle: v01::ProductAccountId,
	) -> Result<(), v01::GenericError> {
		self.role
			.accounts()
			.select_ring_vrf_provider(ring, handle)
			.await
			.map_err(ring_vrf_admin_error)
	}

	/// Read a stored permission authorization status for a product without prompting.
	///
	/// A device capability also resolves the host application's OS gate, so an
	/// OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	///
	/// Fails for a `dot` name on a stack with another TLD, as the product or
	/// in the request, as the two calls below do: the stack keeps that
	/// product's statuses under its own id.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.permission_authorization_status", product_id = %product_id))]
	pub async fn permission_authorization_status(
		&self,
		product_id: &ProductId,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, v01::GenericError> {
		self.product_admin(product_context(product_id))
			.permission_authorization_status(request)
			.await
	}

	/// Read stored permission authorization statuses for a product without prompting.
	///
	/// A device capability also resolves the host application's OS gate, so an
	/// OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.permission_authorization_statuses", product_id = %product_id))]
	pub async fn permission_authorization_statuses(
		&self,
		product_id: &ProductId,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, v01::GenericError> {
		self.product_admin(product_context(product_id))
			.permission_authorization_statuses(requests)
			.await
	}

	/// Update a stored permission authorization status for a product.
	#[instrument(skip_all, fields(runtime.method = "host_runtime.set_permission_authorization_status", product_id = %product_id))]
	pub async fn set_permission_authorization_status(
		&self,
		product_id: &ProductId,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), v01::GenericError> {
		self.product_admin(product_context(product_id))
			.set_permission_authorization_status(request, status)
			.await
	}

	/// The calling permission of `product_id` under the signed-in account and
	/// this host's network, for a settings screen to read and change.
	pub async fn calling_permission_authorization_request(
		&self,
		product_id: &ProductId,
	) -> Result<PermissionAuthorizationRequest, v01::GenericError> {
		self.product_admin(product_context(product_id))
			.calling_permission_authorization_request()
			.await
	}

	/// Read `request` again after another core sharing the storage changed it,
	/// and end the product's calls it no longer allows.
	pub async fn refresh_permission_authorization(
		&self,
		product_id: &ProductId,
		request: PermissionAuthorizationRequest,
	) -> Result<(), v01::GenericError> {
		self.product_admin(product_context(product_id))
			.refresh_permission_authorization(request)
			.await
	}
}

impl HostRuntime<PairingHost> {
	/// Read a paired identity's usernames. Only a confirmed absence permits
	/// looking up the root account instead; transport failures remain errors.
	pub async fn lookup_dotns_identity(
		&self,
		identity: [u8; 32],
		root: Option<[u8; 32]>,
	) -> Result<Option<crate::host_logic::dotns_gateway::DotnsIdentity>, v01::GenericError> {
		use crate::runtime::identity::{SessionAccounts, lookup_accounts};
		lookup_accounts(
			&self.services.dotns_reads,
			&self.services.chain,
			self.services.asset_hub_chain_genesis_hash(),
			SessionAccounts { root: root.unwrap_or(identity), identity: Some(identity) },
		)
		.await
		.map_err(|reason| v01::GenericError { reason })
	}

	/// Build a long-lived pairing-host runtime around a platform implementation.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.new"))]
	pub fn new<P>(platform: Arc<P>, config: PairingHostConfig, spawner: Spawner) -> Self
	where
		P: Platform + 'static,
	{
		Self::with_platforms(platform, config, spawner, None, None)
	}

	/// Same as [`Self::new`], with the host's chat adapter installed. Passing
	/// `None` leaves the host without the Chat capability, so its products'
	/// chat calls resolve as `Unsupported`.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.with_chat_platform"))]
	pub fn with_chat_platform<P>(
		platform: Arc<P>,
		config: PairingHostConfig,
		spawner: Spawner,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
	) -> Self
	where
		P: Platform + 'static,
	{
		Self::with_platforms(platform, config, spawner, chat_platform, None)
	}

	/// Same as [`Self::new`], with both optional adapters installed. An omitted
	/// adapter leaves the host without that capability, so its products' calls
	/// to it resolve as `Unsupported`.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.with_platforms"))]
	pub fn with_platforms<P>(
		platform: Arc<P>,
		config: PairingHostConfig,
		spawner: Spawner,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
		contacts_platform: Option<Arc<dyn ContactsPlatform>>,
	) -> Self
	where
		P: Platform + 'static,
	{
		let services = RuntimeServices::with_platforms(
			platform,
			config.host.host_info.clone(),
			config.stack.clone(),
			spawner.clone(),
			chat_platform,
			contacts_platform,
			None,
		);
		let pairing_host = PairingHost::new(services.clone(), config);
		pairing_host.session().clone().start_session_store_sync(spawner);
		Self::from_role(services, pairing_host)
	}

	/// Log out and discard the old pairing keypair.
	///
	/// The next product login request generates a fresh pairing identity and
	/// presents a new deeplink suitable for another signing host.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.logout"))]
	pub async fn logout(&self) -> Result<(), v01::GenericError> {
		let revocation = self.services.receiving.revoke_all().await;
		let logout = self.role.logout_and_reset_pairing().await;
		if revocation.is_err() {
			let reason = if logout.is_ok() {
				"logged out, but background receiving could not be durably revoked and may remain \
				 enabled"
			} else {
				"background receiving could not be durably revoked and may remain enabled; logout \
				 reset also failed"
			};
			return Err(v01::GenericError { reason: reason.to_string() });
		}
		logout.map_err(|reason| v01::GenericError { reason })
	}

	/// Invalidate the previous executable's account authority without removing
	/// the product's saved values. Stop the old execution before rebinding.
	pub async fn revoke_product_capabilities(
		&self,
		product_id: &ProductId,
	) -> Result<(), v01::GenericError> {
		self.role.clear_product_state(product_id).await.map_err(Into::into)
	}

	/// Clear one product's capability state and the values it wrote to
	/// product storage, while preserving the active session and unrelated
	/// products.
	///
	/// Clears what is kept under exactly `product_id`, whether or not the
	/// stack serves it, so a host can drop what an id it no longer runs left
	/// behind. Stop the product's executions first: a value a running
	/// execution writes after the clear is kept.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.clear_product_state", %product_id))]
	pub async fn clear_product_state(
		&self,
		product_id: &ProductId,
	) -> Result<(), v01::GenericError> {
		self.revoke_product_capabilities(product_id).await?;
		self.services
			.clear_product_storage(product_id)
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Read the active session's X25519 chat identity private key, for hosts
	/// running their own P2P chat channel for the paired identity.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.session_chat_identity_key"))]
	pub fn session_chat_identity_key(&self) -> Option<[u8; 32]> {
		self.role.session().session_state().current()?.identity_chat_private_key
	}

	/// Read the active session's sr25519 statement-store secret, for hosts
	/// running their own statement-store traffic against the advertised account.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.device_statement_key"))]
	pub fn device_statement_key(&self) -> Option<[u8; 64]> {
		Some(self.role.session().session_state().current()?.sso?.ss_secret)
	}

	/// Read this device's X25519 encryption secret, the key the phone
	/// registered at pairing, or `None` before pairing.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.device_encryption_key"))]
	pub async fn device_encryption_key(&self) -> Result<Option<[u8; 32]>, v01::GenericError> {
		self.role
			.accounts()
			.device_encryption_secret()
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Resolve `product_id`'s hard-subtree public key from the cache, the
	/// persisted slot, or the Account Holder. `timeout_ms` bounds that wait.
	///
	/// `None` while signed out, answered before any other check. Fails for a
	/// product the stack does not serve, whatever subtree was kept for it.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.product_subtree_public_key"))]
	pub async fn product_subtree_public_key(
		&self,
		product_id: &ProductId,
		timeout_ms: Option<u32>,
	) -> Result<Option<[u8; 32]>, v01::GenericError> {
		self.role
			.accounts()
			.product_subtree_public_key_within(product_id, subtree_timeout(timeout_ms))
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Clear the canonical paired session and all capability caches/storage
	/// without sending a peer-disconnect notice.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.reset_session_state"))]
	pub async fn reset_session_state(&self) {
		self.role.session().reset_session_state().await;
	}

	/// Start or join the pairing-host login flow for one product.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.login", %product_id))]
	pub async fn login(
		&self,
		product_id: &ProductId,
	) -> Result<v01::HostRequestLoginResponse, v01::GenericError> {
		let product = product_context(product_id);
		match self.role.session().request_login(&product).await {
			Ok(response) => Ok(response),
			Err(error) => Err(v01::GenericError { reason: pairing_login_error_reason(error) }),
		}
	}

	/// Cancel an in-flight SSO pairing request. A no-op when no pairing is
	/// active.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.cancel_pairing"))]
	pub fn cancel_pairing(&self) {
		self.role.session().cancel_login();
	}

	/// Activate a canonical session blob supplied by an external encrypted
	/// session owner without writing the blob to core storage.
	///
	/// Success means decoding, replacement fencing, and connected-session
	/// installation have completed. The session's usernames are looked up
	/// afterwards.
	///
	/// A host that holds its session this way activates it before it opens
	/// product connections. Until then a product's storage calls reach the
	/// signed-out state's values, and the first product with unscoped values
	/// gives them to the signed-out state.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.activate_external_session"))]
	pub async fn activate_external_session(&self, blob: &[u8]) -> Result<(), v01::GenericError> {
		self.role.session().activate_external_session(blob).await.map_err(Into::into)
	}

	/// Await restoration of the persisted auth-session blob.
	///
	/// Success means decoding, stale-read fencing, and connected-session
	/// installation have completed, so product frames may immediately use the
	/// restored authority session. The session's usernames are looked up
	/// afterwards.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.activate_stored_session"))]
	pub async fn activate_stored_session(&self) -> Result<(), v01::GenericError> {
		self.role.session().activate_stored_session().await.map_err(Into::into)
	}

	/// Notify the pairing runtime that the persisted auth-session blob may
	/// have changed and should be re-read.
	#[instrument(skip_all, fields(runtime.method = "pairing_host_runtime.notify_session_store_changed"))]
	pub fn notify_session_store_changed(&self) {
		self.role.session().notify_session_store_changed();
	}
}

fn pairing_login_error_reason(
	error: truapi::CallError<truapi::latest::HostRequestLoginError>,
) -> String {
	match error {
		truapi::CallError::Domain(truapi::latest::HostRequestLoginError::Unknown { reason }) |
		truapi::CallError::HostFailure { reason } |
		truapi::CallError::MalformedFrame { reason } => reason,
		truapi::CallError::Denied => "login denied".to_string(),
		truapi::CallError::Unsupported => "login unsupported".to_string(),
		truapi::CallError::Cancelled => "login cancelled".to_string(),
	}
}

impl PairingHostAdmin for HostRuntime<PairingHost> {
	fn cancel_pairing(&self) {
		Self::cancel_pairing(self);
	}

	fn notify_session_store_changed(&self) {
		Self::notify_session_store_changed(self);
	}
}

impl HostRuntime<SigningHost> {
	/// Answer resource allocation as granted without performing it.
	///
	/// For test hosts only, with the `test-host` feature enabled.
	#[cfg(feature = "test-host")]
	pub fn set_grant_allowances_unchecked(&self, granted: bool) {
		self.role.set_grant_allowances_unchecked(granted);
	}

	/// The product's hard-subtree public key, derived from the active session
	/// root, or `None` while no session is active, answered before any other
	/// check. Fails for a product the stack does not serve.
	///
	/// A signing host holds the root, so it answers this locally where a
	/// pairing host has to ask the Account Holder.
	pub fn product_subtree_public_key(
		&self,
		product_id: &ProductId,
	) -> Result<Option<[u8; 32]>, v01::GenericError> {
		self.role
			.product_subtree_public_key(product_id)
			.map_err(|err| v01::GenericError { reason: err.to_string() })
	}

	/// Read this install's X25519 encryption secret, the key behind
	/// `SessionUiInfo::device_enc_public_key` on a signing host. Generated and
	/// persisted on first read unless the host adopted one.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.device_encryption_key"))]
	pub async fn device_encryption_key(&self) -> Result<[u8; 32], v01::GenericError> {
		self.role.device_encryption_secret().await.map_err(Into::into)
	}

	/// Make `secret` this device's X25519 encryption secret, for a host that
	/// announced a key of its own before the core kept one.
	///
	/// Refused while a wallet session is active.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.adopt_device_encryption_key"))]
	pub async fn adopt_device_encryption_key(
		&self,
		secret: [u8; 32],
	) -> Result<(), v01::GenericError> {
		self.role.adopt_device_encryption_secret(secret).await.map_err(Into::into)
	}

	/// Make `secret` this device's X25519 encryption secret while a wallet
	/// session may be active, for a device that takes over the key of the
	/// device it replaces in a device transfer.
	///
	/// An active session's `AuthState::Connected` is announced again with the
	/// new public key. Fails when the host storage write fails, and the
	/// previous key then stays in effect.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.replace_device_encryption_key"))]
	pub async fn replace_device_encryption_key(
		&self,
		secret: [u8; 32],
	) -> Result<(), latest::GenericError> {
		self.role.replace_device_encryption_secret(secret).await.map_err(Into::into)
	}

	/// End funding session `intent` with `stage` as though its funds had
	/// moved, so a test host can drive the flow with no chain behind it.
	/// Returns whether it was still in flight.
	///
	/// For test hosts only, with the `test-host` feature enabled.
	#[cfg(feature = "test-host")]
	pub async fn settle_funding_for_test(
		&self,
		intent: &str,
		stage: crate::host_logic::funding::FundingStage,
	) -> Result<bool, v01::GenericError> {
		Ok(self.services.settle_funding_for_test(intent, stage).await?)
	}

	/// Answer these resource tags as refused, replacing any earlier set.
	///
	/// For test hosts only, with the `test-host` feature enabled.
	#[cfg(feature = "test-host")]
	pub fn set_withheld_resources(&self, tags: Vec<String>) {
		self.role.set_withheld_resources(tags);
	}

	/// Build a long-lived signing-host runtime around a platform implementation.
	/// Optional capabilities are answered `Unsupported`;
	/// [`Self::with_platforms`] serves them.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.new"))]
	pub fn new<P>(platform: Arc<P>, config: SigningHostConfig, spawner: Spawner) -> Self
	where
		P: Platform + 'static,
	{
		Self::with_platforms(platform, config, spawner, None, None, None)
	}

	/// Build a signing-host runtime that serves Chat through `chat_platform`.
	///
	/// Native wallet custody is fixed at construction. `None` uses the built-in
	/// Rust wallet; an injected native service never falls back on failure.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.with_chat_platform"))]
	pub fn with_chat_platform<P>(
		platform: Arc<P>,
		config: SigningHostConfig,
		spawner: Spawner,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
		native_wallet: Option<Arc<dyn CoinageWalletHost>>,
	) -> Self
	where
		P: Platform + 'static,
	{
		Self::with_platforms(platform, config, spawner, chat_platform, None, native_wallet)
	}

	/// Build a signing-host runtime serving both optional adapters.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.with_platforms"))]
	pub fn with_platforms<P>(
		platform: Arc<P>,
		config: SigningHostConfig,
		spawner: Spawner,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
		contacts_platform: Option<Arc<dyn ContactsPlatform>>,
		native_wallet: Option<Arc<dyn CoinageWalletHost>>,
	) -> Self
	where
		P: Platform + 'static,
	{
		let services = RuntimeServices::with_platforms(
			platform,
			config.host.host_info,
			config.stack,
			spawner,
			chat_platform,
			contacts_platform,
			native_wallet,
		);
		let signing_host = SigningHost::new(services.clone(), config.coinage_instance_id);
		Self::from_role(services, signing_host)
	}

	/// Install the feed the host draws its funding screens from: sessions,
	/// whether funding is in progress, and the overlay's options.
	/// Install it before [`Self::set_funding_platform`], which resumes
	/// funding. Set-once; returns whether this call installed it.
	pub fn set_funding_feed(&self, feed: Arc<dyn crate::runtime::FundingFeed>) -> bool {
		self.services.funding().install_feed(feed)
	}

	/// Every ended funding session, as summaries newest first: the ones
	/// held in full and the ones compacted, which are kept for good. The
	/// host reads it whenever it shows history.
	pub fn funding_history(&self) -> Vec<crate::host_logic::funding::FundingSessionSummary> {
		self.services.funding().history()
	}

	/// Why `amount` cannot go ahead in funding session `intent`, if it
	/// cannot, given what the user can spend; see the native
	/// `funding_amount_issue`.
	pub fn funding_amount_issue(
		&self,
		intent: &str,
		amount: u128,
		spendable: Option<u128>,
	) -> Option<crate::platform::FundingAmountIssue> {
		self.services.funding_amount_issue(intent, amount, spendable)
	}

	/// Ended funding session `intent`'s summary, held in full or compacted,
	/// including a cancel that moved no money, which `funding_history`
	/// leaves out.
	pub fn funding_summary(
		&self,
		intent: &str,
	) -> Option<crate::host_logic::funding::FundingSessionSummary> {
		self.services.funding().summary(intent)
	}

	/// Funding session `intent` as the core holds it in full.
	///
	/// `None` once only its summary is kept, or for no such session.
	pub fn funding_session(
		&self,
		intent: &str,
	) -> Option<crate::host_logic::funding::FundingSession> {
		self.services.funding().get(intent)
	}

	/// Show the screen funding session `intent`'s provider asked for. Answers
	/// whether one was waiting.
	pub fn open_provider_frame(&self, intent: &str) -> bool {
		self.services.funding().open_frame(intent)
	}

	/// Whether funding session `intent`'s provider waits for its screen to be
	/// opened.
	pub fn funding_frame_waiting(&self, intent: &str) -> bool {
		self.services.funding().frame_waiting(intent)
	}

	/// Funding session `intent`'s progress now, while the core holds it in
	/// full.
	pub fn funding_progress(
		&self,
		intent: &str,
	) -> Option<crate::host_logic::funding::FundingProgress> {
		self.funding_session(intent)
			.map(|session| session.progress(crate::current_unix_millis()))
	}

	/// What funding session `intent`'s overlay offers while it is up,
	/// worked out as it is read.
	pub fn funding_options(
		&self,
		intent: &str,
	) -> Option<crate::host_logic::funding_providers::FundingOptions> {
		let presenting = self.services.funding().presenting();
		if !presenting.iter().any(|up| up == intent) {
			return None;
		}
		self.services.funding_options(intent)
	}

	/// Funding session `intent`'s latest quote list, while its overlay is up.
	pub fn funding_quotes(&self, intent: &str) -> Option<crate::platform::FundingQuoteList> {
		self.services.funding_quotes().list(intent)
	}

	/// The funding sessions the host has heard of that the core holds in
	/// full, with their progress now, newest opened first.
	pub fn funding_entries(&self) -> Vec<crate::host_logic::funding::FundingBookEntry> {
		self.services.funding().entries(crate::current_unix_millis())
	}

	/// Offer the funding providers the remote configuration names, each
	/// without a TLD (`fundtest-provider`, not `fundtest-provider.paseo`):
	/// the core reads it on the network it is connected to.
	///
	/// Names that are not product ids, or that name a TLD, are skipped and
	/// logged. A call listing
	/// what the last one listed changes nothing, so the host calls it on
	/// every configuration refresh.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.set_funding_provider_config"))]
	pub fn set_funding_provider_config(&self, published_names: Vec<String>) {
		self.services.set_funding_provider_config(published_names);
	}

	/// Record that the host told the user how ended session `intent` went.
	/// Until it does, the session is handed over again through
	/// `funding_session_changed` each time funding resumes.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.acknowledge_funding_session"))]
	pub async fn acknowledge_funding_session(
		&self,
		intent: &str,
	) -> Result<bool, v01::GenericError> {
		Ok(self.services.acknowledge_funding_session(intent).await?)
	}

	/// Cancel funding session `intent` at the user's request, whatever it
	/// went through so far, and say what that did: it ended, including one
	/// whose overlay was up and closes, its provider was asked, a cancel is
	/// already with the provider, it is too late because the balance was
	/// credited, or there is nothing to cancel.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.cancel_funding"))]
	pub async fn cancel_funding(
		&self,
		intent: &str,
	) -> Result<crate::host_logic::funding::CancelOutcome, v01::GenericError> {
		Ok(self.services.cancel_funding(intent).await?)
	}

	/// Replace the funding providers this host offers, each with the Worker
	/// manifest it ships for it. The core re-reads each one from dotNS in the
	/// background, and that answer wins once it has one.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.set_funding_providers"))]
	pub fn set_funding_providers(
		&self,
		providers: Vec<crate::host_logic::funding_providers::FundingProviderEntry>,
	) {
		self.services.set_funding_providers(providers);
	}

	/// Quotes of `amount` for funding session `intent` on the rail, asset,
	/// network and country the user selected, sent through
	/// [`FundingPlatform::funding_quotes_changed`] (natively `funding_changed`
	/// with `Quotes`). An ask the running request already prices keeps it.
	/// Returns the request id each list carries, `None` while the selection
	/// names no asset or `amount` is zero.
	pub fn request_funding_quotes(&self, intent: &str, amount: u128) -> Option<u64> {
		self.services.request_selected_quotes(intent, amount)
	}

	/// Start funding session `intent` on the best quote of request
	/// `request_id` once every provider answered it. A new request, a
	/// selection, [`Self::cancel_funding_auto_start`] or a list with no usable
	/// quote cancels it.
	pub fn start_funding_when_quoted(&self, intent: &str, request_id: u64) {
		self.services.start_funding_when_quoted(intent, request_id);
	}

	/// Disarm [`Self::start_funding_when_quoted`] for session `intent`.
	pub fn cancel_funding_auto_start(&self, intent: &str) {
		self.services.cancel_funding_auto_start(intent);
	}

	/// Whether the host offers any funding provider.
	pub fn funding_available(&self) -> bool {
		!self.services.funding_providers().is_empty()
	}

	/// Record what the user picked in funding session `intent`'s overlay;
	/// the options it leads to arrive through
	/// [`crate::runtime::FundingFeed::funding_options_changed`] (natively
	/// `funding_changed` with `Options`). A selection naming another route
	/// than the quote request withdraws it.
	pub fn select_funding_options(
		&self,
		intent: &str,
		selection: crate::host_logic::funding_providers::FundingSelection,
	) {
		self.services.select_funding_options(intent, selection);
	}

	/// Answer the provider's cancel offer on funding session `intent`:
	/// accept it on `terms`, the fee and refund the host showed, so the
	/// provider settles the cancel, or decline it with `None`, so the session
	/// carries on. An offer whose terms changed answers `Changed`.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.confirm_funding_cancel"))]
	pub async fn confirm_funding_cancel(
		&self,
		intent: &str,
		terms: Option<crate::host_logic::funding::CancelTerms>,
	) -> Result<crate::host_logic::funding::CancelConfirmation, v01::GenericError> {
		Ok(self.services.confirm_funding_cancel(intent, terms).await?)
	}

	/// Hand open funding session `intent` to the provider the user chose,
	/// by product id, on the quote they chose it by. Returns whether it was
	/// open and not yet assigned.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.select_funding_provider"))]
	pub async fn select_funding_provider(
		&self,
		intent: &str,
		provider_id: &ProductId,
		quote_id: &str,
	) -> Result<bool, v01::GenericError> {
		self.services
			.select_funding_provider(intent, provider_id, quote_id)
			.await
			.map_err(|err| v01::GenericError { reason: err.to_string() })
	}

	/// Install the host's [`DevicePairingObserver`], told whenever a device
	/// finishes pairing with this signing host.
	///
	/// Set-once, so the surface that announces a new device cannot change
	/// hands between two pairings. Returns whether this call installed it.
	/// Call it before answering any pairing deeplink.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.set_device_pairing_observer"))]
	pub fn set_device_pairing_observer(&self, observer: Arc<dyn DevicePairingObserver>) -> bool {
		self.services.install_device_pairing_observer(observer)
	}

	/// Install the core-owned database that durable consumers share.
	///
	/// Set-once, so durable state cannot move to another file under a running
	/// consumer. Returns whether this call installed it. Nothing runs over it
	/// until [`Self::start_core_services`].
	#[cfg(not(target_arch = "wasm32"))]
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.set_core_db"))]
	pub fn set_core_db(&self, db: crate::store::Db) -> bool {
		self.services.install_core_db(db).is_some()
	}

	/// Install the provider of the installation id NFT purse item keys are
	/// derived under. Set-once; returns whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn set_installation_provider(
		&self,
		provider: Arc<dyn crate::installation::InstallationProvider>,
	) -> bool {
		self.services.install_installation_provider(provider)
	}

	/// Install the host storage encrypted at rest, which keeps the secrets the
	/// core database must not hold. Set-once; returns whether this call
	/// installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn set_encrypted_storage(
		&self,
		storage: Arc<dyn crate::encrypted_storage::EncryptedStorage>,
	) -> bool {
		self.services.install_encrypted_storage(storage)
	}

	/// Starts what runs over the core database: the fetch of the materials
	/// saved Pocket faces draw, the durable transaction engine, then NFT
	/// purses with the tracker of their holdings. Call it
	/// once the setters it reads have run: [`Self::set_core_db`],
	/// [`Self::set_installation_provider`], [`Self::set_encrypted_storage`]
	/// and [`Self::set_durable_work_observer`]. NFT transfers and purses need
	/// the encrypted storage. A part whose inputs are missing
	/// is skipped and logged. A second call does nothing.
	///
	/// If this phone is not the active installation, this saves that NFT
	/// recovery needs a new scan before it returns. Await it before you report
	/// this phone as active.
	#[cfg(not(target_arch = "wasm32"))]
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.start_core_services"))]
	pub async fn start_core_services(&self) {
		let Ok(db) = self.services.core_db() else {
			tracing::warn!(
				"no core database set, materials, durable transactions and NFT purses are off"
			);
			return;
		};
		start_materials(&self.services, db.clone());
		let role = Arc::downgrade(&self.role);
		let signers = DurableSigners {
			items: Arc::new(role.clone()),
			claims: Arc::new(role.clone()),
			products: Arc::new(role),
		};
		let Some(engine) = start_durable_engine(&self.services, db.clone(), signers) else {
			return;
		};
		self.start_nft_purses(db, engine).await;
	}

	/// Installs the NFT ledger over `db` and `durable`, whose new purses wait
	/// for backup recovery, and the static receive secret NFT purses open
	/// cheques with, then starts tracking its holdings. Does nothing without
	/// an installation provider or encrypted storage.
	#[cfg(not(target_arch = "wasm32"))]
	async fn start_nft_purses(
		&self,
		db: crate::store::Db,
		durable: Arc<crate::durable::DurableTxEngine>,
	) {
		let recovery = Arc::new(self.nft_recovery(db.clone()).await);
		let Some(ledger) = self.nft_ledger(db, durable, recovery) else {
			return;
		};
		let static_secret = Arc::new(Arc::downgrade(&self.role));
		self.services.install_static_receive_secret(static_secret);
		self.services.install_nft_ledger(ledger.clone());
		start_holding_tracker(&self.services, ledger);
	}

	/// NFT backup recovery over `db`, started when the stack names the
	/// installation registry and an installation provider is set. Otherwise
	/// there is nothing to recover and recovery is off.
	#[cfg(not(target_arch = "wasm32"))]
	async fn nft_recovery(&self, db: crate::store::Db) -> crate::nft::NftRecovery {
		let registry = self.services.stack().account_data_store();
		let installation = self.services.installation_provider();
		let (Some(contract), Some(installation)) = (registry, installation) else {
			tracing::info!("the stack names no AccountDataStore, NFT backup recovery is off");
			return crate::nft::NftRecovery::off();
		};
		crate::nft::NftRecovery::start(crate::nft::NftRecoveryDeps {
			db,
			chain: Arc::new(self.nft_recovery_chain(contract)),
			keys: Arc::new(Arc::downgrade(&self.role)),
			installation,
			session_state: self.role.session_state(),
			spawner: self.services.spawner.clone(),
			scan_config: crate::nft::recovery_scan_config(),
		})
		.await
	}

	/// Recovery's reads on Asset Hub, with the installation registry at
	/// `contract` decrypted by the signing host.
	#[cfg(not(target_arch = "wasm32"))]
	fn nft_recovery_chain(&self, contract: [u8; 20]) -> crate::nft::AssetHubRecoveryChain {
		let genesis = self.services.asset_hub_chain_genesis_hash().into();
		let asset_hub =
			crate::chain_runtime::ChainAccess::new(self.services.chain.clone(), genesis);
		let data_store_keys = Arc::downgrade(&self.role);
		let registry = crate::installation_registry::RegisteredInstallations::new(
			asset_hub.clone(),
			contract,
			data_store_keys,
		);
		crate::nft::AssetHubRecoveryChain::new(&asset_hub, registry)
	}

	/// The NFT ledger over `db` and `durable`, deriving item keys from the
	/// signing host and creating purses once `recovery` has finished, or
	/// `None`, logged, without an installation provider or encrypted storage.
	#[cfg(not(target_arch = "wasm32"))]
	fn nft_ledger(
		&self,
		db: crate::store::Db,
		durable: Arc<crate::durable::DurableTxEngine>,
		recovery: Arc<crate::nft::NftRecovery>,
	) -> Option<crate::nft::NftLedger> {
		let Some(installation) = self.services.installation_provider() else {
			tracing::warn!("no installation provider set, NFT purses are off");
			return None;
		};
		let Some(encrypted) = self.services.encrypted_storage() else {
			tracing::warn!("no encrypted storage set, NFT purses are off");
			return None;
		};
		let signing_host = Arc::downgrade(&self.role);
		let keys = Arc::new(signing_host.clone());
		let secrets = Arc::new(signing_host);
		let imported = crate::nft::ImportedSecretStore::new(encrypted);
		let budget = scarcity_move_budget(&self.services);
		let claims = crate::pgas_claims::PgasClaims::new(durable.clone());
		let deps = crate::nft::NftLedgerDeps {
			db,
			installation,
			keys,
			durable,
			secrets,
			imported,
			recovery,
			session_state: self.role.session_state(),
			budget,
			claims,
		};
		Some(crate::nft::NftLedger::new(deps))
	}

	/// Reads the core data that `key` names, for the phone that replaces this
	/// one. Fails unless this installation is handing over.
	#[cfg(not(target_arch = "wasm32"))]
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.export_device_transfer_data"))]
	pub async fn export_device_transfer_data(
		&self,
		key: CoreDeviceTransferEntityKey,
	) -> Result<CoreDeviceTransferBatch, DeviceTransferError> {
		let (status, features) = self.installation_status_with_transferrable_features()?;
		export_core_data(status, &features, key).await
	}

	/// Stores core data that the phone this one replaces sent. Fails while this
	/// installation is active or handing over. Storing the same batch again
	/// changes nothing.
	#[cfg(not(target_arch = "wasm32"))]
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.apply_device_transfer_data"))]
	pub async fn apply_device_transfer_data(
		&self,
		batch: CoreDeviceTransferBatch,
	) -> Result<(), DeviceTransferError> {
		let (status, features) = self.installation_status_with_transferrable_features()?;
		apply_core_data(status, &features, batch).await
	}

	/// How many NFT moves are not final yet, including those not sent yet. A
	/// device transfer does not carry them.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn nft_moves_in_flight(&self) -> Result<u32, DeviceTransferError> {
		let (_, features) = self.installation_status_with_transferrable_features()?;
		let count = features.nft_purses.count_moves_in_flight().await;
		Ok(count.map_err(ReadDeviceTransferError::from)?)
	}

	/// The status of this installation, and the features whose data a device
	/// transfer carries.
	#[cfg(not(target_arch = "wasm32"))]
	fn installation_status_with_transferrable_features(
		&self,
	) -> Result<(InstallationStatus, TransferrableFeatures), DeviceTransferError> {
		let installation = self.services.installation_provider();
		let nft_purses = self.services.nft_purses();
		let (installation, nft_purses) =
			installation.zip(nft_purses).ok_or(DeviceTransferError::PursesOff)?;
		Ok((installation.current_status(), TransferrableFeatures { nft_purses }))
	}

	/// Install the host observer told whether durable transactions are
	/// pending. Set-once; returns whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn set_durable_work_observer(
		&self,
		observer: Arc<dyn crate::durable::DurableWorkObserver>,
	) -> bool {
		self.services.install_durable_work_observer(observer)
	}

	/// Runs durable recovery until no transaction is live, building deferred
	/// transactions meanwhile.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn run_durable_recovery(&self) -> Result<(), crate::durable::RecoveryError> {
		self.services
			.durable_engine()
			.ok_or(crate::durable::RecoveryError::NotConfigured)?
			.run_until_settled()
			.await
	}

	/// Reports the core database's state.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn core_database_status(
		&self,
	) -> Result<crate::store::DbStatus, crate::store::DbError> {
		self.services.core_db()?.status().await
	}

	/// Resolves public profile metadata with optional cached-first delivery.
	///
	/// Options control forced lookups and stale stored values; browsers resolve once.
	/// At most two values precede completion or an error. Dropping the stream cancels resolution.
	pub fn observe_public_profile(
		&self,
		username: &str,
		options: crate::PublicProfileResolutionOptions,
	) -> crate::Subscription<crate::PublicProfile, crate::PublicProfileError> {
		self.services.public_profiles.clone().observe(username.to_owned(), options)
	}

	/// Keeps `text` on the device as a material and returns its ID, for
	/// resolutions started afterwards to draw without Bulletin. Keep before
	/// anything resolves the material: a resolution that is already waiting on
	/// Bulletin for it keeps waiting, and does not get the kept text. Refused
	/// with its reason when the core cannot read it, and as unsupported when the
	/// host draws no materials or before the core services start over a core
	/// database.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn keep_material(&self, text: Vec<u8>) -> Result<[u8; 32], crate::KeepMaterialError> {
		use crate::KeepMaterialError::Refused;
		let materials = self
			.services
			.materials()
			.filter(|_| self.services.materials_enabled())
			.ok_or(Refused(truapi::latest::MaterialFailure::Unsupported))?;
		let id = crate::host_internal::bulletin::preimage_key(&text);
		materials.keep(id, text).await.map_err(Refused)??;
		Ok(id)
	}

	/// The resolved materials of `tree` in `context`, its shaders in `language`, filtering
	/// 32-bit float images themselves unless `float_filterable`. Each node that
	/// falls back reaches `failures` once. Until the core services start over
	/// a core database, every node draws plain.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn resolve_materials(
		&self,
		tree: &truapi::latest::RendererNode,
		context: &truapi::latest::RenderContext,
		language: crate::ShaderLanguage,
		float_filterable: bool,
		failures: Box<dyn Fn(crate::NodeFallback) + Send + Sync>,
	) -> crate::MaterialsResolution {
		self.services
			.resolve_materials(tree, context, language, float_filterable, failures)
	}

	/// Install the trusted host's authenticated username candidate source once,
	/// before serving products. Chain ownership and Chat keys remain authoritative.
	pub fn set_identity_backend_host(
		&self,
		host: Arc<dyn crate::platform::IdentityBackendHost>,
	) -> bool {
		self.services.install_identity_backend_host(host)
	}

	/// Capture the wallet activation fence for a host-owned identity operation.
	pub fn local_identity_context(
		&self,
	) -> Result<crate::runtime::LocalIdentityContext, v01::GenericError> {
		self.role.local_identity_context()
	}

	/// Sign a backend challenge under the captured UID activation.
	pub fn local_identity_auth_proof(
		&self,
		activation_id: &str,
		challenge: &[u8],
	) -> Result<Vec<u8>, v01::GenericError> {
		self.role.local_identity_auth_proof(activation_id, challenge)
	}

	/// Build registration JSON using verified proofs and Asset Hub time.
	pub async fn local_lite_registration_body(
		&self,
		activation_id: &str,
		username_base: &str,
		verifier: [u8; 32],
	) -> Result<String, v01::GenericError> {
		self.role
			.local_lite_registration_body(activation_id, username_base, verifier)
			.await
	}

	/// Refresh identity metadata only for the captured wallet activation.
	pub async fn refresh_local_identity_for(
		&self,
		activation_id: &str,
	) -> Result<crate::runtime::LocalIdentity, v01::GenericError> {
		self.role.refresh_local_identity(activation_id).await
	}

	/// Refresh the current wallet's authoritative identity.
	pub async fn refresh_local_identity(
		&self,
	) -> Result<crate::runtime::LocalIdentity, v01::GenericError> {
		let context = self.local_identity_context()?;
		self.refresh_local_identity_for(&context.activation_id).await
	}

	/// Inspect allowances without granting or allocating resources.
	pub async fn get_wallet_allowance_snapshot(
		&self,
		activation_id: &str,
		product_ids: Vec<String>,
	) -> Result<crate::runtime::WalletAllowanceSnapshot, v01::GenericError> {
		self.role.get_wallet_allowance_snapshot(activation_id, product_ids).await
	}

	/// Read authenticated contacts for host-owned UI only.
	pub async fn get_native_chat_contacts(
		&self,
	) -> Result<crate::runtime::NativeChatContactsSnapshot, v01::GenericError> {
		self.role.get_native_chat_contacts().await
	}

	/// Read the active local session's X25519 chat identity private key.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.session_chat_identity_key"))]
	pub fn session_chat_identity_key(&self) -> Option<[u8; 32]> {
		self.role.session_state().current()?.identity_chat_private_key
	}

	/// Stop background renewal of a statement allowance after a native
	/// settings edit, which writes the decision without the product runtime.
	#[cfg(not(target_arch = "wasm32"))]
	pub(crate) async fn stop_statement_allowance_renewal(
		&self,
		product_id: &ProductId,
		derivation_index: Option<&v01::DerivationIndex>,
	) -> Result<(), v01::GenericError> {
		self.role
			.accounts()
			.statement_allowance_withdrawn(product_id, derivation_index)
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Drop execution-local account approvals after a native settings mutation.
	#[cfg(not(target_arch = "wasm32"))]
	pub(crate) fn forget_account_access_approvals(&self, product_id: &ProductId) {
		self.role.accounts().consent().forget_allowed_once_for(product_id);
	}

	/// Build a product administration handle with adapters scoped to one
	/// native executable connection.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn product_admin_with(
		&self,
		product: ProductContext,
		adapters: ConnectionAdapters,
	) -> HostAdmin {
		self.admin_for_product(product, adapters)
	}

	/// Return whether this host currently has an authenticated signing session.
	pub fn has_active_session(&self) -> bool {
		self.role.session_state().current().is_some()
	}

	/// Invalidate the previous executable's account authority without removing
	/// the product's saved values. Stop the old execution before rebinding.
	pub async fn revoke_product_capabilities(
		&self,
		product_id: &ProductId,
	) -> Result<(), v01::GenericError> {
		self.role
			.clear_product_state(product_id)
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Revoke one product's grants from the current local activation and
	/// clear the values it wrote to product storage, while preserving
	/// unrelated products.
	///
	/// Clears what is kept under exactly `product_id`, whether or not the
	/// stack serves it. Stop the product's executions first: a value a
	/// running execution writes after the clear is kept.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.clear_product_state", %product_id))]
	pub async fn clear_product_state(
		&self,
		product_id: &ProductId,
	) -> Result<(), v01::GenericError> {
		self.revoke_product_capabilities(product_id).await?;
		self.services
			.clear_product_storage(product_id)
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Activate a wallet-local session from the root entropy the host holds.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.activate_local_session"))]
	pub async fn activate_local_session(
		&self,
		entropy: RootEntropy,
	) -> Result<(), v01::GenericError> {
		self.role
			.activate_local_session(entropy)
			.await
			.map_err(|err| v01::GenericError { reason: err.to_string() })
	}

	/// Activate a wallet-local session from the root entropy the host holds and
	/// attach known identity metadata.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.activate_local_session_with_identity"))]
	pub async fn activate_local_session_with_identity(
		&self,
		entropy: RootEntropy,
		lite_username: Option<String>,
	) -> Result<(), v01::GenericError> {
		self.role
			.activate_local_session_with_identity(entropy, lite_username)
			.await
			.map_err(|err| v01::GenericError { reason: err.to_string() })
	}

	/// Import the existing iOS-compatible Lite Person key into RFC-0024 state.
	pub async fn ensure_legacy_lite_person_provider(
		&self,
		people_chain_id: [u8; 32],
		owner: &ProductId,
	) -> Result<(), v01::GenericError> {
		self.role
			.ensure_legacy_lite_person_provider(people_chain_id, owner)
			.await
			.map_err(ring_vrf_admin_error)
	}

	/// Inspect both resource chains without allocating, prompting, or granting.
	/// Unavailable or malformed chain reads fail closed.
	pub async fn product_resource_status(
		&self,
		product: ProductContext,
	) -> Result<ProductResourceStatus, v01::GenericError> {
		self.role
			.product_resources(&product.product_id, None)
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Recover Bulletin and index-zero PGAS capacity after host-owned user review.
	///
	/// The embedding must persist its pending-allocation marker before calling
	/// with `allocate_missing = true`. After an uncertain result, pass `false`:
	/// existing capacity may be recovered, but missing capacity is never claimed
	/// again. Automatic signing is granted only after both chains confirm capacity.
	/// This trusted-host operation is not exposed through the product protocol.
	pub async fn recover_product_resources(
		&self,
		product: ProductContext,
		allocate_missing: bool,
	) -> Result<ProductResourceStatus, v01::GenericError> {
		self.role
			.product_resources(&product.product_id, Some(allocate_missing))
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Pre-warm the canonical smart-contract allowance for a published product.
	pub async fn prewarm_smart_contract_allowance(
		&self,
		product_id: &ProductId,
		derivation_index: v01::DerivationIndex,
	) -> Result<(), v01::GenericError> {
		self.role
			.prewarm_smart_contract_allowance(product_id, derivation_index)
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	/// Answer a pairing host's handshake deeplink and serve the resulting SSO
	/// session until it ends.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.respond_to_pairing"))]
	pub async fn respond_to_pairing(
		&self,
		deeplink: &str,
	) -> Result<ResponderExit, v01::GenericError> {
		self.role.sso_responder().respond_to_pairing(deeplink).await.map_err(Into::into)
	}

	/// Tell a pairing host that allowance allocation is under way, so it leaves
	/// its QR screen while the allocation runs.
	///
	/// Answering needs this host's own statement-store allowance, so register
	/// the `WalletSso` renewal target before calling.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.notify_pairing_allowance_allocation"))]
	pub async fn notify_pairing_allowance_allocation(
		&self,
		deeplink: &str,
	) -> Result<crate::runtime::AnnouncedPairing, v01::GenericError> {
		self.role
			.sso_responder()
			.notify_pairing_allowance_allocation(deeplink)
			.await
			.map_err(Into::into)
	}

	/// Tell a pairing host that pairing failed, so it reports `reason` and
	/// offers a retry.
	///
	/// Owed to any host that was sent
	/// [`Self::notify_pairing_allowance_allocation`]: it has dropped its QR and
	/// waits without a deadline. Takes that call's handle, so the notice is
	/// signed by the account that already reached this host even if the signer
	/// has rotated since.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.notify_pairing_failed"))]
	pub async fn notify_pairing_failed(
		&self,
		announced: &crate::runtime::AnnouncedPairing,
		reason: String,
	) -> Result<(), v01::GenericError> {
		self.role
			.sso_responder()
			.notify_pairing_failed(announced, reason)
			.await
			.map_err(Into::into)
	}

	/// Answer a pairing host's handshake without entering its long-lived serve loop.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.establish_pairing"))]
	pub async fn establish_pairing(&self, deeplink: &str) -> Result<(), v01::GenericError> {
		self.role.sso_responder().establish_pairing(deeplink).await.map_err(Into::into)
	}

	/// Resume a previously paired host from its persisted public peer keys.
	///
	/// Only [`ResponderExit::PeerDisconnected`] authorizes removing the durable
	/// pairing. Retain it after [`ResponderExit::SubscriptionEnded`] or an error.
	/// After [`ResumePairingError::Interrupted`] the call can be made again;
	/// after [`ResumePairingError::CannotServe`] it fails the same way until
	/// the local session changes.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.resume_pairing"))]
	pub async fn resume_pairing(
		&self,
		peer: PairedSsoPeer,
	) -> Result<ResponderExit, ResumePairingError> {
		self.role.sso_responder().resume_pairing(peer).await
	}

	/// Notify a paired host that this signing host is ending their SSO session.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.disconnect_paired_host"))]
	pub async fn disconnect_paired_host(
		&self,
		peer: PairedSsoPeer,
	) -> Result<(), v01::GenericError> {
		self.role.sso_responder().disconnect_paired_host(peer).await.map_err(Into::into)
	}

	/// Bind an external SSO transport to the wallet matching both of its keys.
	pub fn open_sso_service(
		&self,
		own_statement_account_id: [u8; 32],
		own_encryption_public_key: [u8; 32],
	) -> Result<SsoAccountHolderService, AuthorityError> {
		self.role
			.sso_responder()
			.open_service(own_statement_account_id, own_encryption_public_key)
	}
}

/// Installs the materials on the device over `db` and, when the host draws
/// them, fetches what saved Pocket faces draw and `db` lacks. Does nothing
/// when materials are already installed.
#[cfg(not(target_arch = "wasm32"))]
fn start_materials(services: &Arc<RuntimeServices>, db: crate::store::Db) {
	let materials = materials(services, db);
	if services.install_materials(materials.clone()) && services.materials_enabled() {
		services.spawner.spawn(materials.fetch_saved());
	}
}

/// The materials on the device over `db`, fetched over the core's own
/// Bulletin connection.
#[cfg(not(target_arch = "wasm32"))]
fn materials(services: &Arc<RuntimeServices>, db: crate::store::Db) -> crate::materials::Materials {
	let timer: Arc<dyn crate::time::Timer> = Arc::new(crate::time::RealTimer);
	let bulletin = crate::BulletinLookup::new(Arc::new(Arc::downgrade(services)), timer.clone());
	crate::materials::Materials::new(db, Arc::new(bulletin), timer, services.spawner.clone())
}

/// What signs the attempts the durable engine's domains build.
#[cfg(not(target_arch = "wasm32"))]
struct DurableSigners {
	/// Item keys, for NFT transfers.
	items: Arc<dyn crate::nft::ItemSigner>,
	/// PGAS claims.
	claims: Arc<dyn crate::pgas_claims::PgasClaimBuilder>,
	/// Product account keys, for products' calls.
	products: Arc<dyn crate::product_transactions::ProductSigner>,
}

/// Installs the durable transaction engine over `db`, with the PGAS claims
/// and products' transactions registered with it, reports its pending work
/// and starts its submissions. `None` when an engine is already installed.
#[cfg(not(target_arch = "wasm32"))]
fn start_durable_engine(
	services: &Arc<RuntimeServices>,
	db: crate::store::Db,
	signers: DurableSigners,
) -> Option<Arc<crate::durable::DurableTxEngine>> {
	let product_signer = signers.products.clone();
	let engine = durable_engine(services, db.clone(), signers);
	if !services.install_durable_engine(engine.clone()) {
		return None;
	}
	services.install_pgas_claims(crate::pgas_claims::PgasClaims::new(engine.clone()));
	let transactions = product_transactions(services, db, &engine, product_signer);
	services.install_product_transactions(transactions);
	forward_durable_work(services, &engine);
	Some(engine)
}

/// Products' durable transactions over `engine`, whose calls `signer` signs.
#[cfg(not(target_arch = "wasm32"))]
fn product_transactions(
	services: &RuntimeServices,
	db: crate::store::Db,
	engine: &Arc<crate::durable::DurableTxEngine>,
	signer: Arc<dyn crate::product_transactions::ProductSigner>,
) -> crate::product_transactions::ProductTransactions {
	use crate::product_transactions::{ProductTransactions, ProductTransactionsDeps};

	let chain = Arc::new(services.chain.clone());
	ProductTransactions::new(ProductTransactionsDeps {
		db,
		engine: engine.clone(),
		domains: product_domains(services),
		signer,
		extrinsics: services.extrinsics.clone(),
		heads: chain.clone(),
		blocks: chain,
	})
}

/// The chains of the stack the host runs that take products' transactions.
#[cfg(not(target_arch = "wasm32"))]
fn product_domains(services: &RuntimeServices) -> crate::product_transactions::ProductDomains {
	let chains = services.stack().chains();
	crate::product_transactions::ProductDomains {
		asset_hub: chains.asset_hub.into(),
		people: chains.people.into(),
	}
}

/// The durable transaction engine over `db`, reading and submitting through
/// the runtime's chain connections. It serves the domains
/// [`durable_registry`] registers.
#[cfg(not(target_arch = "wasm32"))]
fn durable_engine(
	services: &RuntimeServices,
	db: crate::store::Db,
	signers: DurableSigners,
) -> Arc<crate::durable::DurableTxEngine> {
	use crate::{
		durable::{DurableDeps, DurableTxEngine},
		time::RealTimer,
	};

	let chain = Arc::new(services.chain.clone());
	let registry = durable_registry(services, signers);
	DurableTxEngine::new(DurableDeps {
		db,
		registry,
		heads: chain.clone(),
		blocks: chain.clone(),
		validator: chain.clone(),
		submitter: chain,
		timer: Arc::new(RealTimer),
		spawner: services.spawner.clone(),
	})
}

/// The domains the durable engine serves: PGAS claims on Asset Hub,
/// products' calls on Asset Hub and People, Honour votes and clears on
/// People, and NFT transfers on the Scarcity pallet. NFT transfers need
/// encrypted storage, which stores the secrets of imported item keys.
#[cfg(not(target_arch = "wasm32"))]
fn durable_registry(
	services: &RuntimeServices,
	signers: DurableSigners,
) -> crate::durable::DurableRegistry {
	use crate::{
		pgas_claims::with_pgas_claims, product_transactions::with_product_transactions,
		runtime::with_honour,
	};

	let genesis = services.asset_hub_chain_genesis_hash().into();
	let registry =
		with_pgas_claims(crate::durable::DurableRegistry::new(), genesis, signers.claims);
	let registry = with_product_transactions(
		registry,
		&product_domains(services),
		signers.products,
		services.extrinsics.clone(),
	);
	let registry = with_honour(registry, services.stack().chains().people.into());
	with_nft_transfers(registry, services, signers.items)
}

/// `registry` with NFT transfers on the Scarcity pallet, signed by `items`,
/// when encrypted storage keeps the secrets of imported item keys.
#[cfg(not(target_arch = "wasm32"))]
fn with_nft_transfers(
	registry: crate::durable::DurableRegistry,
	services: &RuntimeServices,
	items: Arc<dyn crate::nft::ItemSigner>,
) -> crate::durable::DurableRegistry {
	use crate::nft::{ImportedSecretStore, ScarcityTransfersDeps, with_scarcity_transfers};

	let Some(encrypted) = services.encrypted_storage() else {
		tracing::warn!("no encrypted storage set, NFT transfers are off");
		return registry;
	};
	let chain = Arc::new(services.chain.clone());
	let deps = ScarcityTransfersDeps {
		storage: chain.clone(),
		heads: chain,
		genesis: services.asset_hub_chain_genesis_hash().into(),
		signer: items,
		imported: ImportedSecretStore::new(encrypted),
		extrinsics: services.extrinsics.clone(),
		budget: scarcity_move_budget(services),
	};
	with_scarcity_transfers(registry, deps)
}

/// Reads the fee-less move budget of the Scarcity pallet on Asset Hub.
#[cfg(not(target_arch = "wasm32"))]
fn scarcity_move_budget(services: &RuntimeServices) -> Arc<crate::nft::ScarcityMoveBudget> {
	let chain = Arc::new(services.chain.clone());
	let genesis = services.asset_hub_chain_genesis_hash().into();
	Arc::new(crate::nft::ScarcityMoveBudget::new(chain.clone(), chain, genesis))
}

/// Starts tracking what NFT item keys hold on Asset Hub, which runs the
/// Scarcity pallet.
#[cfg(not(target_arch = "wasm32"))]
fn start_holding_tracker(services: &RuntimeServices, ledger: crate::nft::NftLedger) {
	use crate::nft::{HoldingTracker, HoldingTrackerDeps};

	let tracker = HoldingTracker::start(HoldingTrackerDeps {
		ledger,
		storage: Arc::new(services.chain.clone()),
		genesis: services.asset_hub_chain_genesis_hash().into(),
		spawner: services.spawner.clone(),
	});
	services.install_holding_tracker(tracker);
}

/// Reports every change of the engine's pending work to the host observer,
/// for as long as the engine lives.
#[cfg(not(target_arch = "wasm32"))]
fn forward_durable_work(services: &Arc<RuntimeServices>, engine: &crate::durable::DurableTxEngine) {
	let services = Arc::downgrade(services);
	engine.report_work_to(move |pending| {
		let observer = services.upgrade().and_then(|services| services.durable_work_observer());
		if let Some(observer) = observer {
			observer.durable_work_changed(pending);
		}
	});
}

#[cfg(not(target_arch = "wasm32"))]
impl HostRuntime<SigningHost> {
	/// Record statement-store accounts the host must keep renewed across
	/// allowance periods.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.track_statement_renewal_targets"))]
	pub async fn track_statement_renewal_targets(
		&self,
		targets: Vec<crate::runtime::StatementRenewalTarget>,
	) -> Result<(), v01::GenericError> {
		self.role.track_statement_renewal_targets(targets).await.map_err(Into::into)
	}

	/// Every statement account the renewal ledger currently tracks.
	///
	/// Needs no active session, so a host can audit which entries are spending
	/// its finite per-period slots before deciding to renew.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.statement_renewal_targets"))]
	pub async fn statement_renewal_targets(
		&self,
	) -> Result<Vec<crate::runtime::TrackedStatementRenewalTarget>, v01::GenericError> {
		self.role.statement_renewal_targets().await.map_err(Into::into)
	}

	/// A signer for the identity account of the active session.
	///
	/// For the writes a host makes itself as the identity, so it keeps no
	/// entropy once the session is active. Fails without an active session.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.identity_signer"))]
	pub fn identity_signer(
		&self,
	) -> Result<crate::host_internal::extrinsic::Sr25519Signer, v01::GenericError> {
		self.role
			.identity_signer()
			.map_err(|err| v01::GenericError { reason: err.to_string() })
	}

	/// Root public key the active identity records its fixed ledger entries
	/// under.
	///
	/// Needs an active session, and fails with `Disconnected` without one.
	/// Compare it against each entry's owner to tell what a pass will renew
	/// from what it will prune.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.statement_renewal_owner_key"))]
	pub fn statement_renewal_owner_key(&self) -> Result<truapi::Bytes32, v01::GenericError> {
		self.role.statement_renewal_owner_key().map_err(Into::into)
	}

	/// Stop renewing one fixed statement account.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.untrack_statement_renewal_account"))]
	pub async fn untrack_statement_renewal_account(
		&self,
		account_id: &[u8; 32],
	) -> Result<bool, v01::GenericError> {
		self.role
			.untrack_statement_renewal_account(account_id)
			.await
			.map_err(Into::into)
	}

	/// Run one statement-store renewal pass now and return per-target
	/// outcomes. This is the primary entry point; hosts whose process cannot
	/// stay alive (mobile) call it from an OS scheduler instead of
	/// [`Self::start_statement_allowance_renewal`].
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.renew_statement_allowances"))]
	pub async fn renew_statement_allowances(
		&self,
	) -> Result<crate::statement_allowance::renewal::StatementRenewalReport, v01::GenericError> {
		self.role.renew_statement_allowances().await.map_err(Into::into)
	}

	/// Start the periodic statement-store renewal loop (hourly, plus a tick
	/// just after each period boundary). Idempotent; the loop stops when this
	/// runtime is dropped.
	#[instrument(skip_all, fields(runtime.method = "signing_host_runtime.start_statement_allowance_renewal"))]
	pub fn start_statement_allowance_renewal(&self) {
		self.role.start_statement_allowance_renewal();
	}

	/// Delay until the next renewal pass is due, for hosts that schedule
	/// wake-ups through an OS scheduler instead of the in-process loop.
	pub fn next_statement_renewal_delay(&self) -> std::time::Duration {
		std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|now| crate::statement_allowance::renewal::next_tick_delay(now.as_secs()))
			.unwrap_or(std::time::Duration::from_hours(1))
	}
	/// The most recent pass the in-process renewal loop ran.
	///
	/// `None` until a pass has run, which is "not yet" rather than healthy. A host
	/// driving the loop has no return value to inspect, so this is where it learns
	/// that a period was exhausted and an allowance went unrenewed.
	pub fn last_statement_renewal_report(
		&self,
	) -> Option<crate::statement_allowance::renewal::StatementRenewalReport> {
		self.role.last_statement_renewal_report()
	}
}

/// Action streams shared by every connection of one execution.
#[derive(Clone)]
pub struct ConnectionActions {
	/// Chat actions the host publishes to the product.
	pub chat: Arc<ActionChannel<truapi::latest::HostChatActionSubscribeItem>>,
	/// Renderer actions the host publishes to the product.
	pub renderer: Arc<ActionChannel<truapi::latest::HostRendererActionSubscribeItem>>,
	/// The `Materials` nodes that fell back in the execution's bodies.
	pub renderer_failures: Arc<ActionChannel<truapi::latest::HostRendererFailureSubscribeItem>>,
}

impl Default for ConnectionActions {
	fn default() -> Self {
		Self {
			chat: Arc::new(ActionChannel::chat()),
			renderer: Arc::new(ActionChannel::renderer()),
			renderer_failures: Arc::new(ActionChannel::renderer_failures()),
		}
	}
}

impl ConnectionActions {
	/// Close every channel and discard its buffered items.
	pub fn close(&self) {
		self.chat.close();
		self.renderer.close();
		self.renderer_failures.close();
	}
}

/// Adapters scoped to one product connection: the platform serving its
/// syscalls, optional capability adapters, and the connection's host-fed
/// action streams. Unscoped connections use [`Self::from_services`].
///
/// `pocket_platform` is the same kind of optional adapter for the card
/// collection, `profile_platform` for host-rendered profiles, and `game_platform`
/// for the product's game reminder.
#[derive(Clone)]
pub struct ConnectionAdapters {
	pub platform: Arc<dyn Platform>,
	pub chat_platform: Option<Arc<dyn ChatPlatform>>,
	pub contacts_platform: Option<Arc<dyn ContactsPlatform>>,
	pub profile_platform: Option<Arc<dyn ProfilePlatform>>,
	/// Live OS permission state for this connection. It travels here rather
	/// than on the host runtime because a native host builds one platform per
	/// product execution, so the object that reports OS state has to be the
	/// same one that presents the prompt.
	pub permission_status: Option<Arc<dyn PermissionStatusHost>>,
	/// SDK and internal network connections must share an execution's one-use grants.
	pub permission_grants: Arc<crate::host_internal::permissions::TemporaryPermissions>,
	pub actions: ConnectionActions,
	pub pocket_platform: Option<Arc<dyn PocketPlatform>>,
	pub media_platform: Option<Arc<dyn MediaPlatform>>,
	pub game_platform: Option<Arc<dyn GamePlatform>>,
	pub scanner_platform: Option<Arc<dyn ScannerPlatform>>,
	/// Control of the card face under this connection's Widget, when the host draws one.
	pub expanded_card: Option<Arc<dyn ExpandedCardHost>>,
}

impl ConnectionAdapters {
	/// Default adapters for a connection without native scoping.
	pub fn from_services(services: &RuntimeServices) -> Self {
		Self {
			platform: services.platform.clone(),
			chat_platform: services.chat_platform.clone(),
			contacts_platform: services.contacts_platform(),
			profile_platform: services.profile_platform(),
			permission_status: services.permission_status_host(),
			permission_grants: Arc::default(),
			actions: ConnectionActions::default(),
			pocket_platform: services.pocket_platform(),
			expanded_card: None,
			game_platform: services.game_platform(),
			media_platform: services.media_platform(),
			scanner_platform: services.scanner_platform(),
		}
	}
}

fn ring_vrf_admin_error(
	error: crate::host_internal::sso_messages::RingVrfError,
) -> v01::GenericError {
	v01::GenericError {
		reason: match error {
			crate::host_internal::sso_messages::RingVrfError::Unknown { reason } => reason,
			other => format!("{other:?}"),
		},
	}
}

/// Product-scoped administration handle for host UI.
///
/// Host UI should use this when it needs to inspect or update core-owned state
/// without owning a product frame endpoint.
pub struct HostAdmin {
	host_session: Arc<dyn HostSession>,
	product_runtime: Arc<dyn ProductRuntimeAdmin>,
}

impl HostAdmin {
	/// Product runtime managed by this admin handle.
	#[cfg(any(test, not(target_arch = "wasm32")))]
	pub fn product_runtime(&self) -> &Arc<dyn ProductRuntimeAdmin> {
		&self.product_runtime
	}

	/// Build an admin handle for one product connection.
	#[instrument(skip_all, fields(runtime.method = "host_admin.new"))]
	pub fn new<H: AccountHolder>(
		services: Arc<RuntimeServices>,
		accounts: Arc<HostAccounts<H>>,
		host_session: Arc<dyn HostSession>,
		product: ProductContext,
		adapters: ConnectionAdapters,
	) -> Self {
		let product_runtime = Arc::new(ProductRuntimeHost::from_services(
			services,
			adapters,
			accounts,
			host_session.clone(),
			product,
		));
		Self { host_session, product_runtime }
	}

	/// Core-owned logout/disconnect.
	#[instrument(skip_all, fields(runtime.method = "host_admin.disconnect_session"))]
	pub async fn disconnect_session(&self) {
		self.host_session.disconnect().await;
	}

	/// Resolve Calling's authority-derived scope without prompting or opening Media.
	pub async fn calling_permission_authorization_request(
		&self,
	) -> Result<PermissionAuthorizationRequest, v01::GenericError> {
		self.product_runtime
			.connection()
			.calling_permission_authorization_request()
			.await
	}

	/// Read a stored permission authorization status without prompting.
	///
	/// A device capability also resolves the host application's OS gate, so an
	/// OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[instrument(skip_all, fields(runtime.method = "host_admin.permission_authorization_status"))]
	pub async fn permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, v01::GenericError> {
		self.product_runtime.connection().permission_authorization_status(request).await
	}

	/// Read stored permission authorization statuses without prompting.
	///
	/// A device capability also resolves the host application's OS gate, so an
	/// OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[instrument(skip_all, fields(runtime.method = "host_admin.permission_authorization_statuses"))]
	pub async fn permission_authorization_statuses(
		&self,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, v01::GenericError> {
		self.product_runtime
			.connection()
			.permission_authorization_statuses(requests)
			.await
	}

	/// Update a stored permission authorization status.
	#[instrument(skip_all, fields(runtime.method = "host_admin.set_permission_authorization_status"))]
	pub async fn set_permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), v01::GenericError> {
		self.product_runtime.set_permission_authorization_status(request, status).await
	}

	/// Re-read stored product authorization without prompting or writing.
	pub async fn refresh_permission_authorization(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<(), v01::GenericError> {
		self.product_runtime
			.connection()
			.refresh_permission_authorization(request)
			.await
	}
}

#[async_trait::async_trait]
impl CoreAdmin for HostAdmin {
	async fn disconnect_session(&self) -> Result<(), v01::GenericError> {
		HostAdmin::disconnect_session(self).await;
		Ok(())
	}

	async fn get_permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, v01::GenericError> {
		self.permission_authorization_status(request).await
	}

	async fn get_permission_authorization_statuses(
		&self,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, v01::GenericError> {
		self.permission_authorization_statuses(requests).await
	}

	async fn set_permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), v01::GenericError> {
		HostAdmin::set_permission_authorization_status(self, request, status).await
	}

	async fn refresh_permission_authorization(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<(), v01::GenericError> {
		HostAdmin::refresh_permission_authorization(self, request).await
	}

	async fn get_session_chat_identity_key(&self) -> Result<Option<[u8; 32]>, v01::GenericError> {
		Ok(self
			.host_session
			.session_state()
			.current()
			.and_then(|session| session.identity_chat_private_key))
	}

	async fn get_device_statement_key(&self) -> Result<Option<Vec<u8>>, v01::GenericError> {
		Ok(self
			.host_session
			.session_state()
			.current()
			.and_then(|session| session.sso)
			.map(|sso| sso.ss_secret.to_vec()))
	}

	async fn get_device_encryption_key(&self) -> Result<Option<[u8; 32]>, v01::GenericError> {
		self.product_runtime
			.device_encryption_secret()
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}

	async fn get_product_subtree_public_key(
		&self,
		product_id: &ProductId,
		timeout_ms: Option<u32>,
	) -> Result<Option<[u8; 32]>, v01::GenericError> {
		self.product_runtime
			.product_subtree_public_key(product_id, subtree_timeout(timeout_ms))
			.await
			.map_err(|error| v01::GenericError { reason: error.to_string() })
	}
}

/// How long a subtree lookup waits, `timeout_ms` or the default authority timeout.
fn subtree_timeout(timeout_ms: Option<u32>) -> Duration {
	timeout_ms
		.map(|timeout_ms| Duration::from_millis(u64::from(timeout_ms)))
		.unwrap_or(DEFAULT_REMOTE_AUTHORITY_RESPONSE_TIMEOUT)
}

/// Target-neutral host runtime wrapper.
///
/// `ProductRuntime` is product-scoped. It owns the dispatcher core for one product
/// connection and handles byte-frame ingress, response/subscription egress, and
/// in-flight dispatch cancellation on dispose.
pub struct ProductRuntime {
	worker_socket: OnceLock<Arc<WorkerSocket>>,
	activity: Arc<ConnectionActivity>,
	admin: HostAdmin,
	transport: Arc<SinkTransport>,
	host_subscriptions: Arc<HostInitiatedSubscriptionManager>,
	disposed: Arc<AtomicBool>,
	next_dispatch_id: AtomicU64,
	/// Whether a frame this connection could not decode has been reported
	/// already. One report says the product's framing is wrong, which is the
	/// whole of what a second one would say.
	reported_undecodable_frame: AtomicBool,
}

struct ConnectionActivity {
	core: TrUApiCore,
	/// How the funding registry calls this connection, when it is a worker's,
	/// with the product it calls.
	funding_link: Option<(ProductId, Arc<dyn FundingProviderLink>)>,
	in_flight: Mutex<HashMap<u64, AbortHandle>>,
}

/// One product connection of a worker, as its execution calls it.
pub struct WorkerSocket {
	control: ProductRuntimeControl,
	activity: Arc<ConnectionActivity>,
}

impl WorkerSocket {
	/// Select this socket for funding calls, returning the connection if the route changed.
	pub fn select_funding(&self) -> Option<Arc<ProductConnection>> {
		let connection = &self.control.connection;
		self.activity.link_funding(connection.services()).then(|| connection.clone())
	}

	/// Ask the worker to draw a body over this connection and stream its redraws.
	///
	/// Fails as [`ProductRuntimeControl::render`] does.
	pub fn render(
		&self,
		request: latest::ProductRendererRenderRequest,
	) -> Result<
		truapi::Subscription<latest::RendererNode, truapi::CallError<latest::GenericError>>,
		ProductRuntimeError,
	> {
		self.control.render(request)
	}

	/// End this connection.
	pub fn dispose(&self) {
		self.activity.dispose(&self.control);
	}
}

/// Host-facing control handle for pushing native events into one concrete
/// product connection.
#[derive(Clone)]
pub struct ProductRuntimeControl {
	connection: Arc<ProductConnection>,
	transport: Arc<SinkTransport>,
	host_subscriptions: Arc<HostInitiatedSubscriptionManager>,
	disposed: Arc<AtomicBool>,
}

/// A context v0.1 can express goes out as V1 so a v0.1 product decodes it, and
/// only a footer context, which a product docks through a v0.2 call, goes out as V2.
const RENDER_REQUEST_VERSION_EVERY_PRODUCT_DECODES: u8 = 1;

impl ConnectionActions {
	/// Share the execution's queues, including actions published during startup.
	pub fn for_worker<Role: HostRole>(
		host: &HostRuntime<Role>,
		execution: &WorkerExecution,
		chat_supported: bool,
		rooms: Option<Weak<dyn WorkerChatRooms>>,
	) -> Self {
		let session = host.role.host_session().session_state();
		worker_manager::prepare_actions(execution, &session, chat_supported, rooms)
	}
}

impl<Role: HostRole> HostRuntime<Role> {
	/// Bind a transport connection to the execution that opened it.
	///
	/// The connection becomes live when the product handshakes.
	/// A connection opened during retirement shares its execution's revocation flag.
	pub fn connect_worker(
		&self,
		execution: &Arc<WorkerExecution>,
		adapters: ConnectionAdapters,
		sink: Arc<dyn FrameSink>,
	) -> Result<ProductRuntime, WorkerOpenError> {
		let context =
			ProductContext::new_with_execution(execution.product().clone(), ExecutableKind::Worker);
		let product = self.new_product(context, adapters, sink);
		let revoked = worker_manager::revocation(execution);
		product.transport.worker_revoked.get_or_init(|| revoked.clone());
		let socket = product.worker_socket.get_or_init(|| {
			Arc::new(WorkerSocket {
				control: product.control(),
				activity: product.activity.clone(),
			})
		});
		product.admin.product_runtime.connection().bind_worker(
			execution,
			socket,
			product.disposed.clone(),
		);
		if revoked.load(Ordering::Acquire) {
			product.dispose();
			return Err(WorkerOpenError::Closed);
		}
		Ok(product)
	}

	/// Build a transport connection for a worker on this host, with the host's default adapters.
	///
	/// A successful product handshake makes the connection available to callers. Disposing it
	/// removes only that connection. A different host or a retired execution cannot open one.
	pub fn worker_product_runtime(
		&self,
		execution: &Arc<WorkerExecution>,
		sink: Arc<dyn FrameSink>,
	) -> Result<ProductRuntime, WorkerOpenError> {
		if !execution.issued_by(self.workers()) {
			return Err(WorkerOpenError::WrongHost);
		}
		if !execution.is_current() {
			return Err(WorkerOpenError::Closed);
		}
		let actions = ConnectionActions::for_worker(
			self,
			execution,
			self.services.chat_platform.is_some(),
			None,
		);
		let adapters =
			ConnectionAdapters { actions, ..ConnectionAdapters::from_services(&self.services) };
		self.connect_worker(execution, adapters, sink)
	}
}

impl ProductRuntimeControl {
	/// Whether the product connection behind this control has ended.
	pub fn is_disposed(&self) -> bool {
		self.transport.is_closed()
	}

	fn connection(&self) -> Result<&ProductConnection, ProductRuntimeError> {
		if self.is_disposed() {
			return Err(ProductRuntimeError::Closed);
		}
		Ok(&self.connection)
	}

	/// Resolve the active connection's immutable Calling scope for host settings.
	pub async fn calling_permission_authorization_request(
		&self,
	) -> Result<PermissionAuthorizationRequest, v01::GenericError> {
		let runtime = self
			.connection()
			.map_err(|_| v01::GenericError { reason: "Product runtime is closed".into() })?;
		runtime.calling_permission_authorization_request().await
	}

	/// Re-read this connection's stored authorization without starting Media.
	pub async fn refresh_permission_authorization(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<(), v01::GenericError> {
		let runtime = self
			.connection()
			.map_err(|_| v01::GenericError { reason: "Product runtime is closed".into() })?;
		runtime.refresh_permission_authorization(request).await
	}

	/// Publish one host-authored Chat action into this connection's action
	/// stream, buffering it until the product subscribes.
	pub fn publish_chat_action(
		&self,
		action: v01::HostChatActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.connection()?
			.publish_chat_action(truapi::versioned::chat::HostChatActionSubscribeItem::V1(action))
	}

	/// Publish one action triggered inside a product-rendered body into this
	/// connection's renderer action stream, buffering it until the product
	/// subscribes.
	pub fn publish_renderer_action(
		&self,
		item: truapi::latest::HostRendererActionSubscribeItem,
	) -> Result<(), ProductRuntimeError> {
		self.connection()?.publish_renderer_action(item.into())
	}

	/// The resolved materials of `tree`, a body this connection's product
	/// rendered in `context`, its shaders in `language`, filtering 32-bit float
	/// images themselves unless `float_filterable`. A node that falls back is
	/// logged and reported to the product through `Renderer::failure_subscribe`,
	/// once.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn resolve_materials(
		&self,
		tree: &truapi::latest::RendererNode,
		context: &truapi::latest::RenderContext,
		language: crate::ShaderLanguage,
		float_filterable: bool,
	) -> Result<crate::MaterialsResolution, ProductRuntimeError> {
		let services = self.connection()?.services();
		let connection = self.connection.clone();
		let reported = context.clone();
		let failures = Box::new(move |failure: crate::NodeFallback| {
			// A product that never subscribes fills the buffer, and later
			// reports are dropped: the device log still has them.
			let _ = connection.publish_renderer_failure(failure.report(reported.clone()).into());
		});
		Ok(services.resolve_materials(tree, context, language, float_filterable, failures))
	}

	/// Ask the connected product to draw a body.
	///
	/// Each item replaces the current tree. Dropping the subscription stops the render.
	pub fn render(
		&self,
		request: truapi::latest::ProductRendererRenderRequest,
	) -> Result<
		truapi::Subscription<latest::RendererNode, truapi::CallError<latest::GenericError>>,
		ProductRuntimeError,
	> {
		use core::task::{Poll, ready};
		use latest::{PocketCardSide, RenderContext};
		let connection = self.connection()?;
		connection.renderer_access()?;
		let (mut record, mut back) = match &request.context {
			RenderContext::PocketCard { card_id } => {
				(connection.record_pocket_face(card_id, PocketCardSide::Front), None)
			},
			RenderContext::PocketCardBack { card_id } => (
				connection.record_pocket_face(card_id, PocketCardSide::Back),
				Some((self.connection.clone(), card_id.clone())),
			),
			_ => (None, None),
		};
		let request = truapi::versioned::renderer::ProductRendererRenderRequest::from_latest(
			request,
			RENDER_REQUEST_VERSION_EVERY_PRODUCT_DECODES,
		);
		let transport: Arc<dyn Transport> = self.transport.clone();
		let mut stream = crate::generated::dispatcher::renderer_render(
			&self.host_subscriptions,
			transport,
			request,
		);
		let stream = futures::stream::poll_fn(move |cx| {
			let end = match ready!(stream.poll_next_unpin(cx)) {
				Some(Ok(item)) => {
					let mut node = item.into_latest();
					node.clear_refused_inline_images();
					if let Some((connection, card_id)) = back.take() {
						connection.mark_back_drawn(card_id);
					}
					if let Some(record) = &mut record {
						record(&node);
					}
					return Poll::Ready(Some(Ok(node)));
				},
				Some(Err(error)) => Some(Err(crate::interrupt::interrupt_into_latest(error))),
				None => None,
			};
			record.take();
			Poll::Ready(end)
		});
		Ok(truapi::Subscription::new(stream))
	}
}

/// Calls a funding provider's worker through its product connection, each
/// call awaiting the worker's one answer.
struct WorkerFundingLink {
	transport: Arc<SinkTransport>,
	host_subscriptions: Arc<HostInitiatedSubscriptionManager>,
}

impl WorkerFundingLink {
	fn transport(&self) -> Arc<dyn Transport> {
		self.transport.clone()
	}
}

impl FundingProviderLink for WorkerFundingLink {
	fn assign(&self, session: v01::FundingAssignment) -> BoxFuture<'static, bool> {
		use truapi::versioned::funding_provider::ProductFundingAssignRequest;
		let subscriptions = self.host_subscriptions.clone();
		let transport = self.transport();
		Box::pin(async move {
			crate::generated::dispatcher::funding_provider_assign(
				&subscriptions,
				transport,
				ProductFundingAssignRequest::V1(v01::ProductFundingAssignRequest { session }),
			)
			.await
			.is_ok()
		})
	}

	fn quote(
		&self,
		ask: latest::FundingQuoteAsk,
	) -> BoxFuture<'static, Option<v01::FundingQuoteAnswer>> {
		use truapi::versioned::funding_provider::{
			ProductFundingQuoteRequest, ProductFundingQuoteResponse,
		};
		let subscriptions = self.host_subscriptions.clone();
		let transport = self.transport();
		Box::pin(async move {
			let ProductFundingQuoteResponse::V1(answer) =
				crate::generated::dispatcher::funding_provider_quote(
					&subscriptions,
					transport,
					ProductFundingQuoteRequest::V1(v01::ProductFundingQuoteRequest { ask }),
				)
				.await
				.ok()?;
			Some(answer)
		})
	}

	fn cancel(&self, intent: String) -> BoxFuture<'static, Option<v01::FundingCancelAnswer>> {
		use truapi::versioned::funding_provider::{
			ProductFundingCancelRequest, ProductFundingCancelResponse,
		};
		let subscriptions = self.host_subscriptions.clone();
		let transport = self.transport();
		Box::pin(async move {
			let ProductFundingCancelResponse::V1(answer) =
				crate::generated::dispatcher::funding_provider_cancel(
					&subscriptions,
					transport,
					ProductFundingCancelRequest::V1(v01::ProductFundingCancelRequest { intent }),
				)
				.await
				.ok()?;
			Some(answer)
		})
	}

	fn settle_cancel(
		&self,
		intent: String,
		decision: v01::FundingCancelDecision,
	) -> BoxFuture<'static, bool> {
		use truapi::versioned::funding_provider::ProductFundingSettleCancelRequest;
		let subscriptions = self.host_subscriptions.clone();
		let transport = self.transport();
		Box::pin(async move {
			crate::generated::dispatcher::funding_provider_settle_cancel(
				&subscriptions,
				transport,
				ProductFundingSettleCancelRequest::V1(v01::ProductFundingSettleCancelRequest {
					intent,
					decision,
				}),
			)
			.await
			.is_ok()
		})
	}
}

impl ProductRuntime {
	/// Invalidate contact handles and refresh avatars for this host's runtimes.
	/// Embedders holding the host runtime may notify it instead.
	pub fn notify_contacts_changed(&self) {
		let services = self.admin.product_runtime.connection().services();
		services.invalidate_contacts();
		services.contact_avatars.contacts_changed(&services.spawner);
	}

	/// Build a product-facing host core around a platform implementation and
	/// outgoing frame sink.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.from_platform_with_config"))]
	pub fn from_platform_with_config<P>(
		platform: Arc<P>,
		host_config: PairingHostConfig,
		product: ProductContext,
		spawner: Spawner,
		sink: Arc<dyn FrameSink>,
	) -> Self
	where
		P: Platform + 'static,
	{
		Self::from_platform_with_platforms(
			platform,
			host_config,
			product,
			spawner,
			sink,
			None,
			None,
		)
	}

	/// Same as [`Self::from_platform_with_config`], with the host's chat adapter
	/// installed.
	pub fn from_platform_with_chat_platform<P>(
		platform: Arc<P>,
		host_config: PairingHostConfig,
		product: ProductContext,
		spawner: Spawner,
		sink: Arc<dyn FrameSink>,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
	) -> Self
	where
		P: Platform + 'static,
	{
		Self::from_platform_with_platforms(
			platform,
			host_config,
			product,
			spawner,
			sink,
			chat_platform,
			None,
		)
	}

	/// Same as [`Self::from_platform_with_config`], with both optional adapters
	/// installed.
	pub fn from_platform_with_platforms<P>(
		platform: Arc<P>,
		host_config: PairingHostConfig,
		product: ProductContext,
		spawner: Spawner,
		sink: Arc<dyn FrameSink>,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
		contacts_platform: Option<Arc<dyn ContactsPlatform>>,
	) -> Self
	where
		P: Platform + 'static,
	{
		let pairing = HostRuntime::<PairingHost>::with_platforms(
			platform,
			host_config,
			spawner,
			chat_platform,
			contacts_platform,
		);
		pairing.product_runtime(product, sink)
	}

	/// Build a product runtime with connection-scoped adapters.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.new"))]
	pub fn new<H: AccountHolder>(
		services: Arc<RuntimeServices>,
		accounts: Arc<HostAccounts<H>>,
		host_session: Arc<dyn HostSession>,
		product: ProductContext,
		adapters: ConnectionAdapters,
		sink: Arc<dyn FrameSink>,
	) -> Self {
		let session_state = host_session.session_state();
		let worker =
			(product.execution_kind == ExecutableKind::Worker).then(|| product.product_id.clone());
		let product_runtime = Arc::new(ProductRuntimeHost::from_services(
			services.clone(),
			adapters,
			accounts,
			host_session.clone(),
			product,
		));
		let core = TrUApiCore::from_product_runtime(
			product_runtime.clone(),
			services.spawner.clone(),
			session_state,
		);
		let admin = HostAdmin { host_session, product_runtime };
		let disposed = Arc::new(AtomicBool::new(false));
		let transport = Arc::new(SinkTransport {
			worker_revoked: OnceLock::new(),
			sink,
			disposed: disposed.clone(),
			has_debug: AtomicBool::new(false),
			debug: Mutex::new(None),
		});
		let host_subscriptions = Arc::new(HostInitiatedSubscriptionManager::new());
		let funding_link = worker.map(|product_id| {
			let link: Arc<dyn FundingProviderLink> = Arc::new(WorkerFundingLink {
				transport: transport.clone(),
				host_subscriptions: host_subscriptions.clone(),
			});
			(product_id, link)
		});
		Self {
			worker_socket: OnceLock::new(),
			activity: Arc::new(ConnectionActivity {
				core,
				funding_link,
				in_flight: Mutex::default(),
			}),
			admin,
			transport,
			host_subscriptions,
			disposed,
			next_dispatch_id: AtomicU64::new(0),
			reported_undecodable_frame: AtomicBool::new(false),
		}
	}

	/// Trusted connection identity for binding host-only adapters.
	pub fn runtime_id(&self) -> u64 {
		self.admin.product_runtime.connection().runtime_id()
	}

	/// Push one SCALE-encoded protocol frame into the dispatcher.
	///
	/// Calls after [`Self::dispose`] are ignored and return `Ok(())` without
	/// decoding. If dispose happens while a dispatch is in flight, the dispatch
	/// is aborted and this method still returns `Ok(())`.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.receive_frame"))]
	pub async fn receive_frame(&self, frame: Vec<u8>) -> Result<(), ProductRuntimeError> {
		if self.transport.is_closed() {
			return Ok(());
		}

		// Tap inbound before decode, so a corrupt frame is still observed.
		if let Some((channel_id, debug)) = self.transport.debug() {
			emit_debug(
				debug,
				DebugEvent::Frame { channel_id, dir: FrameDirection::In, bytes: frame.clone() },
			);
		}

		let message = ProtocolMessage::decode(&mut frame.as_slice()).map_err(|err| {
			// The reason goes back to the caller, which is where a device reads
			// it. What leaves is the length alone, once per connection, so a
			// product framing every call wrongly costs one event rather than
			// one per call.
			if !self.reported_undecodable_frame.swap(true, Ordering::Relaxed) {
				crate::logging::CoreEvent::new(crate::markers::WIRE_UNDECODABLE_FRAME)
					.count("frame_len", frame.len() as u64)
					.emit();
			}
			ProductRuntimeError::InvalidFrame { reason: err.to_string() }
		})?;
		let Some(message) = self.host_subscriptions.handle_message(message) else {
			return Ok(());
		};
		let dispatch_id = self.next_dispatch_id.fetch_add(1, Ordering::Relaxed);
		let (abort_handle, abort_registration) = AbortHandle::new_pair();
		// Re-check under the disposal lock so a racing dispatch cannot register
		// after `dispose` has drained the active requests.
		{
			let mut in_flight =
				self.activity.in_flight.lock().expect("in-flight dispatch mutex poisoned");
			if self.transport.is_closed() {
				return Ok(());
			}
			in_flight.insert(dispatch_id, abort_handle);
		}

		let transport: Arc<dyn Transport> = self.transport.clone();
		let _ = Abortable::new(self.activity.core.dispatch(message, transport), abort_registration)
			.await;

		let finished = self
			.activity
			.in_flight
			.lock()
			.expect("in-flight dispatch mutex poisoned")
			.remove(&dispatch_id);
		// The handle holds the executor's waker, which is dropped outside the lock.
		drop(finished);
		if self.transport.is_closed() {
			self.activity.core.cancel_subscriptions();
		}
		Ok(())
	}

	/// Return a cloneable native control handle bound to this connection.
	pub fn control(&self) -> ProductRuntimeControl {
		ProductRuntimeControl {
			connection: self.admin.product_runtime.connection().clone(),
			transport: self.transport.clone(),
			host_subscriptions: self.host_subscriptions.clone(),
			disposed: self.disposed.clone(),
		}
	}

	/// Core-owned logout/disconnect. Best-effort notifies the SSO peer when
	/// the session has channel material, then clears in-memory and persisted
	/// session state.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.disconnect_session"))]
	pub async fn disconnect_session(&self) {
		self.admin.disconnect_session().await;
	}

	/// Resolve Calling's authority-derived scope without prompting or opening Media.
	pub async fn calling_permission_authorization_request(
		&self,
	) -> Result<PermissionAuthorizationRequest, v01::GenericError> {
		self.control().calling_permission_authorization_request().await
	}

	/// Read a stored permission authorization status without prompting.
	///
	/// A device capability also resolves the host application's OS gate, so an
	/// OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.permission_authorization_status"))]
	pub async fn permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, v01::GenericError> {
		self.admin.permission_authorization_status(request).await
	}

	/// Read stored permission authorization statuses without prompting.
	///
	/// A device capability also resolves the host application's OS gate, so an
	/// OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.permission_authorization_statuses"))]
	pub async fn permission_authorization_statuses(
		&self,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, v01::GenericError> {
		self.admin.permission_authorization_statuses(requests).await
	}

	/// Re-read stored authorization after a host-private storage notification.
	pub async fn refresh_permission_authorization(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<(), v01::GenericError> {
		self.control().refresh_permission_authorization(request).await
	}

	/// Update a stored permission authorization status. `NotDetermined`
	/// clears the stored value so the next product request prompts again.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.set_permission_authorization_status"))]
	pub async fn set_permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), v01::GenericError> {
		self.admin.set_permission_authorization_status(request, status).await
	}

	/// Install a dev-only [`DebugSink`] that observes every product frame in
	/// both directions for `channel_id`. Absent by default and inert in
	/// production.
	///
	/// The sink cannot FAIL a dispatch - a panic is contained at both tap sites -
	/// but it can STALL one: `emit` is called synchronously on the frame path, and
	/// nothing here bounds how long it may take. Read [`DebugSink::emit`] before
	/// implementing one; a sink that may be slow must own its own queue and return
	/// immediately.
	pub fn set_debug_sink(&self, channel_id: ChannelId, sink: Arc<dyn DebugSink>) {
		self.transport.set_debug_sink(channel_id, sink);
	}

	/// Dispose this host core. Idempotent.
	///
	/// Disposal suppresses future outgoing frames, aborts in-flight dispatch
	/// futures, cancels active subscriptions and closes the connection's JAM
	/// peer connections.
	#[instrument(skip_all, fields(runtime.method = "product_runtime.dispose"))]
	pub fn dispose(&self) {
		self.activity.dispose(&self.control());
	}
}

impl ConnectionActivity {
	fn link_funding(&self, services: &RuntimeServices) -> bool {
		self.funding_link
			.as_ref()
			.is_some_and(|(product_id, link)| services.funding().link(product_id, link.clone()))
	}

	fn dispose(&self, control: &ProductRuntimeControl) {
		let pending = {
			let mut in_flight = self.in_flight.lock().expect("in-flight dispatch mutex poisoned");
			if control.disposed.swap(true, Ordering::AcqRel) {
				return;
			}
			core::mem::take(&mut *in_flight)
		};
		let connection = &control.connection;
		// Fence media before aborting dispatch, outside the in-flight lock.
		connection.close_media();
		for handle in pending.into_values() {
			handle.abort();
		}
		connection.worker_disconnected();
		connection.detach_chat();
		connection.detach_renderer();
		connection.release_contact_avatars();
		#[cfg(not(target_arch = "wasm32"))]
		connection.close_jam_peer_transport();
		connection.release_contact_labels();
		if let Some((product_id, link)) = &self.funding_link {
			connection.services().funding().unlink(product_id, link);
		}
		control.host_subscriptions.close();
		self.core.cancel_subscriptions();
	}
}

impl Drop for ProductRuntime {
	fn drop(&mut self) {
		if self.worker_socket.get().is_some() {
			self.dispose();
		}
	}
}

struct SinkTransport {
	worker_revoked: OnceLock<Arc<AtomicBool>>,
	sink: Arc<dyn FrameSink>,
	disposed: Arc<AtomicBool>,
	/// Fast-path flag: `false` (the production default) lets the per-frame
	/// `debug()` return without touching the mutex. Set once when a sink is
	/// installed; a reader that races the install just misses one frame.
	has_debug: AtomicBool,
	debug: Mutex<Option<(ChannelId, Arc<dyn DebugSink>)>>,
}

impl SinkTransport {
	fn is_closed(&self) -> bool {
		self.disposed.load(Ordering::Acquire) ||
			self.worker_revoked.get().is_some_and(|revoked| revoked.load(Ordering::Acquire))
	}

	/// The installed debug sink and its channel, if any. Lock-free `None` on the
	/// production path (no sink installed); only locks once one is.
	fn debug(&self) -> Option<(ChannelId, Arc<dyn DebugSink>)> {
		if !self.has_debug.load(Ordering::Relaxed) {
			return None;
		}
		// Recover from poisoning rather than panicking. Of the fixes here, moving
		// the previous sink's `drop` out of `set_debug_sink`'s critical section
		// (below) is what removes the only reachable poisoner: nothing else run
		// under this guard can unwind, the body being an
		// `Option<(ChannelId, Arc<..>)>` clone.
		//
		// That poisoner is unreachable in what ships, and not because of the
		// profile. There are two non-test `set_debug_sink` callers: `wasm.rs`, on a
		// target that cannot unwind, and `truapi-host-cli`'s `DebugTappedRuntime`
		// behind `--debugger`, which can. Both share the property that actually
		// closes the hole: each builds a fresh `SinkTransport` per
		// `product_runtime()` and installs at most once on it, so `previous` is
		// always `None` and there is no destructor to run under the lock, whatever
		// the profile or target.
		//
		// The recovery is kept regardless, because this guard sits on the per-frame
		// path in both directions and outside `emit_debug`'s `catch_unwind`, so any
		// future in-guard work that can unwind would land in live dispatch.
		self.debug.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
	}

	fn set_debug_sink(&self, channel_id: ChannelId, sink: Arc<dyn DebugSink>) {
		// Take the previous sink out under the lock, then drop it AFTER releasing.
		// `*guard = Some(..)` would drop the old `Arc` in place, running an
		// out-of-repo destructor inside the critical section: a panic there
		// poisoned the mutex, and every subsequent frame then panicked on the
		// lock. Dropping outside keeps the destructor off the critical section.
		// It is not containment - this drop is not wrapped in `catch_unwind` - and
		// it is not necessarily the last reference either: a frame being tapped
		// concurrently holds its own clone and may be the one that drops it. That
		// is why `emit_debug` takes its clone by value and drops it inside the
		// guard, so the frame path never runs the destructor uncontained.
		let previous = self
			.debug
			.lock()
			.unwrap_or_else(|poisoned| poisoned.into_inner())
			.replace((channel_id, sink));
		self.has_debug.store(true, Ordering::Relaxed);
		drop(previous);
	}
}

impl Transport for SinkTransport {
	fn send(&self, message: ProtocolMessage) {
		if self.is_closed() {
			return;
		}
		let encoded = message.encode();
		// Forward to the product first, then tap: the debugger is in the path
		// but never in the critical path for LATENCY - the product already has the
		// frame. That is not a claim about a hung sink: `emit_debug` runs
		// synchronously here, so a sink that never returns stalls this dispatch.
		// See `DebugSink::emit` for why that is caller-enforced.
		// Take the sink handle only AFTER delivery. Holding the
		// `Arc<dyn DebugSink>` clone across `emit_frame` - which is out-of-repo
		// (a JS callback via `WasmFrameSink`, or `WsFrameSink`) - means an unwind
		// there can drop the last reference and run an out-of-repo destructor
		// DURING the unwind, outside `emit_debug`'s `catch_unwind`. A panic while
		// panicking aborts. The window opens only if `set_debug_sink` replaced the
		// sink concurrently, which is why the inbound tap (whose window is empty)
		// did not need this shape.
		if !self.has_debug.load(Ordering::Relaxed) {
			self.sink.emit_frame(encoded);
			return;
		}
		self.sink.emit_frame(encoded.clone());
		if let Some((channel_id, debug)) = self.debug() {
			emit_debug(
				debug,
				DebugEvent::Frame { channel_id, dir: FrameDirection::Out, bytes: encoded },
			);
		}
	}

	fn on_message(
		&self,
		_handler: Box<dyn Fn(ProtocolMessage) + Send + Sync>,
	) -> Box<dyn FnOnce()> {
		Box::new(|| {})
	}
}

#[cfg(test)]
mod tests;
