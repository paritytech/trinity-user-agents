//! Paired session lifecycle and typed outbound SSO transport.

mod channel;
mod pairing;
mod rotation;
#[cfg(test)]
mod tests;

use super::{
	HostSession,
	auth_state::AuthStateMachine,
	authority::{AuthoritySession, authority_session},
	connected_session_ui_info, device_enc_public_key,
	host_grants::GrantBarrier,
	identity::{lookup_session_identity, lookup_session_identity_for_restore},
	services::{DotnsReads, RuntimeServices},
	sso_remote::{SSO_PEER_DISCONNECT_REASON, SessionDisconnects, SsoSessionKey},
	statement_store_rpc::StatementStoreRpc,
	vrf,
};
use crate::{
	BackgroundTask, Spawner,
	chain_runtime::ChainRuntime,
	host_logic::{
		session::{SessionInfo, SessionState, SsoSessionInfo, encode_persisted_session},
		session_store::SessionStoreChangeNotifier,
		session_times::{SessionTimes, StoredSessionTimes},
	},
	logging::CoreEvent,
	markers,
	platform::{CoreStorageKey, PairingHostConfig, Platform, ProductContext, SessionUiInfo},
	session_usernames::SessionUsernames,
	time::{RealTimer, Timer},
	unix_time::current_unix_secs,
};
use channel::SsoDisconnectMonitor;
use futures::{
	StreamExt,
	channel::oneshot,
	future::{Either, select},
};
use pairing::{SsoPairingFlow, SsoPairingOutcome};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tracing::{instrument, warn};
use truapi::{
	CallError, latest as api,
	latest::{HostRequestLoginError, HostRequestLoginResponse},
};

/// The session to install from a stored or host-supplied `session` while
/// `selected` is selected: `selected` itself when it is the same session and
/// has a username or `session` has none, so installing a blob again does not
/// undo a username lookup, and `session` otherwise, so usernames another
/// origin stored are shown while this core's own lookup has not answered. Its
/// usernames are looked up once it is installed.
fn session_to_install(session: SessionInfo, selected: Option<SessionInfo>) -> SessionInfo {
	match selected {
		Some(selected)
			if selected.is_same_session(&session) &&
				(selected.has_username() || !session.has_username()) =>
		{
			selected
		},
		_ => session,
	}
}

/// Keeps grants for the paired session and hears when that session changes.
#[async_trait::async_trait]
pub trait PairedSessionOwner: Send + Sync {
	/// Hold back the owner's durable writes across a session change.
	async fn write_barrier(&self) -> GrantBarrier;

	/// `previous` is no longer selected: `revoked` when it was cleared, not replaced.
	///
	/// Runs while session selection is locked, so it must not call back into the service.
	fn session_ended(&self, previous: Option<&SessionInfo>, revoked: bool);

	/// Drop grants loaded before a pending revocation; whether one is pending.
	fn begin_cleanup(&self, barrier: &GrantBarrier) -> bool;

	/// Finish pending durable revocation; failures stay pending.
	async fn finish_cleanup(&self, barrier: &GrantBarrier) -> Result<(), String>;

	/// Reconcile kept grants with `next` before it is published.
	async fn prepare_session(
		&self,
		barrier: &GrantBarrier,
		previous: Option<&SessionInfo>,
		next: &SessionInfo,
	);
}

struct LoginInFlight {
	waiters: Vec<oneshot::Sender<Result<(), String>>>,
}

struct LoginInFlightOwner<'a> {
	host: &'a SsoRequestService,
	active: bool,
}

impl<'a> LoginInFlightOwner<'a> {
	fn new(host: &'a SsoRequestService) -> Self {
		Self { host, active: true }
	}

	fn finish(&mut self, result: Result<(), String>) {
		if self.active {
			self.active = false;
			self.host.finish_login_in_flight(result);
		}
	}
}

impl Drop for LoginInFlightOwner<'_> {
	fn drop(&mut self) {
		if self.active {
			self.host.finish_login_in_flight(Err("login request aborted".to_string()));
		}
	}
}

#[derive(Default)]
struct Selection {
	login_generation: u64,
	session_epoch: u64,
	external_session_active: bool,
	pending_auth_deletion: bool,
}

impl Selection {
	fn advance_epoch(&mut self) -> u64 {
		self.session_epoch = self.session_epoch.checked_add(1).expect("session epoch exhausted");
		self.session_epoch
	}
}

#[derive(derive_more::Display)]
enum StoredSessionActivationError {
	#[display("stored auth session is absent")]
	Missing,
	#[display("invalid stored auth session: {_0}")]
	Invalid(String),
	#[display("stored auth session expired")]
	Expired,
	#[display("failed to read stored auth session: {_0}")]
	Read(String),
	#[display("stored auth session changed during activation")]
	Changed,
}

#[derive(Default)]
struct SessionStoreSync {
	// Storage clears can notify this subscription; avoid repeating a failing clear.
	cleared_after_read_error: bool,
}

impl SessionStoreSync {
	async fn reconcile(&mut self, service: &SsoRequestService) {
		self.cleared_after_read_error = matches!(
			service.reconcile_stored_session(!self.cleared_after_read_error, true).await,
			Err(StoredSessionActivationError::Read(_))
		);
	}
}

