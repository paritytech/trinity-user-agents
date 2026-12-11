use std::sync::Arc;

use futures::StreamExt;
use parity_scale_codec::Encode;
use truapi::{Bytes32, v01};

use crate::{
	BackgroundTask, ImageError, ImageReference, LoadedImage, PairedSsoPeer,
	PublicProfileResolutionOptions, ResponderExit,
	durable::RecoveryError,
	host_internal::sso_messages::{RemoteMessage, RemoteMessageData, v1},
	host_logic::root_entropy::RootEntropy,
	markers,
	platform::{ProductContext, ProductId},
	pocket_cards::{PinnedPocketCard, PocketCards},
	runtime::{AnnouncedPairing, SsoAccountHolderService, sso_remote::sso_message_id},
	store::{Db, core_db_config},
};

use crate::{PairingProposal, bindings::native::{
    HostRuntimeConfig, NativeResolvedHostRuntimeConfig, NativeCoreDatabaseError,
    NativeKeepMaterialError, shared_native_executor, NativeMaterialsObserver,
    NativeMaterialsResolution, material_language, resolve_materials,
    PocketRendererObserver, NativePublicProfileObserver,
}};
use super::SigningHostRuntime;
use super::super::{
	callbacks::{HostCallbacks, NativeChatCallbacks, NativeContactsCallbacks,
		NativeGameCallbacks, NativeScannerCallbacks, NativeStackCallbacks},
	config::NativeRuntimeConfigError,
	errors::HostRejection,
	events::EventBus,
	host_events::HostEvents,
	host_runtime::{HostBinding, HostCapabilities, HostConfiguration, HostRuntimeSetup, HostStack},
	platform::{CallbackPlatform, ChatCallbackPlatform, ContactsCallbackPlatform,
		GameCallbackPlatform, ScannerCallbackPlatform, StackCallbackHost},
	product_execution::ProductExecution,
};

mod services;

pub use services::{BalanceFeed, HostStorage, PaymentFeed, TopUpFeed};

/// Carries both kinds of core traffic to one host's callbacks.
///
/// The callbacks are held weakly, so a line in flight cannot resurrect a host
/// being torn down, and a host that has gone simply stops receiving.
struct CallbackSink {
	callbacks: std::sync::Weak<dyn HostCallbacks>,
}

impl crate::logging::HostSink for CallbackSink {
	fn log(&self, marker: &str, detail: &str) {
		if let Some(callbacks) = self.callbacks.upgrade() {
			callbacks.on_core_log(marker.to_string(), detail.to_string());
		}
	}

	fn event(&self, marker: &str, attributes: Vec<crate::logging::CoreAttribute>) {
		if let Some(callbacks) = self.callbacks.upgrade() {
			callbacks.on_core_event(marker.to_string(), attributes);
		}
	}
}

/// Resources prepared for one persistent signing host.
///
/// The runtime and storage are independent capabilities retained by the embedding host.
#[derive(uniffi::Record)]
pub struct PersistentHost {
	/// The same signing runtime used by callback-backed hosts.
	pub runtime: Arc<SigningHostRuntime>,
	/// Database-backed Pocket storage and funding resume support.
	pub storage: Arc<HostStorage>,
}

