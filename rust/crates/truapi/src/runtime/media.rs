//! Host-owned Media: one authority-fenced service per trusted product execution.

mod backend;
mod group;
mod operations;
mod state;

use super::{
	ProductConnection, ProductRuntimeHost,
	authority::{AccountHolder, AuthoritySession},
	host_accounts::MediaAccounts,
	media_signaling::{MediaSignaling, MediaSignalingError, MediaSignalingEvent},
	services::RuntimeServices,
	versioning::version,
};
use crate::{
	host_internal::permissions::{PermissionsService, TemporaryPermissions},
	host_logic::{media_protocol::MediaIdentity, session::SessionState},
	platform::{
		ExecutableKind, MediaBackendCommand, MediaBackendResponse, MediaPlatform,
		MediaRevokedPermission, PermissionAuthorizationRequest, PermissionAuthorizationStatus,
		PermissionStatusHost, Platform, ProductContext,
	},
	time::Backoff,
};
use backend::{end_all_locked, revoke_permission_locked};
use core::{future::Future, time::Duration};
use futures::{
	FutureExt, StreamExt, channel::oneshot, future::BoxFuture, pin_mut, select_biased,
	stream::BoxStream,
};
use group::GroupEngine;
use state::{
	Binding, CONNECT_TIMEOUT, CONSENT_TIMEOUT, EVENT_LIMIT, Error, INCOMING_BUDGET,
	INCOMING_LIFETIME, INCOMING_LIMIT, LISTENER_LIMIT, Mutation, MutationReply, OPERATION_BUDGET,
	OPERATION_TIMEOUT, PARTICIPANT_BUDGET, Result, SESSION_BUDGET, State, domain, from_failure,
	host_failure, millis, same_authority,
};
use std::sync::{Arc, Mutex, MutexGuard, Weak, atomic::Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use truapi::{
	CallContext, CallError, CancellationToken, Subscription, api::Media, latest as v,
	versioned::media as wire,
};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// Bounds one background start: identity resolution plus endpoint certification.
const SIGNALING_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);

type SignalingEvents =
	BoxStream<'static, std::result::Result<MediaSignalingEvent, MediaSignalingError>>;
/// Starts one authenticated signaling endpoint for the current authority.
type Connect =
	Arc<dyn Fn(&MediaService) -> BoxFuture<'static, Result<SignalingLink>> + Send + Sync>;

struct SignalingLink {
	session: AuthoritySession,
	identity: MediaIdentity,
	signaling: Arc<MediaSignaling>,
	events: SignalingEvents,
}

/// Pauses between failed signaling starts.
const SIGNALING_BACKOFF: Backoff =
	Backoff::new(Duration::from_millis(500), Duration::from_secs(10));