/// Canonical paired session selection, cleanup and request transport.
pub struct SsoRequestService {
	platform: Arc<dyn Platform>,
	host_config: PairingHostConfig,
	chain: ChainRuntime,
	/// dotNS reads shared with the rest of this host, so username lookups that
	/// overlap read once.
	dotns_reads: DotnsReads,
	session_state: Arc<SessionState>,
	session_store_changes: Arc<SessionStoreChangeNotifier>,
	auth_state: AuthStateMachine,
	statement_store: StatementStoreRpc,
	session_disconnects: Arc<SessionDisconnects>,
	newest_request: Mutex<Option<String>>,
	disconnect_monitor: Mutex<Option<SsoDisconnectMonitor>>,
	login_in_flight: Mutex<Option<LoginInFlight>>,
	selection: Mutex<Selection>,
	owner: Arc<dyn PairedSessionOwner>,
	/// Records the wallet of the first session this service installs as the
	/// owner of unscoped product storage values
	/// ([`CoreStorageKey::UnscopedProductStorageOwner`]).
	services: Arc<RuntimeServices>,
	session_store_activation: futures::lock::Mutex<()>,
	/// The username lookup of the session last restored from the slot or
	/// passed in by the host; a login starts none. Replacing it, or dropping
	/// the service, stops it, and a lookup stopped while it waits on dotNS
	/// writes nothing.
	username_lookup: Mutex<Option<BackgroundTask>>,
	/// Held while this instance changes the session's keys.
	rotation: futures::lock::Mutex<()>,
	/// Keys the signing host disconnected while a change of them was pending.
	disconnected_during_rotation: Mutex<Option<SsoSessionKey>>,
	/// Session whose key change the signing host refused, asked again only
	/// at the next restore rather than at every periodic check.
	refused_rotation: Mutex<Option<SsoSessionKey>>,
	#[cfg(test)]
	external_session_activation_pause: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
	#[cfg(test)]
	session_store_change_ticks: AtomicUsize,
	weak_self: Weak<SsoRequestService>,
	spawner: Spawner,
}

impl SsoRequestService {
	/// Looks up the usernames of `installed`, a session installed without
	/// waiting for them, and puts what it finds in the session while it is
	/// still selected, and in the `AuthSession` slot while that still holds
	/// `stored`, the blob `installed` came from. A failed lookup changes
	/// nothing, so a device that was offline keeps the stored usernames.
	fn look_up_usernames_in_background(&self, installed: SessionInfo, stored: Option<Vec<u8>>) {
		let task = self.spawner.create_task(self.look_up_usernames(installed, stored));
		*self.username_lookup.lock().expect("username lookup mutex poisoned") = Some(task);
	}