/// Open persistent services and construct a signing host over them.
///
/// Fails before serving products when storage, stack verification or local activation fails.
#[uniffi::export]
pub async fn open_persistent_host(
	callbacks: Arc<dyn HostCallbacks>,
	runtime_config: HostRuntimeConfig,
) -> Result<PersistentHost, NativeRuntimeConfigError> {
	let config: NativeResolvedHostRuntimeConfig = runtime_config.try_into()?;
	crate::logging::init();
	let host_sink = crate::logging::set_host_sink(Arc::new(CallbackSink {
		callbacks: Arc::downgrade(&callbacks),
	}));
	tracing::info!(
		target: markers::CORE_STARTED.target,
		"truapi {} is logging to this host",
		env!("CARGO_PKG_VERSION"),
	);
	callbacks.on_core_log(markers::NATIVE_HOST_RUNTIME_BOOT.target.to_string(), "host runtime ready".to_string());
	let executor = shared_native_executor().map_err(|error| {
		NativeRuntimeConfigError::RuntimeUnavailable { reason: error.to_string() }
	})?;
	let directory = &config.database_directory;
	let unavailable = |error: crate::store::DbError| NativeRuntimeConfigError::DatabaseUnavailable {
		reason: format!("{}: {error}", directory.display()),
	};
	let database = Db::open(core_db_config(directory)).await.map_err(unavailable)?;
	let events = HostEvents::new();
	let platform = Arc::new(CallbackPlatform {
		callbacks,
		events: events.bus.clone(),
		storage_events: events.bus.clone(),
	});
	let setup = HostRuntimeSetup::with_records(
		platform.clone(),
		executor.spawner(),
		Box::new(database.clone()),
		HostCapabilities {
			chat: None, contacts: None, game: None, scanner: None,
			stack: None, stack_fetch: false, pocket: None,
		},
		HostConfiguration {
			host: config.host.host_info,
			platform: config.host.platform_info,
			stack: HostStack::Bundled { stack: config.stack },
			pairing_deeplink_scheme: String::new(),
		},
	).await?;
	let pinned = PinnedPocketCard::privileged(setup.stack.tld())
		.expect("a verified stack names a dotNS TLD; qed");
	let pocket = PocketCards::open(database.clone(), pinned).await.map_err(unavailable)?;
	let runtime = setup.signing_runtime_with_materials(config.materials_enabled)?;
	assert!(runtime.set_durable_work_observer(platform.clone()), "a new host installs its durable work observer once");
	assert!(runtime.set_device_pairing_observer(platform.clone()), "a new host installs its device pairing observer once");
	assert!(runtime.set_core_db(database.clone()), "a new host installs its core database once");
	assert!(runtime.set_installation_provider(platform.clone()), "a new host installs its installation provider once");
	assert!(runtime.set_encrypted_storage(platform), "a new host installs its encrypted storage once");
	runtime.start_core_services();
	if let Some(secret) = config.device_encryption_key {
		runtime.adopt_device_encryption_key(secret).await.map_err(|error| {
			NativeRuntimeConfigError::DeviceEncryptionKeyAdoption { reason: error.reason }
		})?;
	}
	if let Some(secret) = config.local_session_secret {
		runtime.activate_local_session_with_identity(RootEntropy::new(secret), config.local_session_lite_username)
			.await.map_err(|error| NativeRuntimeConfigError::LocalSessionActivation { reason: error.reason })?;
	}
	let runtime = Arc::new(SigningHostRuntime { host: HostBinding::new(runtime, setup, Some(host_sink)) });
	let storage = Arc::new(HostStorage::new(
		Arc::downgrade(&runtime.host.runtime),
		pocket,
		config.database_directory,
		runtime.host.spawner.clone(),
	));
	Ok(PersistentHost { runtime, storage })
}

/// A refused pairing call on the signing host's responder side.
///
/// The two variants differ in what the host still owes the peer, which is why
/// they are told apart here rather than by reading `reason`.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum NativePairingError {
	/// The deeplink carries no pairing proposal.
	///
	/// Purely local: nothing was announced, no renewal target was tracked and
	/// no peer is waiting, so there is nothing to undo and nobody to notify.
	#[error("{reason}")]
	UndecodableDeeplink {
		/// Human-readable rejection reason.
		reason: String,
	},
	/// The core refused a call it had already decoded the peer for.
	///
	/// A peer that was announced is still waiting on a
	/// [`SigningHostRuntime::notify_pairing_failed`], and a renewal
	/// target tracked for it is still tracked.
	#[error("{reason}")]
	Rejected {
		/// Human-readable rejection reason.
		reason: String,
	},
}

impl From<v01::GenericError> for NativePairingError {
	fn from(error: v01::GenericError) -> Self {
		Self::Rejected { reason: error.reason }
	}
}

/// Handle to a pairing this host has told the peer it is working on, taken
/// back by [`SigningHostRuntime::notify_pairing_failed`].
///
/// Opaque on purpose. The value carries the responder statement secret the
/// first notice was signed with, so that the second is signed by the same
/// account even if this host's signer rotates in between. Exposing it as a
/// record would put that secret on the FFI surface for no caller that needs
/// to read it.
///
/// Nothing consumes the handle, so it holds that secret for as long as the
/// host keeps a reference: release it once the pairing settles, on the
/// succeeding path as well as the failing one.
#[derive(uniffi::Object)]
pub struct NativeAnnouncedPairing {
	inner: AnnouncedPairing,
}

#[uniffi::export]
impl SigningHostRuntime {
	/// Open a funding session on the host's own behalf, as the Balance
	/// card does, and show the overlay. Answers the session id, or `None`
	/// when the user dismissed it.
	pub async fn open_funding(
		&self,
		direction: v01::FundingDirection,
		amount: Option<u128>,
	) -> Result<Option<String>, HostRejection> {
		Ok(self.host.runtime.open_funding(direction, amount).await?)
	}