pub struct MediaService {
	services: Arc<RuntimeServices>,
	platform: Arc<dyn Platform>,
	permission_status: Option<Arc<dyn PermissionStatusHost>>,
	authority: Arc<dyn MediaAccounts>,
	session_state: Arc<SessionState>,
	temporary_permissions: Arc<TemporaryPermissions>,
	product: ProductContext,
	backend: Arc<dyn MediaPlatform>,
	runtime_id: u64,
	state: Mutex<State>,
	init: futures::lock::Mutex<()>,
	closed: CancellationToken,
	weak: Weak<MediaService>,
	connect: Connect,
	backoff: Backoff,
}
// Construct before spawning, so dropping an unpolled task fails closed too.
struct JobGuard {
	owner: Weak<MediaService>,
	armed: bool,
}
impl JobGuard {
	fn new(owner: Weak<MediaService>) -> Self {
		Self { owner, armed: true }
	}
	fn complete(&mut self) {
		self.armed = false;
	}
}
impl Drop for JobGuard {
	fn drop(&mut self) {
		if self.armed &&
			let Some(service) = self.owner.upgrade()
		{
			service.close_with_outcome(v::MediaCallOutcome::HostFailed);
		}
	}
}
impl MediaService {
	fn new(host: &ProductConnection, backend: Arc<dyn MediaPlatform>) -> Arc<Self> {
		Self::with_signaling(host, backend, Arc::new(connect_signaling), SIGNALING_BACKOFF)
	}
	fn with_signaling(
		host: &ProductConnection,
		backend: Arc<dyn MediaPlatform>,
		connect: Connect,
		backoff: Backoff,
	) -> Arc<Self> {
		let service = Arc::new_cyclic(|weak| Self {
			services: host.services.clone(),
			platform: host.platform.clone(),
			permission_status: host.permission_status.clone(),
			authority: host.media_accounts.clone(),
			session_state: host.session_state.clone(),
			temporary_permissions: host.temporary_permissions.clone(),
			product: host.product.clone(),
			backend,
			runtime_id: host.core_instance,
			state: Mutex::new(State::new()),
			init: futures::lock::Mutex::new(()),
			closed: CancellationToken::default(),
			weak: weak.clone(),
			connect,
			backoff,
		});
		service.services.register_media(&service);
		service
	}
	fn lock(&self) -> MutexGuard<'_, State> {
		self.state.lock().expect("media state poisoned")
	}
	fn spawn(&self, future: BoxFuture<'static, ()>) {
		self.services.spawner.spawn(future);
	}
	pub fn product_id(&self) -> &crate::ProductId {
		&self.product.product_id
	}
	fn permissions_service(&self) -> PermissionsService<'_, dyn Platform, dyn Platform> {
		PermissionsService::new(
			self.platform.as_ref(),
			self.platform.as_ref(),
			&self.product,
			self.services.stack(),
		)
		.with_authority(self.services.permissions.clone())
		.with_status_host(self.permission_status.as_deref())
		.with_temporary_permissions(self.temporary_permissions.clone())
	}
	fn current_authority(&self, state: &State) -> bool {
		!state.closed &&
			!state.fatal &&
			state.binding.as_ref().is_some_and(|binding| {
				self.authority
					.current_session()
					.as_ref()
					.is_some_and(|session| same_authority(session, &binding.session))
			})
	}
	async fn bounded<T, F>(
		&self,
		cancel: &CancellationToken,
		timeout: Duration,
		future: F,
	) -> Result<T>
	where
		F: Future<Output = Result<T>>,
	{
		let work = future.fuse();
		let cancelled = cancel.cancelled().fuse();
		let closed = self.closed.cancelled().fuse();
		let deadline = futures_timer::Delay::new(timeout).fuse();
		pin_mut!(work, cancelled, closed, deadline);
		select_biased! {
			_ = closed => Err(host_failure()),
			_ = cancelled => Err(domain(v::HostMediaError::OperationCancelled)),
			_ = deadline => Err(domain(v::HostMediaError::TimedOut)),
			result = work => result,
		}
	}
	async fn command(
		&self,
		command: MediaBackendCommand,
		cancel: CancellationToken,
		timeout: Duration,
	) -> Result<MediaBackendResponse> {
		self.bounded(&cancel, timeout, async {
			let session_id = match &command {
				MediaBackendCommand::SetTracks { session_id, .. } |
				MediaBackendCommand::CreatePeer { session_id, .. } |
				MediaBackendCommand::ApplyDescription { session_id, .. } |
				MediaBackendCommand::AddIceCandidate { session_id, .. } |
				MediaBackendCommand::SetSurfaces { session_id, .. } => Some(*session_id),
				_ => None,
			};
			if let Some(session_id) = session_id {
				let opening = self.lock().live_session(&session_id)?.backend_opening.clone();
				if let Some(opening) = opening {
					opening.await?;
					let state = self.lock();
					state.live_session(&session_id)?;
					if !self.current_authority(&state) {
						return Err(domain(v::HostMediaError::NotConnected));
					}
				}
			}
			match self
				.backend
				.media_backend_command(&self.product, self.runtime_id, command)
				.await
				.map_err(|_| host_failure())?
			{
				MediaBackendResponse::Rejected { failure } => Err(from_failure(failure)),
				response => Ok(response),
			}
		})
		.await
	}
	async fn capabilities(&self) -> Result<v::MediaCapabilities> {
		{
			let state = self.lock();
			state.ensure_open()?;
			if let Some(capabilities) = &state.capabilities {
				return Ok(capabilities.clone());
			}
		}
		let cancel = CancellationToken::default();
		self.bounded(&cancel, OPERATION_TIMEOUT, async {
			let _guard = self.init.lock().await;
			{
				let state = self.lock();
				state.ensure_open()?;
				if let Some(capabilities) = &state.capabilities {
					return Ok(capabilities.clone());
				}
			}
			let capabilities = self
				.backend
				.media_backend_capabilities(&self.product)
				.await
				.map_err(|_| host_failure())?;
			let remote_limit = capabilities.max_remote_participants.min(PARTICIPANT_BUDGET);
			if !capabilities.supported ||
				capabilities.max_sessions == 0 ||
				remote_limit < 5 ||
				u32::from(capabilities.max_surfaces_per_session) <
					2 * (u32::from(remote_limit) + 1)
			{
				return Err(CallError::Unsupported);
			}
			let capabilities = v::MediaCapabilities {
				contract_versions: vec![1],
				network: v::MediaNetwork { genesis_hash: self.services.stack().chains().people },
				max_remote_participants: remote_limit,
				max_sessions: capabilities.max_sessions.min(SESSION_BUDGET),
				max_surfaces_per_session: capabilities.max_surfaces_per_session,
				incoming_lifetime_ms: millis(INCOMING_LIFETIME),
				operation_timeout_ms: millis(OPERATION_TIMEOUT),
				consent_timeout_ms: millis(CONSENT_TIMEOUT),
				reconnect_timeout_ms: millis(CONNECT_TIMEOUT),
				limits: v::MediaRuntimeLimits {
					max_issued_sessions: SESSION_BUDGET.into(),
					max_issued_participants: PARTICIPANT_BUDGET.into(),
					max_remembered_incoming: INCOMING_BUDGET.into(),
					max_operations: OPERATION_BUDGET.into(),
					max_pending_incoming: INCOMING_LIMIT,
					max_subscriptions: LISTENER_LIMIT,
					event_queue_capacity: EVENT_LIMIT,
				},
			};
			let mut state = self.lock();
			state.ensure_open()?;
			state.capabilities = Some(capabilities.clone());
			Ok(capabilities)
		})
		.await
	}
	/// Probe the backend and start runtime observation. Signaling starts in
	/// the background, so subscribers get their snapshot without waiting for it.
	async fn activate(self: &Arc<Self>) -> Result<()> {
		self.capabilities().await?;
		let start_backend = {
			let mut state = self.lock();
			state.ensure_open()?;
			!std::mem::replace(&mut state.backend_started, true)
		};
		if start_backend {
			self.start_backend_observation();
		}
		self.start_signaling();
		Ok(())
	}
	/// Wait, within the caller's bound, for the connector to bind signaling to
	/// the current authority. A waiter skips the connector's pending backoff.
	async fn ensure_ready(
		self: &Arc<Self>,
		cancel: &CancellationToken,
		timeout: Duration,
	) -> Result<()> {
		self.activate().await?;
		self.bounded(cancel, timeout, async {
			loop {
				let ready = {
					let mut state = self.lock();
					state.ensure_open()?;
					if self.current_authority(&state) && state.signaling.is_some() {
						return Ok(());
					}
					if state.binding.is_some() {
						None
					} else {
						// Sticky: an attempt in flight cannot consume this wake,
						// so its failure retries at once instead of backing off.
						state.retry_requested = true;
						if let Some(wake) = state.signaling_wake.take() &&
							wake.send(()).is_ok()
						{
							state.retry_requested = false;
						}
						let (ready, bound) = oneshot::channel();
						state.ready_waiters.retain(|waiter| !waiter.is_canceled());
						state.ready_waiters.push(ready);
						Some(bound)
					}
				};
				// A stale binding is replaced by the connector once its stream ends.
				match ready {
					None => self.lose_identity(v::MediaCallOutcome::IdentityLost),
					Some(bound) => {
						let _ = bound.await;
					},
				}
			}
		})
		.await
	}
	/// Set up what calls need of the wallet, for a `request` the user granted
	/// to `session`.
	async fn prepare_granted_calling(
		self: &Arc<Self>,
		cx: &CallContext,
		session: &AuthoritySession,
		request: &PermissionAuthorizationRequest,
	) -> Result<()> {
		let PermissionAuthorizationRequest::Calling { network, account } = request else {
			return Ok(());
		};
		let timeout = cx.timeout().map_or(CONNECT_TIMEOUT, |limit| limit.min(CONNECT_TIMEOUT));
		self.ensure_ready(cx.cancel(), timeout).await?;
		let (revision, signaling) = {
			let _permission = self.services.media_permission_gate.lock().await;
			let status = self
				.permissions_service()
				.authorization_status(request)
				.await
				.map_err(|_| host_failure())?;
			if status != PermissionAuthorizationStatus::Authorized {
				return Err(CallError::Denied);
			}
			let state = self.lock();
			let bound = self.current_authority(&state) &&
				state.binding.as_ref().is_some_and(|binding| {
					same_authority(&binding.session, session) &&
						binding.identity.network == *network &&
						binding.identity.account == *account
				});
			let signaling = state
				.signaling
				.clone()
				.filter(|_| bound)
				.ok_or_else(|| domain(v::HostMediaError::NotConnected))?;
			(self.services.permission_revision(self.product_id(), request), signaling)
		};
		signaling.prepare_calling(cx, revision).await.map_err(signaling_error)
	}
	/// The sole signaling owner: start, drive until loss, then restart with
	/// bounded backoff until the runtime closes. Each binding is a new epoch.
	fn start_signaling(self: &Arc<Self>) {
		{
			let mut state = self.lock();
			if state.ensure_open().is_err() || std::mem::replace(&mut state.signaling_started, true)
			{
				return;
			}
		}
		let weak = self.weak.clone();
		let closed = self.closed.clone();
		let mut backoff = self.backoff.clone();
		let mut guard = JobGuard::new(weak.clone());
		self.spawn(
			async move {
				let mut delay = Duration::ZERO;
				while !closed.is_cancelled() {
					if !delay.is_zero() {
						let Some(wake) =
							weak.upgrade().and_then(|service| service.signaling_wake())
						else {
							break;
						};
						let stop = closed.cancelled().fuse();
						let wake = wake.fuse();
						let tick = futures_timer::Delay::new(delay).fuse();
						pin_mut!(stop, wake, tick);
						select_biased! { _ = stop => break, _ = wake => {}, _ = tick => {} }
					}
					let Some(service) = weak.upgrade() else {
						break;
					};
					let bound = service.bind_signaling().await;
					drop(service);
					match bound {
						Ok((epoch, events)) => {
							Self::drive_signaling(&weak, epoch, events).await;
							backoff.reset();
							delay = backoff.next_pause();
						},
						Err(error) => {
							delay = backoff.next_pause();
							tracing::debug!(
								?error,
								?delay,
								"media signaling unavailable; retrying"
							);
						},
					}
				}
				guard.complete();
			}
			.boxed(),
		);
	}
	/// Wait slot for one backoff; already fired when a retry was requested.
	fn signaling_wake(&self) -> Option<oneshot::Receiver<()>> {
		let mut state = self.lock();
		if state.closed {
			return None;
		}
		let (wake, woken) = oneshot::channel();
		if std::mem::take(&mut state.retry_requested) {
			let _ = wake.send(());
		} else {
			state.signaling_wake = Some(wake);
		}
		Some(woken)
	}
	async fn bind_signaling(&self) -> Result<(u64, SignalingEvents)> {
		let cancel = CancellationToken::default();
		let link = self.bounded(&cancel, SIGNALING_ATTEMPT_TIMEOUT, (self.connect)(self)).await?;
		let advertisement = link.signaling.advertisement().map_err(signaling_error)?;
		let (epoch, waiters) = {
			let mut state = self.lock();
			state.ensure_open()?;
			if state.binding.is_some() ||
				!self
					.authority
					.current_session()
					.as_ref()
					.is_some_and(|current| same_authority(current, &link.session))
			{
				link.signaling.close();
				return Err(domain(v::HostMediaError::NotConnected));
			}
			state.binding = Some(Binding { session: link.session, identity: link.identity });
			state.retry_requested = false;
			state.group = Some(GroupEngine::new(advertisement));
			state.signaling = Some(link.signaling);
			(state.epoch, std::mem::take(&mut state.ready_waiters))
		};
		for waiter in waiters {
			let _ = waiter.send(());
		}
		Ok((epoch, link.events))
	}
	/// Runs until signaling ends. A closing runtime still sends its peers what
	/// ends their calls, and dropping `events` would cut that off.
	async fn drive_signaling(weak: &Weak<Self>, epoch: u64, mut events: SignalingEvents) {
		while let Some(Ok(event)) = events.next().await {
			if let Some(service) = weak.upgrade() {
				service.signaling_event(epoch, event);
			}
		}
		if let Some(service) = weak.upgrade() &&
			service.lock().epoch == epoch
		{
			service.lose_identity(v::MediaCallOutcome::ConnectivityLost);
		}
	}
	fn start_backend_observation(self: &Arc<Self>) {
		let mut events = self.backend.media_backend_events(&self.product, self.runtime_id);
		let weak = self.weak.clone();
		let closed = self.closed.clone();
		let mut guard = JobGuard::new(weak.clone());
		self.spawn(
			async move {
				loop {
					let event = events.next().fuse();
					let stop = closed.cancelled().fuse();
					pin_mut!(event, stop);
					let event = select_biased! { _ = stop => break, event = event => event };
					let Some(event) = event else {
						break;
					};
					let Some(service) = weak.upgrade() else {
						break;
					};
					match event {
						Ok(event) => service.backend_event(event),
						Err(_) => {
							service.close_with_outcome(v::MediaCallOutcome::HostFailed);
							break;
						},
					}
				}
				if let Some(service) = weak.upgrade() {
					service.close_with_outcome(v::MediaCallOutcome::HostFailed);
				}
				guard.complete();
			}
			.boxed(),
		);
		let weak = self.weak.clone();
		let closed = self.closed.clone();
		let mut guard = JobGuard::new(weak.clone());
		self.spawn(
			async move {
				loop {
					let stop = closed.cancelled().fuse();
					let tick = futures_timer::Delay::new(Duration::from_millis(200)).fuse();
					pin_mut!(stop, tick);
					select_biased! { _ = stop => break, _ = tick => {} }
					let Some(service) = weak.upgrade() else {
						break;
					};
					let (fatal, stale) = {
						let state = service.lock();
						(state.fatal, state.binding.is_some() && !service.current_authority(&state))
					};
					if fatal {
						service.close_with_outcome(v::MediaCallOutcome::HostFailed);
						break;
					}
					if stale {
						service.lose_identity(v::MediaCallOutcome::IdentityLost);
					}
					service.maintenance();
				}
				guard.complete();
			}
			.boxed(),
		);
	}
	pub fn close(&self) {
		self.close_with_outcome(v::MediaCallOutcome::RuntimeClosed);
	}
	fn close_with_outcome(&self, outcome: v::MediaCallOutcome) {
		let (effects, signaling, farewells) = {
			// Runs in `Drop`, which must not panic on a poisoned lock.
			let Ok(mut state) = self.state.lock() else {
				self.closed.cancel();
				self.close_backend();
				return;
			};
			if state.closed {
				return;
			}
			state.closed = true;
			let effects = end_all_locked(&mut state, outcome);
			state.binding = None;
			state.group = None;
			let signaling = state.signaling.take();
			let farewells = std::mem::take(&mut state.pending_signals);
			state.pending_signal_bytes = 0;
			state.signaling_wake = None;
			state.ready_waiters.clear();
			state.finish_listeners();
			(effects, signaling, farewells)
		};
		self.closed.cancel();
		if let Some(signaling) = signaling {
			self.close_signaling(signaling, farewells);
		}
		self.dispatch_effects(effects);
		self.close_backend();
	}
	/// Tells the host to release everything it holds for this runtime.
	fn close_backend(&self) {
		// The foreign adapter must remain alive even if this is called by Drop.
		let backend = self.backend.clone();
		let product = self.product.clone();
		let runtime_id = self.runtime_id;
		self.spawn(
			async move {
				let close = backend
					.media_backend_command(&product, runtime_id, MediaBackendCommand::CloseRuntime)
					.fuse();
				let deadline = futures_timer::Delay::new(OPERATION_TIMEOUT).fuse();
				pin_mut!(close, deadline);
				select_biased! { _ = close => {}, _ = deadline => {} }
			}
			.boxed(),
		);
	}
	fn lose_identity(&self, outcome: v::MediaCallOutcome) {
		let (effects, signaling, exhausted) = {
			let mut state = self.lock();
			if state.closed || state.binding.is_none() {
				return;
			}
			let effects = end_all_locked(&mut state, outcome);
			state.binding = None;
			state.group = None;
			let signaling = state.signaling.take();
			let exhausted = match state.epoch.checked_add(1) {
				Some(epoch) => {
					state.epoch = epoch;
					false
				},
				None => {
					state.fatal = true;
					true
				},
			};
			(effects, signaling, exhausted)
		};
		if let Some(signaling) = signaling {
			signaling.close();
		}
		self.dispatch_effects(effects);
		if exhausted {
			self.close_with_outcome(v::MediaCallOutcome::HostFailed);
		}
	}
	pub fn permissions_revoked(&self, request: &PermissionAuthorizationRequest) {
		let effects = {
			let mut state = self.lock();
			let permission = match request {
				PermissionAuthorizationRequest::Calling { network, account } => state
					.binding
					.as_ref()
					.filter(|binding| {
						binding.identity.network == *network && binding.identity.account == *account
					})
					.map(|_| MediaRevokedPermission::Calling),
				PermissionAuthorizationRequest::Device(
					v::HostDevicePermissionRequest::Microphone,
				) => Some(MediaRevokedPermission::Microphone),
				PermissionAuthorizationRequest::Device(v::HostDevicePermissionRequest::Camera) => {
					Some(MediaRevokedPermission::Camera)
				},
				_ => None,
			};
			if state.closed {
				return;
			}
			let Some(permission) = permission else {
				return;
			};
			revoke_permission_locked(&mut state, permission)
		};
		self.dispatch_effects(effects);
	}
}
impl Drop for MediaService {
	fn drop(&mut self) {
		self.close();
	}
}