	/// The lookup [`Self::look_up_usernames_in_background`] runs. Until dotNS
	/// answers it holds the service only by a weak reference, so it does not
	/// keep the service alive.
	fn look_up_usernames(
		&self,
		installed: SessionInfo,
		stored: Option<Vec<u8>>,
	) -> impl Future<Output = ()> + Send + 'static {
		let (reads, chain) = (self.dotns_reads.clone(), self.chain.clone());
		let asset_hub = self.host_config.stack.chains().asset_hub;
		let service = self.weak_self.clone();
		let epoch = self.session_epoch();
		async move {
			let Ok(identity) =
				lookup_session_identity_for_restore(&reads, &chain, asset_hub, &installed).await
			else {
				return;
			};
			if let Some(service) = service.upgrade() {
				let (lite_username, full_username) =
					identity.map(|identity| identity.into_usernames()).unwrap_or_default();
				let named = SessionInfo { lite_username, full_username, ..installed.clone() };
				service.name_session(&installed, named, stored, epoch).await;
			}
		}
	}

	/// Puts `named`, which is `installed` with the usernames a lookup found,
	/// in its place while `installed` is still selected in the same activation.
	/// While `named` is selected, whether this call or another lookup put it
	/// there, it is stored in the `AuthSession` slot if that still holds `stored`.
	///
	/// It waits for an activation in progress. An activation reads the slot
	/// twice and rejects with `Changed` on a change between the two reads, and
	/// nothing tells the core of a write it made itself, so that activation
	/// would fail with nothing to retry it.
	async fn name_session(
		&self,
		installed: &SessionInfo,
		named: SessionInfo,
		stored: Option<Vec<u8>>,
		epoch: u64,
	) {
		let _activation = self.session_store_activation.lock().await;
		let barrier = self.owner.write_barrier().await;
		self.drain_session_deletions(&barrier).await;
		let renamed = {
			let selection = self.selection.lock().expect("session selection mutex poisoned");
			if selection.session_epoch != epoch {
				return;
			}
			self.session_state.replace_session_if_current(installed, named.clone())
		};
		if renamed && named != *installed {
			self.auth_state.connected(&Self::session_ui_info(&named));
		}
		let selected = renamed || self.session_state.current().as_ref() == Some(&named);
		if let Some(stored) = stored.filter(|_| selected) {
			self.store_named_session(&stored, &named).await;
		}
		self.drain_session_deletions(&barrier).await;
	}

	/// Rewrites the `AuthSession` slot with `named` while it still holds
	/// `stored`.
	async fn store_named_session(&self, stored: &[u8], named: &SessionInfo) {
		match self.platform.read_core_storage(CoreStorageKey::AuthSession).await {
			Ok(Some(latest)) if latest == stored => {},
			Ok(_) => return,
			Err(error) => {
				warn!(reason = %error.reason, "reading the stored session to name it failed");
				return;
			},
		}
		let blob = encode_persisted_session(named);
		if blob == stored {
			return;
		}
		if let Err(error) =
			self.platform.write_core_storage(CoreStorageKey::AuthSession, blob).await
		{
			warn!(reason = %error.reason, "storing the session's usernames failed");
		}
	}

	/// Select paired sessions in `session_state` for `owner`, which keeps their grants.
	pub fn new(
		services: Arc<RuntimeServices>,
		host_config: PairingHostConfig,
		session_state: Arc<SessionState>,
		owner: Arc<dyn PairedSessionOwner>,
	) -> Arc<Self> {
		let platform = services.platform.clone();
		let auth_state = AuthStateMachine::new(platform.clone());
		Arc::new_cyclic(|weak_self| Self {
			platform,
			host_config,
			chain: services.chain.clone(),
			dotns_reads: services.dotns_reads.clone(),
			session_state,
			session_store_changes: SessionStoreChangeNotifier::new(),
			auth_state,
			statement_store: services.statement_store.clone(),
			session_disconnects: Arc::new(SessionDisconnects::default()),
			newest_request: Mutex::new(None),
			disconnect_monitor: Mutex::new(None),
			login_in_flight: Mutex::new(None),
			selection: Mutex::new(Selection::default()),
			owner,
			services: services.clone(),
			session_store_activation: futures::lock::Mutex::new(()),
			username_lookup: Mutex::new(None),
			rotation: futures::lock::Mutex::new(()),
			disconnected_during_rotation: Mutex::new(None),
			refused_rotation: Mutex::new(None),
			#[cfg(test)]
			external_session_activation_pause: Mutex::new(None),
			#[cfg(test)]
			session_store_change_ticks: AtomicUsize::new(0),
			weak_self: weak_self.clone(),
			spawner: services.spawner.clone(),
		})
	}

	/// Invalidate stale work and request a persisted-session reread.
	pub fn notify_session_store_changed(&self) {
		self.advance_session_lifecycle();
		self.session_store_changes.notify();
	}

	fn advance_session_lifecycle(&self) -> u64 {
		let mut selection = self.selection.lock().expect("session selection mutex poisoned");
		selection.external_session_active = false;
		selection.advance_epoch()
	}

	fn session_epoch(&self) -> u64 {
		self.selection.lock().expect("session selection mutex poisoned").session_epoch
	}

	/// `message_id` of the request the session's request channel carries.
	#[cfg(test)]
	pub fn newest_request_for_tests(&self) -> Option<String> {
		self.newest_request.lock().expect("newest request mutex poisoned").clone()
	}

	/// Change notifications the sync task has finished reconciling.
	#[cfg(test)]
	pub fn session_store_change_ticks_for_tests(&self) -> usize {
		self.session_store_change_ticks.load(Ordering::SeqCst)
	}

	/// Pause replacement before the guarded installation for race tests.
	#[cfg(test)]
	pub fn pause_external_session_activation_for_tests(
		&self,
	) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
		let (entered_tx, entered_rx) = oneshot::channel();
		let (resume_tx, resume_rx) = oneshot::channel();
		*self
			.external_session_activation_pause
			.lock()
			.expect("external activation pause mutex poisoned") = Some((entered_tx, resume_rx));
		(entered_rx, resume_tx)
	}

	#[cfg(test)]
	async fn wait_at_external_session_activation_pause(&self) {
		let pause = self
			.external_session_activation_pause
			.lock()
			.expect("external activation pause mutex poisoned")
			.take();
		if let Some((entered, resume)) = pause {
			let _ = entered.send(());
			let _ = resume.await;
		}
	}

	/// Selected remote account identity.
	pub fn current_session(&self) -> Option<AuthoritySession> {
		self.session_state.current().as_ref().map(authority_session)
	}

	/// This device's X25519 encryption secret: the key its pairing proposal
	/// advertised, which the wallet registered. `None` before pairing.
	pub fn device_encryption_secret(&self) -> Option<[u8; 32]> {
		pairing_encryption_secret(&self.session_state.current()?)
	}

	/// `AuthState::Connected` projection of a paired `session`, naming this
	/// device by the key its pairing proposal advertised.
	pub fn session_ui_info(session: &SessionInfo) -> SessionUiInfo {
		connected_session_ui_info(
			session,
			pairing_encryption_secret(session).map(device_enc_public_key),
		)
	}

	/// Start the disconnect monitor when a session is already active.
	#[cfg(test)]
	pub fn start_remote_monitor_for_current_session(&self) {
		if let Some(session) = self.session_state.current() {
			channel::start_disconnect_monitor(self, &session);
		}
	}

	/// Install an external canonical session without copying it into storage.
	pub async fn activate_external_session(&self, blob: &[u8]) -> Result<(), String> {
		let installed = self.install_external_session(blob).await;
		self.auth_state.announce_current();
		installed
	}

	async fn install_external_session(&self, blob: &[u8]) -> Result<(), String> {
		let _activation = self.session_store_activation.lock().await;
		let session = crate::host_logic::session::decode_persisted_session(blob)?;
		let session = session_to_install(session, self.session_state.current());
		self.invalidate_login_attempts();
		let activation_epoch = self.advance_session_lifecycle();
		#[cfg(test)]
		self.wait_at_external_session_activation_pause().await;
		let installed = self
			.set_connected_session_if_current(session.clone(), activation_epoch, true)
			.await;
		if installed {
			self.look_up_usernames_in_background(session, None);
		}
		Ok(())
	}

	/// Restore the persisted session and report the resulting connection state.
	pub async fn activate_stored_session(&self) -> Result<(), String> {
		let restored = self
			.reconcile_stored_session(true, false)
			.await
			.map_err(|error| error.to_string());
		self.session_state.mark_restored().await;
		self.auth_state.announce_current();
		restored
	}

	async fn reconcile_stored_session(
		&self,
		clear_after_read_error: bool,
		preserve_external_session: bool,
	) -> Result<(), StoredSessionActivationError> {
		let _activation = self.session_store_activation.lock().await;
		if preserve_external_session &&
			self.selection
				.lock()
				.expect("session selection mutex poisoned")
				.external_session_active
		{
			return Ok(());
		}
		let (activation_epoch, read) = {
			let barrier = self.owner.write_barrier().await;
			self.drain_session_deletions(&barrier).await;
			let epoch = self.advance_session_lifecycle();
			let read = self.platform.read_core_storage(CoreStorageKey::AuthSession).await;
			(epoch, read)
		};
		let blob = match read {
			Ok(Some(blob)) => blob,
			Ok(None) => {
				self.clear_disconnected_session(false, Some(activation_epoch)).await;
				self.session_state.confirm_signed_out();
				return Err(StoredSessionActivationError::Missing);
			},
			Err(error) => {
				self.clear_disconnected_session(clear_after_read_error, Some(activation_epoch))
					.await;
				return Err(StoredSessionActivationError::Read(error.reason));
			},
		};
		let session = match crate::host_logic::session::decode_persisted_session(&blob) {
			Ok(session) => session,
			Err(error) => {
				self.clear_disconnected_session(true, Some(activation_epoch)).await;
				self.session_state.confirm_signed_out();
				return Err(StoredSessionActivationError::Invalid(error));
			},
		};
		let session = session_to_install(session, self.session_state.current());
		let now = current_unix_secs();
		let stored_times = match session.sso.as_ref() {
			Some(sso) => self.read_session_times(sso).await.map(|times| (sso, times)),
			None => None,
		};
		let barrier = self.owner.write_barrier().await;
		self.drain_session_deletions(&barrier).await;
		if self.session_epoch() != activation_epoch {
			return Err(StoredSessionActivationError::Changed);
		}
		let latest = self.platform.read_core_storage(CoreStorageKey::AuthSession).await;
		let error = match latest {
			Ok(latest) if latest.as_deref() == Some(blob.as_slice()) => None,
			// The selected session stored again, as another origin sharing the
			// slot does after its own lookup, or any blob while none is
			// selected, ends nothing: the change notification reconciles it.
			Ok(Some(latest))
				if self.session_state.current().is_none_or(|selected| {
					crate::host_logic::session::decode_persisted_session(&latest)
						.is_ok_and(|latest| latest.is_same_session(&selected))
				}) =>
			{
				return Err(StoredSessionActivationError::Changed);
			},
			Ok(_) => Some((false, StoredSessionActivationError::Changed)),
			Err(error) => {
				Some((clear_after_read_error, StoredSessionActivationError::Read(error.reason)))
			},
		};
		if let Some((clear_auth, error)) = error {
			if self.begin_session_clear(clear_auth, Some(activation_epoch), None, None) {
				self.drain_session_deletions(&barrier).await;
			}
			return Err(error);
		}
		match stored_times {
			Some((_, StoredSessionTimes::Current(times))) if times.is_expired(now) => {
				if !self.begin_session_clear(true, Some(activation_epoch), None, Some(&session)) {
					return Err(StoredSessionActivationError::Changed);
				}
				self.drain_session_deletions(&barrier).await;
				CoreEvent::new(markers::SESSION_EXPIRED).emit();
				self.session_state.confirm_signed_out();
				return Err(StoredSessionActivationError::Expired);
			},
			Some((sso, StoredSessionTimes::Replaceable)) => {
				self.write_session_times(SessionTimes::first_seen(sso, now)).await;
			},
			Some((_, StoredSessionTimes::Current(_) | StoredSessionTimes::Unreadable)) | None => {},
		}
		self.prepare_session_installation(&barrier, &session).await;
		if self.session_epoch() != activation_epoch {
			return Err(StoredSessionActivationError::Changed);
		}
		if !self.install_session_if_current(session.clone(), activation_epoch, false, None) {
			return Err(StoredSessionActivationError::Changed);
		}
		self.record_unscoped_storage_owner(&session).await;
		self.look_up_usernames_in_background(session, Some(blob));
		self.drain_session_deletions(&barrier).await;
		self.discard_committed_pairing_keys().await;
		*self.refused_rotation.lock().expect("refused rotation mutex poisoned") = None;
		self.rotate_keys_when_due();
		Ok(())
	}

	/// What the session times slot holds for `sso`, `None` when storage cannot
	/// say, which never ends a session.
	async fn read_session_times(&self, sso: &SsoSessionInfo) -> Option<StoredSessionTimes> {
		match self.platform.read_core_storage(CoreStorageKey::SessionTimes).await {
			Ok(stored) => Some(SessionTimes::from_stored(stored.as_deref(), sso)),
			Err(error) => {
				warn!(reason = %error.reason, "session times read failed");
				None
			},
		}
	}

	async fn write_session_times(&self, times: SessionTimes) {
		if let Err(error) = self
			.platform
			.write_core_storage(CoreStorageKey::SessionTimes, times.to_stored())
			.await
		{
			warn!(reason = %error.reason, "session times write failed");
		}
	}

	/// Record `session` as paired now, unless another tab's login has replaced
	/// it in the session slot.
	async fn record_paired_session_times(&self, session: &SessionInfo) {
		let Some(sso) = session.sso.as_ref() else {
			return;
		};
		let blob = encode_persisted_session(session);
		match self.platform.read_core_storage(CoreStorageKey::AuthSession).await {
			Ok(stored) if stored == Some(blob) => {
				self.write_session_times(SessionTimes::paired(sso, current_unix_secs())).await;
			},
			Ok(_) => {},
			Err(error) => warn!(reason = %error.reason, "session times write skipped"),
		}
	}

	/// Delete the pairing keys a committed session no longer needs.
	async fn discard_committed_pairing_keys(&self) {
		let stored = self.platform.read_core_storage(CoreStorageKey::PairingDeviceIdentity).await;
		let result = match stored {
			Ok(None) => return,
			Ok(Some(_)) => {
				self.platform.clear_core_storage(CoreStorageKey::PairingDeviceIdentity).await
			},
			Err(error) => Err(error),
		};
		if let Err(error) = result {
			warn!(reason = %error.reason, "pairing device identity delete failed");
		}
	}

	/// Reconcile at boot and after storage notifications, reporting auth state.
	#[instrument(skip_all, fields(runtime.method = "session_store.sync"))]
	pub fn start_session_store_sync(self: Arc<Self>, spawner: Spawner) {
		let service = Arc::downgrade(&self);
		drop(self);
		spawner.spawn(async move {
			let Some(booting) = service.upgrade() else {
				return;
			};
			let mut ticks = booting.session_store_changes.subscribe();
			let mut sync = SessionStoreSync::default();
			sync.reconcile(&booting).await;
			booting.session_state.mark_restored().await;
			booting.auth_state.announce_current();
			drop(booting);
			let mut check = RealTimer.sleep(rotation::ROTATION_CHECK_INTERVAL);
			loop {
				let changed = select(ticks.next(), &mut check).await;
				let Some(service) = service.upgrade() else {
					break;
				};
				match changed {
					Either::Left((None, _)) => break,
					Either::Left((Some(()), _)) => sync.reconcile(&service).await,
					Either::Right(_) => {
						check = RealTimer.sleep(rotation::ROTATION_CHECK_INTERVAL);
						service.rotate_keys_when_due();
						continue;
					},
				}
				#[cfg(test)]
				service.session_store_change_ticks.fetch_add(1, Ordering::SeqCst);
			}
		});
	}

	async fn commit_login_session(
		&self,
		session: &SessionInfo,
		generation: u64,
	) -> Result<bool, truapi::latest::GenericError> {
		let barrier = self.owner.write_barrier().await;
		if !self.is_current_login_attempt(generation) {
			return Ok(false);
		}
		self.prepare_session_installation(&barrier, session).await;
		let mut epoch = {
			let mut selection = self.selection.lock().expect("session selection mutex poisoned");
			if selection.login_generation != generation {
				return Ok(false);
			}
			selection.pending_auth_deletion = true;
			selection.external_session_active = false;
			selection.advance_epoch()
		};
		let blob = encode_persisted_session(session);
		self.platform
			.write_core_storage(CoreStorageKey::AuthSession, blob.clone())
			.await?;
		while self.is_current_login_attempt(generation) {
			let latest_epoch = self.session_epoch();
			if latest_epoch != epoch {
				let latest = self.platform.read_core_storage(CoreStorageKey::AuthSession).await?;
				let mut selection =
					self.selection.lock().expect("session selection mutex poisoned");
				if selection.login_generation != generation {
					break;
				}
				if selection.session_epoch != latest_epoch {
					continue;
				}
				if latest.as_deref() != Some(blob.as_slice()) {
					selection.pending_auth_deletion = false;
					return Ok(false);
				}
				epoch = latest_epoch;
			}
			if self.install_session_if_current(session.clone(), epoch, false, Some(generation)) {
				return Ok(true);
			}
		}
		self.drain_session_deletions(&barrier).await;
		Ok(false)
	}

	async fn discard_login_session(&self) {
		let barrier = self.owner.write_barrier().await;
		self.drain_session_deletions(&barrier).await;
	}

	/// Discard pairing bootstrap material so the next login generates a new
	/// device keypair and topic.
	pub async fn forget_pairing_identity(&self) -> Result<(), String> {
		self.platform
			.clear_core_storage(CoreStorageKey::PairingDeviceIdentity)
			.await
			.map_err(|error| {
				format!("session disconnected, but pairing identity reset failed: {}", error.reason)
			})?;
		self.platform
			.clear_core_storage(CoreStorageKey::LastProcessedPairingStatement)
			.await
			.map_err(|error| {
				format!(
					"session disconnected and pairing identity reset, but pairing history reset failed: {}",
					error.reason
				)
			})
	}

	/// Clear the paired session and capabilities without notifying the peer.
	pub async fn reset_session_state(&self) {
		self.cancel_login();
		self.clear_disconnected_session(true, None).await;
		self.auth_state.announce_current();
	}

	/// Invalidate in-flight login attempts and emit the cancelled auth state.
	#[instrument(skip_all, fields(runtime.method = "account.cancel_login"))]
	pub fn cancel_login(&self) {
		self.invalidate_login_attempts();
		self.auth_state.login_cancelled();
	}

	fn begin_login_attempt(&self) -> u64 {
		let mut selection = self.selection.lock().expect("session selection mutex poisoned");
		selection.login_generation = selection.login_generation.wrapping_add(1);
		selection.login_generation
	}

	fn invalidate_login_attempts(&self) {
		let mut selection = self.selection.lock().expect("session selection mutex poisoned");
		selection.login_generation = selection.login_generation.wrapping_add(1);
	}

	fn is_current_login_attempt(&self, generation: u64) -> bool {
		self.selection
			.lock()
			.expect("session selection mutex poisoned")
			.login_generation ==
			generation
	}

	fn login_waiter(&self) -> Option<oneshot::Receiver<Result<(), String>>> {
		let mut in_flight = self.login_in_flight.lock().expect("login in-flight mutex poisoned");
		if let Some(in_flight) = in_flight.as_mut() {
			let (tx, rx) = oneshot::channel();
			in_flight.waiters.push(tx);
			Some(rx)
		} else {
			*in_flight = Some(LoginInFlight { waiters: Vec::new() });
			None
		}
	}

	fn finish_login_in_flight(&self, result: Result<(), String>) {
		let waiters = self
			.login_in_flight
			.lock()
			.expect("login in-flight mutex poisoned")
			.take()
			.map_or_default(|in_flight| in_flight.waiters);
		for waiter in waiters {
			let _ = waiter.send(result.clone());
		}
	}

	/// Clear the selected session, and `stored` too when it is a stored
	/// session other than the selected one, so the grants of both are revoked.
	fn begin_session_clear(
		&self,
		clear_auth_session: bool,
		expected_epoch: Option<u64>,
		expected_peer: Option<SsoSessionKey>,
		stored: Option<&SessionInfo>,
	) -> bool {
		let mut selection = self.selection.lock().expect("session selection mutex poisoned");
		if expected_epoch.is_some_and(|epoch| selection.session_epoch != epoch) ||
			expected_peer.is_some_and(|key| !self.current_sso_session_matches(key))
		{
			return false;
		}
		let previous = self.session_state.current();
		selection.advance_epoch();
		self.owner.session_ended(previous.as_ref(), true);
		let previous_key = previous
			.as_ref()
			.and_then(|session| session.sso.as_ref())
			.map(|sso| sso.ss_public_key);
		if let Some(stored) =
			stored.filter(|stored| stored.sso.as_ref().map(|sso| sso.ss_public_key) != previous_key)
		{
			self.owner.session_ended(Some(stored), true);
		}
		selection.pending_auth_deletion |= clear_auth_session;
		selection.external_session_active = false;
		self.session_state.clear_session();
		let monitor = channel::detach_session_channel(self);
		drop(selection);
		channel::stop_session_channel(self, previous.as_ref(), monitor);
		true
	}

	/// Retry the deletions cleared sessions still owe; failed ones stay queued.
	async fn drain_session_deletions(&self, barrier: &GrantBarrier) {
		let pending_auth_deletion = self
			.selection
			.lock()
			.expect("session selection mutex poisoned")
			.pending_auth_deletion;
		let pending_grants = self.owner.begin_cleanup(barrier);
		if !pending_auth_deletion && !pending_grants {
			return;
		}
		if self.session_state.current().is_none() {
			self.auth_state.store_disconnected();
		}
		let auth_result = if pending_auth_deletion {
			self.platform
				.clear_core_storage(CoreStorageKey::AuthSession)
				.await
				.map(|()| {
					self.selection
						.lock()
						.expect("session selection mutex poisoned")
						.pending_auth_deletion = false
				})
				.map_err(|error| error.reason)
		} else {
			Ok(())
		};
		if pending_auth_deletion && auth_result.is_ok() {
			self.clear_records_of_deleted_session().await;
		}
		let grants_result = self.owner.finish_cleanup(barrier).await;
		if let Err(reason) = auth_result.and(grants_result) {
			warn!(%reason, "session cleanup remains pending");
		}
	}

	/// Clear the times and pending key change of the session just deleted,
	/// unless another tab has stored a session since, whose records they may
	/// already be.
	async fn clear_records_of_deleted_session(&self) {
		match self.platform.read_core_storage(CoreStorageKey::AuthSession).await {
			Ok(None) => {},
			Ok(Some(_)) => return,
			Err(error) => {
				warn!(reason = %error.reason, "session record delete failed");
				return;
			},
		}
		for key in [CoreStorageKey::SessionTimes, CoreStorageKey::PendingSessionRotation] {
			if let Err(error) = self.platform.clear_core_storage(key).await {
				warn!(reason = %error.reason, "session record delete failed");
			}
		}
	}

	#[instrument(skip_all, fields(runtime.method = "session_store.clear_disconnected"))]
	async fn clear_disconnected_session(
		&self,
		clear_auth_session: bool,
		expected_epoch: Option<u64>,
	) {
		if !self.begin_session_clear(clear_auth_session, expected_epoch, None, None) {
			return;
		}
		let barrier = self.owner.write_barrier().await;
		self.drain_session_deletions(&barrier).await;
	}

	async fn prepare_session_installation(&self, barrier: &GrantBarrier, session: &SessionInfo) {
		self.drain_session_deletions(barrier).await;
		self.owner
			.prepare_session(barrier, self.session_state.current().as_ref(), session)
			.await;
	}

	/// Record the wallet of `session`, which this service has just installed,
	/// as the owner of unscoped product storage values unless one is set.
	/// Runs once the host has heard the session connect, so a host that keeps
	/// core storage apart per wallet has selected that wallet's store.
	async fn record_unscoped_storage_owner(&self, session: &SessionInfo) {
		if let Err(error) = self.services.unscoped_storage_owner(session.storage_scope()).await {
			warn!(%error, "recording the owner of unscoped product storage failed");
		}
	}

	async fn set_connected_session_if_current(
		&self,
		session: SessionInfo,
		activation_epoch: u64,
		external_session: bool,
	) -> bool {
		let barrier = self.owner.write_barrier().await;
		if self.session_epoch() != activation_epoch {
			return false;
		}
		self.prepare_session_installation(&barrier, &session).await;
		let installed = self.install_session_if_current(
			session.clone(),
			activation_epoch,
			external_session,
			None,
		);
		if installed {
			self.record_unscoped_storage_owner(&session).await;
		}
		installed
	}

	fn install_session_if_current(
		&self,
		session: SessionInfo,
		activation_epoch: u64,
		external_session: bool,
		expected_login_generation: Option<u64>,
	) -> bool {
		let detached = {
			let mut selection = self.selection.lock().expect("session selection mutex poisoned");
			if expected_login_generation
				.is_some_and(|expected| expected != selection.login_generation)
			{
				return false;
			}
			if selection.session_epoch != activation_epoch {
				return false;
			}
			if expected_login_generation.is_none() {
				selection.login_generation = selection.login_generation.wrapping_add(1);
			}
			let previous = self.session_state.current();
			let replaced =
				!previous.as_ref().is_some_and(|previous| previous.is_same_session(&session));
			let detached = replaced.then(|| {
				self.owner.session_ended(previous.as_ref(), false);
				let monitor = channel::detach_session_channel(self);
				(previous, monitor)
			});
			selection.pending_auth_deletion = false;
			self.session_state.set_session(session.clone());
			selection.external_session_active = external_session;
			detached
		};
		if let Some((previous, monitor)) = detached {
			channel::stop_session_channel(self, previous.as_ref(), monitor);
		}
		channel::start_disconnect_monitor(self, &session);
		vrf::prefetch(&self.spawner);
		self.auth_state.connected(&Self::session_ui_info(&session));
		true
	}

	/// Install a selected session through the real lifecycle.
	#[cfg(test)]
	pub async fn set_connected_session_for_tests(&self, session: SessionInfo) {
		let epoch = self.advance_session_lifecycle();
		self.set_connected_session_if_current(session, epoch, false).await;
	}

	// Stale peer notifications wake only their own waiters.
	async fn handle_signing_host_disconnected(&self, key: SsoSessionKey) {
		self.session_disconnects.notify_key(key, SSO_PEER_DISCONNECT_REASON);
		if self.change_pending_for(key).await {
			self.follow_disconnect_during_rotation(key);
		} else {
			self.end_session_unless_stored_elsewhere(key).await;
		}
	}

	/// End the session on `key` after its signing host disconnected it.
	async fn end_disconnected_session(&self, key: SsoSessionKey) {
		if !self.begin_session_clear(true, None, Some(key), None) {
			return;
		}
		let barrier = self.owner.write_barrier().await;
		self.drain_session_deletions(&barrier).await;
	}

	/// Whether the selected session's SSO channel is `key`.
	fn current_sso_session_matches(&self, key: SsoSessionKey) -> bool {
		key.matches(&self.session_state)
	}

	/// Resolve missing identity information for the selected session. A
	/// lookup failure is an error, never an absent username.
	///
	/// The usernames found go in through [`Self::name_session`], so they wait
	/// for an activation in progress and replace only a stored blob of the
	/// selected session. An external session is not copied into an empty slot,
	/// and another origin's sign-in is not overwritten.
	pub(crate) async fn refresh_current_session_identity(
		&self,
	) -> Result<Option<AuthoritySession>, String> {
		let (current, epoch) = {
			let selection = self.selection.lock().expect("session selection mutex poisoned");
			let Some(current) = self.session_state.current() else {
				return Ok(None);
			};
			(current, selection.session_epoch)
		};
		if current.has_username() {
			return Ok(Some(authority_session(&current)));
		}

		let identity = lookup_session_identity(
			&self.dotns_reads,
			&self.chain,
			self.host_config.stack.chains().asset_hub,
			&current,
		)
		.await?;
		let Some(identity) = identity else {
			return Ok(self.current_session());
		};
		let (lite_username, full_username) = identity.into_usernames();
		let resolved = SessionInfo { lite_username, full_username, ..current.clone() };
		let stored = match self.platform.read_core_storage(CoreStorageKey::AuthSession).await {
			Ok(stored) => stored.filter(|blob| {
				crate::host_logic::session::decode_persisted_session(blob)
					.is_ok_and(|stored| stored.is_same_session(&current))
			}),
			Err(error) => {
				warn!(reason = %error.reason, "reading the stored session to name it failed");
				None
			},
		};
		self.name_session(&current, resolved, stored, epoch).await;
		Ok(self.current_session())
	}
}