	/// Funding session `intent` as the core holds it in full; see
	/// [`crate::HostRuntime::funding_session`].
	pub fn funding_session(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding::FundingSession> {
		self.host.runtime.funding_session(&intent)
	}

	/// Whether funding session `intent` is still open, so its overlay can be
	/// shown again. `false` once it ended, even while the core still pushes
	/// it until acknowledged, and for a session it does not hold in full.
	pub fn funding_session_open(&self, intent: String) -> bool {
		self.host.runtime
			.funding_session(&intent)
			.is_some_and(|session| !session.is_terminal())
	}

	/// Funding session `intent`'s progress now, while the core holds it in
	/// full.
	pub fn funding_progress(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding::FundingProgress> {
		self.host.runtime.funding_progress(&intent)
	}

	/// What funding session `intent`'s overlay offers, while it is up.
	pub fn funding_options(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding_providers::FundingOptions> {
		self.host.runtime.funding_options(&intent)
	}

	/// Why `amount` (balance units) cannot go ahead in funding session
	/// `intent`, if it cannot: more than `spendable` on a withdrawal, then
	/// what every provider's refusal of this same amount said, then the
	/// amount limits the session's options show.
	pub fn funding_amount_issue(
		&self,
		intent: String,
		amount: u128,
		spendable: Option<u128>,
	) -> Option<crate::platform::FundingAmountIssue> {
		self.host.runtime.funding_amount_issue(&intent, amount, spendable)
	}

	/// Show the screen funding session `intent`'s provider asked for, after
	/// `provider_frame_requested`. Answers whether one was waiting.
	pub fn open_provider_frame(&self, intent: String) -> bool {
		self.host.runtime.open_provider_frame(&intent)
	}

	/// Whether funding session `intent`'s provider waits for its screen to be
	/// opened, so the host can show the notice again after redrawing.
	pub fn funding_frame_waiting(&self, intent: String) -> bool {
		self.host.runtime.funding_frame_waiting(&intent)
	}

	/// Funding session `intent`'s latest quote list, while its overlay is up.
	pub fn funding_quotes(&self, intent: String) -> Option<crate::platform::FundingQuoteList> {
		self.host.runtime.funding_quotes(&intent)
	}

	/// The funding sessions the host has heard of that the core holds in
	/// full, with their progress now, newest opened first.
	pub fn funding_entries(&self) -> Vec<crate::host_logic::funding::FundingBookEntry> {
		self.host.runtime.funding_entries()
	}

	/// Offer the funding providers the remote configuration names; see
	/// [`crate::HostRuntime::set_funding_provider_config`].
	pub fn set_funding_provider_config(&self, published_names: Vec<String>) {
		self.host.runtime.set_funding_provider_config(published_names);
	}

	/// Every ended funding session, as summaries newest first. The host
	/// reads it whenever it shows history.
	pub fn funding_history(&self) -> Vec<crate::host_logic::funding::FundingSessionSummary> {
		self.host.runtime.funding_history()
	}

	/// Ended funding session `intent`'s summary, held in full or compacted,
	/// including a cancel that moved no money, which `funding_history`
	/// leaves out.
	pub fn funding_summary(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding::FundingSessionSummary> {
		self.host.runtime.funding_summary(&intent)
	}

	/// Record that the host told the user how ended session `intent` went;
	/// until then it is handed over again on each resume.
	pub async fn acknowledge_funding_session(&self, intent: String) -> Result<bool, HostRejection> {
		Ok(self.host.runtime.acknowledge_funding_session(&intent).await?)
	}

	/// Cancel funding session `intent` at the user's request, whatever it
	/// went through so far, and say what that did. While its overlay is up
	/// the core drops `present_funding`, which the host answers by taking the
	/// overlay down, and the session is gone (`Cancelled`). Once started, it ends
	/// when no provider serves it; otherwise the provider is asked
	/// (`Requested`), and before money moved a second cancel ends it. After
	/// money moved the provider may answer with an offer, read from the
	/// session's `cancel` and answered with `confirm_funding_cancel`.
	/// `TooLate` asks the host to tell the user the balance was already
	/// credited; an ended session answers `Refused`.
	pub async fn cancel_funding(
		&self,
		intent: String,
	) -> Result<crate::host_logic::funding::CancelOutcome, HostRejection> {
		Ok(self.host.runtime.cancel_funding(&intent).await?)
	}

	/// Answer the provider's cancel offer on funding session `intent`, which
	/// the host showed from the session's `cancel`: accept it on `terms`, the
	/// fee and refund shown, or decline it with `None`.
	pub async fn confirm_funding_cancel(
		&self,
		intent: String,
		terms: Option<crate::host_logic::funding::CancelTerms>,
	) -> Result<crate::host_logic::funding::CancelConfirmation, HostRejection> {
		Ok(self.host.runtime.confirm_funding_cancel(&intent, terms).await?)
	}

	/// Ask every funding provider to price `amount` for session `intent`, on
	/// the rail, asset, network and country the last `select_funding_options`
	/// named; card and bank take the fiat asset `FundingOptions.asset` shows.
	/// Each list is announced through `funding_changed` with `Quotes` and read
	/// with `funding_quotes`, which answers only this request's list. It is
	/// asked for again every minute until the session is handed to a
	/// provider, ends or leaves the overlay, another amount or selection is
	/// asked, or a selection names another route. Asking what the running
	/// request prices keeps it. Returns the request id, `None` while the
	/// selection names no asset or `amount` is zero.
	pub fn get_funding_quote(&self, intent: String, amount: u128) -> Option<u64> {
		self.host.runtime.request_funding_quotes(&intent, amount)
	}

	/// Start session `intent` on the best quote of request `request_id` once
	/// every provider answered it, as `select_funding_provider` would; at
	/// once when it already has. The start is announced with `Session`. A new
	/// `get_funding_quote`, `select_funding_options`,
	/// `cancel_funding_auto_start` or a list with no usable quote disarms it.
	pub fn start_funding_when_quoted(&self, intent: String, request_id: u64) {
		self.host.runtime.start_funding_when_quoted(&intent, request_id);
	}

	/// Disarm `start_funding_when_quoted` for session `intent`, as the user
	/// goes back from its quotes and the session stays open.
	/// `cancel_funding` disarms it too.
	pub fn cancel_funding_auto_start(&self, intent: String) {
		self.host.runtime.cancel_funding_auto_start(&intent);
	}

	/// Whether the host offers any funding provider; announced through
	/// `funding_changed` with `Providers` when it may have changed.
	pub fn funding_available(&self) -> bool {
		self.host.runtime.funding_available()
	}

	/// Report what the user picked so far in session `intent`'s overlay. The
	/// countries and amount limits it leads to are announced through
	/// `funding_changed` with `Options`. A selection naming another rail,
	/// asset, network or country than the active quote request withdraws it:
	/// `funding_quotes` answers `None`, announced with `Quotes`.
	pub fn select_funding_options(
		&self,
		intent: String,
		selection: crate::host_logic::funding_providers::FundingSelection,
	) {
		self.host.runtime.select_funding_options(&intent, selection);
	}

	/// Hand open funding session `intent` to the provider the user chose, by
	/// product id, on the quote it was chosen by.
	pub async fn select_funding_provider(
		&self,
		intent: String,
		provider_id: ProductId,
		quote_id: String,
	) -> Result<bool, HostRejection> {
		Ok(self.host.runtime.select_funding_provider(&intent, &provider_id, &quote_id).await?)
	}

	/// Install the host's contacts adapter, which owns the contact list and
	/// draws the picker.
	///
	/// Set-once, so the picker cannot change hands under a running product.
	/// Answers whether this call installed it. Call it before opening any
	/// product execution; a runtime without one answers `contacts.pick` with
	/// `Unsupported`.
	pub fn set_contacts_callbacks(&self, callbacks: Arc<dyn NativeContactsCallbacks>) -> bool {
		self.host.runtime
			.set_contacts_platform(Arc::new(ContactsCallbackPlatform { contacts: callbacks }))
	}

	/// Install the host's scanner before opening any product execution.
	/// Set-once: answers whether this call installed it.
	pub fn set_scanner_callbacks(&self, callbacks: Arc<dyn NativeScannerCallbacks>) -> bool {
		self.host.runtime
			.set_scanner_platform(Arc::new(ScannerCallbackPlatform { scanner: callbacks }))
	}

	/// Install the host's HTTP client for the stack's descriptor and its
	/// stack status observer, and start refreshing the descriptor in the
	/// background. Reports the current status to `callbacks` first.
	///
	/// Set-once: answers whether this call installed them. A runtime without
	/// them stays on the copy it started from.
	///
	/// The refresh holds `callbacks` until this runtime drops. Hold the
	/// runtime weakly from them: a strong reference keeps it, and its
	/// refresh, running after the host builds a new one.
	pub fn set_stack_callbacks(&self, callbacks: Arc<dyn NativeStackCallbacks>) -> bool {
		self.host.stack_refresh.as_ref().is_some_and(|refresh| {
			refresh.start(Box::new(StackCallbackHost { stack: callbacks }), &self.host.spawner)
		})
	}

	/// Tell the pairing host behind `deeplink` that allowance allocation is
	/// under way, so it leaves its QR screen while the allocation runs.
	///
	/// Answering at all needs this host's own statement-store allowance, so
	/// register the `WalletSso` renewal target first. The peer's own device
	/// statement account is the other target, read with
	/// [`parse_pairing_deeplink`] and tracked before
	/// [`Self::establish_pairing`] runs; the allocation this notice covers is
	/// what that call waits on. The returned handle is owed a
	/// [`Self::notify_pairing_failed`] if the pairing then fails: the peer has
	/// dropped its QR and waits without a deadline of its own. No handle comes
	/// back on [`NativePairingError::UndecodableDeeplink`], which is refused
	/// before anything reaches the peer.
	pub async fn notify_pairing_allowance_allocation(
		&self,
		deeplink: String,
	) -> Result<Arc<NativeAnnouncedPairing>, NativePairingError> {
		reject_undecodable_deeplink(&deeplink)?;
		self.host.runtime
			.notify_pairing_allowance_allocation(&deeplink)
			.await
			.map(|inner| Arc::new(NativeAnnouncedPairing { inner }))
			.map_err(NativePairingError::from)
	}

	/// Tell a pairing host that already dropped its QR why pairing stopped.
	///
	/// Takes the handle from [`Self::notify_pairing_allowance_allocation`], so
	/// the notice is signed by the account that already reached that peer even
	/// if this host's signer has rotated since.
	pub async fn notify_pairing_failed(
		&self,
		announced: Arc<NativeAnnouncedPairing>,
		reason: String,
	) -> Result<(), NativePairingError> {
		self.host.runtime
			.notify_pairing_failed(&announced.inner, reason)
			.await
			.map_err(NativePairingError::from)
	}

	/// Answer a pairing host's handshake deeplink, without serving the session
	/// it opens.
	///
	/// The answer is signed by this host's own SSO statement identity, so the
	/// `WalletSso` renewal target has to be allocated for it to reach the
	/// Statement Store at all. The peer's device statement account is the
	/// other tracked target, since this host allocates the allowance the peer
	/// authors its own session statements under; read it from the deeplink
	/// with [`parse_pairing_deeplink`]. A pairing that fails after that leaves
	/// the peer's target to untrack again, unless the device was already
	/// paired and the target still carries a live pairing. That is what
	/// [`NativePairingError::Rejected`] means here;
	/// [`NativePairingError::UndecodableDeeplink`] never reached the peer and
	/// leaves nothing tracked.
	///
	/// A device that pairs here is reported to
	/// [`HostCallbacks::device_paired`]. Serving the session is
	/// [`Self::resume_pairing`], which the host calls with the peer it
	/// persisted.
	pub async fn establish_pairing(&self, deeplink: String) -> Result<(), NativePairingError> {
		reject_undecodable_deeplink(&deeplink)?;
		self.host.runtime
			.establish_pairing(&deeplink)
			.await
			.map_err(NativePairingError::from)
	}

	/// Serve a paired host's SSO session until it ends.
	///
	/// Runs for the life of the session, so call it off the host's main
	/// thread. Only [`ResponderExit::PeerDisconnected`] authorizes dropping
	/// the stored pairing; after [`ResponderExit::SubscriptionEnded`] or an
	/// error the peer is still paired and the call can be made again.
	pub async fn resume_pairing(
		&self,
		peer: PairedSsoPeer,
	) -> Result<ResponderExit, NativePairingError> {
		self.host.runtime
			.resume_pairing(peer)
			.await
			.map_err(|error| NativePairingError::Rejected { reason: error.to_string() })
	}

	/// Tell a paired host this signing host is ending their SSO session.
	///
	/// Submits the disconnect notice and nothing else. The local side is the
	/// caller's: cancel that peer's [`Self::resume_pairing`] task, which
	/// otherwise keeps answering a host this one no longer considers paired,
	/// and untrack its device statement account, which otherwise keeps being
	/// renewed every period. Dropping the stored pairing alone leaves both
	/// running.
	pub async fn disconnect_paired_host(
		&self,
		peer: PairedSsoPeer,
	) -> Result<(), NativePairingError> {
		self.host.runtime
			.disconnect_paired_host(peer)
			.await
			.map_err(NativePairingError::from)
	}


	/// Record the accounts a renewal pass should keep allowed. The ledger
	/// persists, so this only has to be called when the set changes, not on
	/// every launch. Renewal has nothing to do until at least one target is
	/// tracked.
	pub async fn track_statement_renewal_targets(
		&self,
		targets: Vec<crate::runtime::StatementRenewalTarget>,
	) -> Result<(), HostRejection> {
		self.host.runtime.track_statement_renewal_targets(targets).await
			.map_err(HostRejection::from)
	}

	/// Every account the ledger tracks, in the order it was tracked.
	///
	/// Needs no active session. Slots per period are finite, so a host that
	/// tracked a wrong or stale account can see it here and drop it with
	/// [`Self::untrack_statement_renewal_account`].
	pub async fn statement_renewal_targets(
		&self,
	) -> Result<Vec<crate::runtime::TrackedStatementRenewalTarget>, HostRejection> {
		self.host.runtime.statement_renewal_targets().await
			.map_err(HostRejection::from)
	}

	/// Root public key the active identity records its fixed entries under.
	///
	/// Needs an active session, and fails with `Disconnected` without one.
	/// An entry from [`Self::statement_renewal_targets`] whose owner is this
	/// key, or which has no owner at all, is one a pass will renew; any other
	/// is one a pass will prune.
	pub fn statement_renewal_owner_key(&self) -> Result<Bytes32, HostRejection> {
		self.host.runtime.statement_renewal_owner_key().map_err(HostRejection::from)
	}

	/// Read this device's X25519 encryption secret, the key behind
	/// `SessionUiInfo.deviceEncPublicKey` that the host's own chat and device
	/// sync encrypt with.
	pub async fn device_encryption_key(&self) -> Result<Bytes32, HostRejection> {
		Ok(self.host.runtime.device_encryption_key().await?)
	}

	/// Stop renewing one fixed statement account, returning whether the ledger
	/// held it.
	///
	/// Scoped to the active identity, so it never removes an entry another
	/// identity promised. Needs an active session to resolve that identity.
	pub async fn untrack_statement_renewal_account(
		&self,
		account_id: Bytes32,
	) -> Result<bool, HostRejection> {
		self.host.runtime.untrack_statement_renewal_account(&account_id).await
			.map_err(HostRejection::from)
	}

	/// Run one renewal pass now and report what each tracked target got.
	///
	/// This is the entry point for hosts whose process cannot stay alive
	/// between periods: drive it from WorkManager or BGTaskScheduler rather
	/// than [`Self::start_statement_allowance_renewal`]. It submits extrinsics
	/// and resolves after they are included.
	///
	/// Needs an active session, which is the whole difficulty of the scheduled
	/// case: an OS-woken cold start has none until the host restores one, and
	/// the pass then fails with the bare reason `Disconnected`. Restore the
	/// session before calling, and treat that reason as "not ready" rather than
	/// as a renewal failure. [`Self::start_statement_allowance_renewal`] does
	/// not need this care; its loop skips a tick with no session and retries.
	pub async fn renew_statement_allowances(
		&self,
	) -> Result<crate::statement_allowance::renewal::StatementRenewalReport, HostRejection> {
		self.host.runtime.renew_statement_allowances().await
			.map_err(HostRejection::from)
	}

	/// Start the in-process renewal loop, for hosts that stay resident. Mobile
	/// hosts should schedule [`Self::renew_statement_allowances`] instead,
	/// because a suspended process stops ticking. Idempotent; the loop ends
	/// when this runtime is dropped.
	pub fn start_statement_allowance_renewal(&self) {
		self.host.runtime.start_statement_allowance_renewal();
	}

	/// The in-process loop's own cadence: at most an hour, tightening to land
	/// just after the next period boundary.
	///
	/// The hourly cap is a retry rhythm, not a statement about when work is
	/// due. An allowance stays usable for `Resources.StmtStoreGraceWindow` past
	/// its boundary, 48 hours on `paseo-next-v2`, so a host scheduling one OS
	/// wake-up per period has ample slack and should treat any value under an
	/// hour as the boundary approaching, rather than requesting a wake every
	/// hour for a pass that will almost always report `AlreadyAllocated`.
	pub fn next_statement_renewal_delay(&self) -> std::time::Duration {
		self.host.runtime.next_statement_renewal_delay()
	}

	/// The most recent pass the in-process renewal loop ran.
	///
	/// `None` until a pass has run, which is "not yet" rather than healthy.
	/// [`Self::start_statement_allowance_renewal`] has no return value, so a host
	/// driving the loop reads its result here: `slots_exhausted` on the last pass
	/// means a period filled up and an allowance went unrenewed, which is the one
	/// outcome retrying cannot fix and a person may need telling about.
	pub fn last_statement_renewal_report(
		&self,
	) -> Option<crate::statement_allowance::renewal::StatementRenewalReport> {
		self.host.runtime.last_statement_renewal_report()
	}

	/// Reports the core database's SQLite version, schema version and file
	/// path.
	pub async fn core_database_status(
		&self,
	) -> Result<crate::store::DbStatus, NativeCoreDatabaseError> {
		self.host.runtime.core_database_status().await.map_err(Into::into)
	}

	/// Observes public profile metadata until resolution completes or fails.
	///
	/// Options control forced lookups and stale stored values. Failures follow any
	/// emitted value. Cancelling the subscription aborts resolution.
	pub fn observe_public_profile(
		&self,
		username: String,
		options: PublicProfileResolutionOptions,
		observer: Arc<dyn NativePublicProfileObserver>,
	) -> Arc<BackgroundTask> {
		let mut stream = self.host.runtime.observe_public_profile(&username, options);
		self.host.spawner.spawn_observation(async move {
			while let Some(item) = stream.next().await {
				match item {
					Ok(profile) => observer.on_profile(profile),
					Err(error) => return observer.on_error(error),
				}
			}
			observer.on_complete();
		})
	}

	/// The image `reference` names, read from Bulletin over the core's own connection and
	/// checked against its CID and the image policy. Dropping the future stops the load.
	pub async fn load_image(&self, reference: ImageReference) -> Result<LoadedImage, ImageError> {
		self.host.runtime.load_image(reference).await
	}

	/// Keeps `text` on the device as a material and returns its ID, for
	/// resolutions started afterwards to draw without Bulletin. Keep before
	/// anything resolves the material: a resolution that is already waiting on
	/// Bulletin for it keeps waiting, and does not get the kept text. Refused
	/// with its reason when the core cannot read it, and as unsupported when the
	/// host draws no materials or before the core services start over a core
	/// database.
	pub async fn keep_material(&self, text: Vec<u8>) -> Result<Bytes32, NativeKeepMaterialError> {
		Ok(self.host.runtime.keep_material(text).await?)
	}

	/// Follow the resolved materials of `tree` in `context`, a saved face or a preview:
	/// `observer` gets it now and after each change, until cancelled. A node
	/// that falls back is logged. Unless `float_filterable`, the shaders filter
	/// 32-bit float images themselves.
	pub fn resolve_materials(
		&self,
		tree: truapi::latest::RendererNode,
		context: truapi::latest::RenderContext,
		float_filterable: bool,
		observer: Box<dyn NativeMaterialsObserver>,
	) -> Arc<NativeMaterialsResolution> {
		let failures = Box::new(|_| {});
		let resolution = self.host.runtime.resolve_materials(
			&tree, &context, material_language(), float_filterable, failures,
		);
		resolve_materials(resolution, observer.into(), &self.host.spawner)
	}

	/// Decides durable transactions from the chain until none is live, then
	/// returns. Await it from the background task
	/// [`HostCallbacks::durable_work_changed`] asks for; an error means
	/// recovery stopped early and the task should be retried. Dropping the
	/// future stops it.
	pub async fn run_durable_recovery(&self) -> Result<(), RecoveryError> {
		self.host.runtime.run_durable_recovery().await
	}

	/// Bind externally owned SSO transport to its current wallet activation.
	pub fn open_sso_service(
		&self,
		own_statement_account_id: Bytes32,
		own_encryption_public_key: Bytes32,
	) -> Result<Arc<SsoAccountHolderService>, HostRejection> {
		self.host.runtime
			.open_sso_service(own_statement_account_id, own_encryption_public_key)
			.map(Arc::new)
			.map_err(|error| HostRejection::Rejected { reason: error.to_string() })
	}

	/// Build the SCALE-encoded `Disconnected` message a wallet posts over a
	/// session it is ending. Each call carries a fresh opaque message id,
	/// like every outgoing SSO message; receivers detect disconnect by
	/// message variant, not id. Posting and record cleanup stay with the
	/// wallet.
	pub fn prepare_disconnect_request(&self) -> Vec<u8> {
		RemoteMessage {
			message_id: sso_message_id(),
			data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
		}
		.encode()
	}

	/// Notify the shared chain adapter of one JSON-RPC response.
	pub fn notify_chain_response(&self, connection_id: u32, json: String) {
		self.host.events.notify_chain_response(connection_id, json);
	}

	/// Notify the shared chain adapter that a connection closed.
	pub fn notify_chain_closed(&self, connection_id: u32) {
		self.host.events.notify_chain_closed(connection_id);
	}

	/// Open an execution with host callbacks scoped to this product.
	///
	/// Validates the identity before sharing this host's authority and persistent services.
	pub fn open_product_execution(
		&self,
		callbacks: Arc<dyn HostCallbacks>,
		chat_callbacks: Option<Arc<dyn NativeChatCallbacks>>,
		game_callbacks: Option<Arc<dyn NativeGameCallbacks>>,
		execution_config: ProductContext,
		storage: Arc<HostStorage>,
	) -> Result<Arc<ProductExecution>, NativeRuntimeConfigError> {
		if !storage.belongs_to(self.host.runtime.as_ref()) {
			return Err(NativeRuntimeConfigError::Invalid {
				reason: "storage belongs to another host runtime".to_string(),
			});
		}
		let product = execution_config;
		let events = Arc::new(EventBus::default());
		let platform = Arc::new(CallbackPlatform {
			callbacks, events: events.clone(), storage_events: self.host.events.clone(),
		});
		let mut adapters = self.host.runtime.connection_adapters();
		adapters.platform = platform.clone();
		adapters.permission_status = Some(platform.clone());
		adapters.expanded_card = Some(platform);
		adapters.chat_platform = chat_callbacks.map(|chat| {
			Arc::new(ChatCallbackPlatform { chat, events: events.clone() }) as Arc<dyn crate::platform::ChatPlatform>
		});
		adapters.game_platform = game_callbacks.map(|game| {
			Arc::new(GameCallbackPlatform { game }) as Arc<dyn crate::platform::GamePlatform>
		});
		adapters.pocket_platform = Some(Arc::new(storage.pocket().clone()));
		let decorator = PocketRendererObserver::new(storage.pocket().clone(), self.host.spawner.clone());
		let execution = ProductExecution::new(
			self.host.runtime.clone(), product, adapters, events, self.host.events.clone(), self.host.spawner.clone(), Some(decorator),
		)?;
		self.host.register_execution(&execution);
		Ok(execution)
	}
}

#[cfg(test)]
mod tests;

/// Read what a pairing deeplink offers: the peer it advertises, and how that
/// peer describes itself.
///
/// A host needs the peer's `statement_account_id` before it answers: the
/// peer's device statement account has to be a tracked renewal target by the
/// time the session opens, or the peer has no allowance to author its own
/// session statements under. It is also what a failed pairing untracks again,
/// unless the device was already paired. Neither the notice, the answer, nor
/// [`HostCallbacks::device_paired`] yields it in time for that, so the host
/// reads it here first.
///
/// The core prompts for nothing here, so the pairing prompt is the host's, and
/// [`crate::PairingProposalMetadata`] is what it names the peer by. It arrives
/// sanitized for rendering but unverified: nothing signs it, so it says what
/// the peer calls itself and not who it is.
///
/// Pure and stateless, and the same decoder the responder itself runs, so a
/// deeplink this rejects is one no pairing call would have accepted either.
#[uniffi::export]
pub fn parse_pairing_deeplink(deeplink: String) -> Result<PairingProposal, NativePairingError> {
	PairingProposal::from_deeplink(&deeplink)
		.map_err(|error| NativePairingError::UndecodableDeeplink { reason: error.to_string() })
}

/// Refuse a deeplink the core's decoder would refuse anyway, so the caller
/// hears [`NativePairingError::UndecodableDeeplink`] rather than the
/// [`NativePairingError::Rejected`] every later failure shares.
fn reject_undecodable_deeplink(deeplink: &str) -> Result<(), NativePairingError> {
	PairingProposal::from_deeplink(deeplink)
		.map(|_| ())
		.map_err(|error| NativePairingError::UndecodableDeeplink { reason: error.to_string() })
}