fn connect_signaling(service: &MediaService) -> BoxFuture<'static, Result<SignalingLink>> {
	let (services, authority, product) =
		(service.services.clone(), service.authority.clone(), service.product.clone());
	let session_state = service.session_state.clone();
	async move {
		let mut cx = CallContext::default();
		cx.set_timeout(OPERATION_TIMEOUT);
		let (session, identity) = authority
			.resolve_identity(&cx, &product)
			.await
			.map_err(|_| domain(v::HostMediaError::NotConnected))?;
		let (signaling, events) = MediaSignaling::start(
			services,
			authority,
			session_state,
			product,
			session.clone(),
			identity.clone(),
			&cx,
		)
		.await
		.map_err(signaling_error)?;
		Ok(SignalingLink { session, identity, signaling, events })
	}
	.boxed()
}

fn signaling_error(error: MediaSignalingError) -> Error {
	domain(match error {
		MediaSignalingError::PermissionRequired => return CallError::Denied,
		MediaSignalingError::InsufficientIncomingCapacity => {
			v::HostMediaError::ResourceExhausted { resource: v::MediaResource::Incoming }
		},
		MediaSignalingError::InvalidPeer => v::HostMediaError::InvalidPeer,
		MediaSignalingError::TimedOut => v::HostMediaError::TimedOut,
		MediaSignalingError::Overflow => v::HostMediaError::EventOverflow,
		MediaSignalingError::NotConnected |
		MediaSignalingError::Closed |
		MediaSignalingError::Unavailable |
		MediaSignalingError::CertificateExpired => v::HostMediaError::NotConnected,
	})
}
/// Keep the cause of a host failure out of what the product reads.
fn redacted(error: Error) -> Error {
	match error {
		CallError::Domain(_) | CallError::Denied | CallError::Unsupported => error,
		_ => CallError::HostFailure { reason: "media host failure".into() },
	}
}
impl ProductConnection {
	fn media_service(&self) -> Result<&Arc<MediaService>> {
		if self.media_closed.load(Ordering::Acquire) {
			return Err(host_failure());
		}
		if !matches!(
			self.product.execution_kind,
			ExecutableKind::App | ExecutableKind::Widget | ExecutableKind::Worker
		) {
			return Err(CallError::Unsupported);
		}
		let backend = self.media_platform.as_ref().ok_or(CallError::Unsupported)?;
		let service = self.media.get_or_init(|| MediaService::new(self, backend.clone()));
		if self.media_closed.load(Ordering::Acquire) {
			service.close();
			return Err(host_failure());
		}
		Ok(service)
	}
	pub fn close_media(&self) {
		self.media_closed.store(true, Ordering::Release);
		if let Some(service) = self.media.get() {
			service.close();
		}
	}
}