#[async_trait::async_trait]
impl HostSession for SsoRequestService {
	/// Shared session holder for connection-status subscriptions.
	fn session_state(&self) -> Arc<SessionState> {
		self.session_state.clone()
	}

	/// Start or join the current pairing attempt.
	#[instrument(skip_all, fields(runtime.method = "account.request_login", product = %product.product_id))]
	async fn request_login(
		&self,
		product: &ProductContext,
	) -> Result<HostRequestLoginResponse, CallError<HostRequestLoginError>> {
		let _ = product;
		if let Some(session) = self.session_state.current() {
			self.auth_state.connected(&Self::session_ui_info(&session));
			return Ok(api::HostRequestLoginResponse::AlreadyConnected);
		}

		if let Some(waiter) = self.login_waiter() {
			match waiter.await {
				Ok(Ok(())) => {
					return Ok(if self.session_state.current().is_some() {
						api::HostRequestLoginResponse::AlreadyConnected
					} else {
						api::HostRequestLoginResponse::Rejected
					});
				},
				Ok(Err(reason)) => {
					return Err(CallError::Domain(api::HostRequestLoginError::Unknown { reason }));
				},
				Err(_) => {
					return Err(CallError::Domain(api::HostRequestLoginError::Unknown {
						reason: "login waiter dropped".to_string(),
					}));
				},
			}
		}

		let mut login_owner = LoginInFlightOwner::new(self);
		let login_generation = self.begin_login_attempt();
		let outcome = match SsoPairingFlow::new(self, login_generation).request_session().await {
			Ok(outcome) => outcome,
			Err(err) => {
				login_owner.finish(Err(login_error_reason(&err)));
				return Err(err);
			},
		};
		match outcome {
			SsoPairingOutcome::Cancelled => {
				login_owner.finish(Ok(()));
				if self.session_state.current().is_some() {
					Ok(api::HostRequestLoginResponse::AlreadyConnected)
				} else {
					Ok(api::HostRequestLoginResponse::Rejected)
				}
			},
			SsoPairingOutcome::Success => {
				login_owner.finish(Ok(()));
				Ok(api::HostRequestLoginResponse::Success)
			},
		}
	}