impl<H: AccountHolder> ProductRuntimeHost<H> {
	fn media_service(&self) -> Result<&Arc<MediaService>> {
		self.connection.media_service()
	}
	/// Set up what calls need of the wallet once the user granted `request` to
	/// `session`. A host that runs no calls has nothing to set up.
	pub async fn prepare_granted_calling(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		request: &PermissionAuthorizationRequest,
	) -> Result<()> {
		if self.connection.media_accounts.signs_packets() {
			return Ok(());
		}
		let prepared = match self.media_service() {
			Ok(service) => service.prepare_granted_calling(cx, session, request).await,
			Err(error) => Err(error),
		};
		match prepared {
			Err(CallError::Unsupported) => Ok(()),
			prepared => prepared.map_err(redacted),
		}
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Media for ProductRuntimeHost<H> {
	async fn get_capabilities(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaGetCapabilitiesRequest,
	) -> std::result::Result<
		wire::HostMediaGetCapabilitiesResponse,
		CallError<wire::HostMediaGetCapabilitiesError>,
	> {
		version(request)
			.exec(|()| async move { self.media_service()?.capabilities().await.map_err(redacted) })
			.await
	}
	async fn session_subscribe(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaSessionSubscribeRequest,
	) -> Subscription<
		wire::HostMediaSessionSubscribeItem,
		CallError<wire::HostMediaSessionSubscribeError>,
	> {
		version(request)
			.exec(|()| async move {
				let service = match self.media_service() {
					Ok(service) => service,
					Err(error) => return Subscription::interrupted(error),
				};
				// Signaling readiness is not part of the snapshot; offers arrive once it binds.
				if let Err(error) = service.activate().await {
					return Subscription::interrupted(redacted(error));
				}
				let listener = match service.lock().subscribe() {
					Ok(listener) => listener,
					Err(error) => return Subscription::interrupted(redacted(error)),
				};
				Subscription::new(listener.map(|item| item.map_err(redacted)))
			})
			.await
	}
	async fn create_session(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaCreateSessionRequest,
	) -> std::result::Result<
		wire::HostMediaCreateSessionResponse,
		CallError<wire::HostMediaCreateSessionError>,
	> {
		version(request)
			.exec(|request| async move {
				match self
					.media_service()?
					.mutate(Mutation::Create(request))
					.await
					.map_err(redacted)?
				{
					MutationReply::Session(session) => {
						Ok(v::HostMediaCreateSessionResponse { session })
					},
					_ => Err(host_failure()),
				}
			})
			.await
	}
	async fn add_participant(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaAddParticipantRequest,
	) -> std::result::Result<
		wire::HostMediaAddParticipantResponse,
		CallError<wire::HostMediaAddParticipantError>,
	> {
		version(request)
			.exec(|request| async move {
				match self
					.media_service()?
					.mutate(Mutation::Add(request))
					.await
					.map_err(redacted)?
				{
					MutationReply::Participant(participant) => {
						Ok(v::HostMediaAddParticipantResponse { participant })
					},
					_ => Err(host_failure()),
				}
			})
			.await
	}
	async fn respond_incoming(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaRespondIncomingRequest,
	) -> std::result::Result<
		wire::HostMediaRespondIncomingResponse,
		CallError<wire::HostMediaRespondIncomingError>,
	> {
		version(request)
			.exec(|request| async move {
				let service = self.media_service()?;
				let mutation = match request.decision {
					v::MediaIncomingDecision::Refuse => {
						return service.refuse(request.incoming_id).await.map_err(redacted);
					},
					v::MediaIncomingDecision::AcceptNew { operation_id, tracks } => {
						Mutation::Accept {
							incoming_id: request.incoming_id,
							operation_id,
							session_id: None,
							tracks: Some(tracks),
						}
					},
					v::MediaIncomingDecision::AcceptExisting { operation_id, session_id } => {
						Mutation::Accept {
							incoming_id: request.incoming_id,
							operation_id,
							session_id: Some(session_id),
							tracks: None,
						}
					},
				};
				match service.mutate(mutation).await.map_err(redacted)? {
					MutationReply::Incoming(response) => Ok(response),
					_ => Err(host_failure()),
				}
			})
			.await
	}
	async fn remove_participant(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaRemoveParticipantRequest,
	) -> std::result::Result<
		wire::HostMediaRemoveParticipantResponse,
		CallError<wire::HostMediaRemoveParticipantError>,
	> {
		version(request)
			.exec(
				|request| async move { self.media_service()?.remove(request).await.map_err(redacted) },
			)
			.await
	}
	async fn set_local_tracks(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaSetLocalTracksRequest,
	) -> std::result::Result<
		wire::HostMediaSetLocalTracksResponse,
		CallError<wire::HostMediaSetLocalTracksError>,
	> {
		version(request)
			.exec(|request| async move {
				match self
					.media_service()?
					.mutate(Mutation::Tracks(request))
					.await
					.map_err(redacted)?
				{
					MutationReply::Session(session) => {
						Ok(v::HostMediaSetLocalTracksResponse { session })
					},
					_ => Err(host_failure()),
				}
			})
			.await
	}
	async fn set_surfaces(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaSetSurfacesRequest,
	) -> std::result::Result<
		wire::HostMediaSetSurfacesResponse,
		CallError<wire::HostMediaSetSurfacesError>,
	> {
		version(request)
			.exec(|request| async move {
				self.media_service()?.set_surfaces(request).await.map_err(redacted)
			})
			.await
	}
	async fn end_session(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaEndSessionRequest,
	) -> std::result::Result<
		wire::HostMediaEndSessionResponse,
		CallError<wire::HostMediaEndSessionError>,
	> {
		version(request)
			.exec(|request| async move {
				self.media_service()?.end_session(request).await.map_err(redacted)
			})
			.await
	}
	async fn get_operation(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaGetOperationRequest,
	) -> std::result::Result<
		wire::HostMediaGetOperationResponse,
		CallError<wire::HostMediaGetOperationError>,
	> {
		version(request)
			.exec(|request| async move {
				self.media_service()?.operation(request.operation_id).await.map_err(redacted)
			})
			.await
	}
	async fn cancel_operation(
		&self,
		_cx: &CallContext,
		request: wire::HostMediaCancelOperationRequest,
	) -> std::result::Result<
		wire::HostMediaCancelOperationResponse,
		CallError<wire::HostMediaCancelOperationError>,
	> {
		version(request)
			.exec(|request| async move {
				self.media_service()?
					.cancel_operation(request.operation_id)
					.await
					.map_err(redacted)
			})
			.await
	}
}

#[cfg(test)]
mod tests;