	/// Revoke the paired session and notify its peer.
	#[instrument(skip_all, fields(runtime.method = "account.disconnect"))]
	async fn disconnect(&self) {
		self.cancel_login();
		let session = self.session_state.current();
		self.clear_disconnected_session(true, None).await;
		if let Some(session) = session {
			let weak_self = self.weak_self.clone();
			self.spawner.spawn(async move {
				if let Some(host) = weak_self.upgrade() {
					let _ = channel::submit_disconnected_message(&host, &session).await;
				}
			});
		}
	}

	async fn primary_username(&self) -> Option<String> {
		self.refresh_current_session_identity()
			.await
			.ok()??
			.primary_username()
			.map(str::to_string)
	}
}

/// The secret a paired session's pairing proposal advertised for this device.
fn pairing_encryption_secret(session: &SessionInfo) -> Option<[u8; 32]> {
	Some(session.sso.as_ref()?.enc_secret)
}

fn login_error_reason(err: &CallError<HostRequestLoginError>) -> String {
	match err {
		CallError::Domain(api::HostRequestLoginError::Unknown { reason }) |
		CallError::HostFailure { reason } => reason.clone(),
		CallError::Unsupported => "login unsupported".to_string(),
		CallError::Denied => "login denied".to_string(),
		CallError::MalformedFrame { reason } => reason.clone(),
		CallError::Cancelled => "login cancelled".to_string(),
	}
}
