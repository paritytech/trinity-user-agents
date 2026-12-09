//! Host-private certified Media endpoints over the existing Statement Store.
//! Runtime keys and replay admission survive transport reconnects, not runtimes.

use std::{
	collections::{BTreeMap, VecDeque},
	pin::Pin,
	sync::{Arc, Mutex},
	task::{Context, Poll},
	time::Duration,
};

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use futures::{
	FutureExt, Stream, StreamExt, pin_mut, select_biased, stream::BoxStream, task::AtomicWaker,
};
use parity_scale_codec::{Compact, Decode, Encode};
use serde_json::Value;
use subxt_rpcs::{RpcClient, client::RpcSubscription};
use truapi::{CallContext, CancellationReason, CancellationToken};
use zeroize::Zeroizing;

use super::{
	AuthoritySession, RuntimeServices,
	authority::{AuthorityError, StatementStoreAllowanceKey, media_statement_fields, sign_media_fields},
	media_identity::{MediaAuthority, canonical_product},
	statement_allowance::rpc::RpcClient as AllowanceRpc,
	statement_store_rpc,
};
use crate::{
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::{
		media_protocol::{
			EffectiveClock, MAX_ADVERTISEMENT_BYTES, MAX_ADVERTISEMENT_LIFETIME, MAX_PACKET_BYTES,
			MAX_PACKET_LIFETIME, MediaIdentity, MediaProtocolError, RuntimeSecrets,
			VerifiedAdvertisement, advertisement_topic, decode_advertisement, inbox_topic,
			open_packet, seal_packet,
		},
		statement_store::{
			NewStatements, decode_signed_statement, decode_verified_statement_data,
			parse_new_statements_result,
		},
	},
	unix_time::current_unix_secs,
};
use crate::platform::ProductContext;

const CALL_BUDGET: Duration = Duration::from_secs(5);
const RECONNECT_BUDGET: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_secs(1);
// A fresh paired identity needs six serial registrations: the initial grant
// and five increases. Allow 40 seconds each plus a minute for slower settlement
// and quota reads. Incoming calls still use existing capacity only.
pub(super) const CALL_ALLOWANCE_BUDGET: Duration = Duration::from_secs(300);
// V1 uses ten statements on the originating side of one link, including its
// six late ICE candidates and teardown. The bootstrap advertisement uses a
// different proof. Keep another grant's worth of headroom.
const CALL_STATEMENT_COUNT: u32 = 12;
const CALL_STATEMENT_BYTES: u32 = 128 * 1024;
const MAX_ALLOWANCE_INCREASES: usize = 6;
const ALLOWANCE_STORAGE_PREFIX: &[u8; 21] = b":statement_allowance:";
const RENEW_AFTER: u64 = 300;
// One full Statement Store page of messages always fits an empty queue; the
// headroom holds the Ready/Reconnecting events a slow consumer can accumulate.
const MESSAGE_CAPACITY: usize = PAGE_CAPACITY;
const EVENT_CAPACITY: usize = MESSAGE_CAPACITY + 16;
const REPLAY_CAPACITY: usize = 16_384;
const ENDPOINT_CAPACITY: usize = 32;
const PAGE_CAPACITY: usize = 256;
const PAGE_BYTES: usize = 4 * 1024 * 1024;
const LOOKUP_PAGE_CAPACITY: usize = 128;
const LOOKUP_STATEMENT_CAPACITY: usize = 4096;
// The four outer fields are proof, expiry, the full topic, and opaque data.
const STATEMENT_OVERHEAD: usize = 512;

/// Request-id prefix of advertisement lookups. Each lookup opens its own
/// People-chain connection and every request on it carries this prefix, so a
/// host whose statement backend serves no stored statements (a light client
/// that only relays future gossip) can route exactly these snapshots to a
/// statement store that keeps them. The core still verifies every returned
/// statement and advertisement signature; a host that does nothing forwards
/// them like any other request.
pub(crate) const ADVERTISEMENT_LOOKUP_REQUEST_ID_PREFIX: &str =
	"truapi:media-advertisement-lookup:";

type Result<T, E = MediaSignalingError> = std::result::Result<T, E>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum MediaSignalingError {
	#[error("media authority is not connected")]
	NotConnected,
	#[error("media signaling is closed")]
	Closed,
	#[error("invalid media peer")]
	InvalidPeer,
	#[error("media signaling timed out")]
	TimedOut,
	#[error("media signaling capacity exhausted")]
	Overflow,
	#[error("media signaling unavailable")]
	Unavailable,
	#[error("calling needs permission")]
	PermissionRequired,
	#[error("media signaling capacity is insufficient to answer")]
	InsufficientIncomingCapacity,
}

// Deliberately neither Debug nor Clone: plaintext is private and moved once.
pub(super) struct AuthenticatedMediaMessage {
	pub sender: VerifiedAdvertisement,
	pub expires_at: u64,
	pub plaintext: Zeroizing<Vec<u8>>,
}

pub(super) enum MediaSignalingEvent {
	Message(Box<AuthenticatedMediaMessage>),
	Reconnecting,
	Ready,
}

pub(super) struct MediaSignaling {
	inner: Arc<Inner>,
}

#[derive(Clone)]
struct Connection {
	rpc: RpcClient,
	failed: CancellationToken,
}

struct Live {
	secrets: RuntimeSecrets,
	advertisement: Option<VerifiedAdvertisement>,
	advertised_statement: Option<Arc<[u8]>>,
	allowance: Option<PreparedAllowance>,
	connection: Option<Connection>,
	clock: EffectiveClock,
	// Only certificate renewals; never redirect an established endpoint/key.
	recipient_certificates: Vec<VerifiedAdvertisement>,
}

struct PreparedAllowance {
	key: StatementStoreAllowanceKey,
	checked_at: Instant,
}

struct State {
	live: Option<Live>,
	events: VecDeque<MediaSignalingEvent>,
	terminal: Option<MediaSignalingError>,
}

struct Inner {
	services: Arc<RuntimeServices>,
	authority: Arc<dyn MediaAuthority>,
	session: AuthoritySession,
	identity: MediaIdentity,
	origin: Instant,
	closed: CancellationToken,
	state: Mutex<State>,
	event_waker: AtomicWaker,
	// A lookup holds a temporary subscription and at most 32 certificates.
	// Serialize snapshots within each caller's cancellation/deadline budget.
	lookup_gate: futures::lock::Mutex<()>,
	allowance_gate: futures::lock::Mutex<()>,
}

impl MediaSignaling {
	pub(super) async fn start(
		services: Arc<RuntimeServices>,
		authority: Arc<dyn MediaAuthority>,
		session: AuthoritySession,
		identity: MediaIdentity,
		cx: &CallContext,
	) -> Result<(Arc<Self>, BoxStream<'static, Result<MediaSignalingEvent>>)> {
		if identity.network != services.statement_store.genesis_hash() {
			return Err(MediaSignalingError::InvalidPeer);
		}
		advertisement_topic(&identity).map_err(|_| MediaSignalingError::InvalidPeer)?;
		let secrets = RuntimeSecrets::generate(identity.clone(), REPLAY_CAPACITY)
			.map_err(|_| MediaSignalingError::Unavailable)?;
		let inner = Inner::new(services, authority, session, identity, secrets);
		// This owner closes even if startup's future is dropped at any await.
		let owner = Arc::new(Self { inner: inner.clone() });
		let changes = inner.authority.session_state().subscribe();
		inner.ensure_current()?;
		let watcher = inner.clone();
		inner.services.spawner.spawn(Box::pin(async move {
			watcher.watch_authority(changes).await;
		}));
		let (connection, subscription) = inner
			.bounded(cx, CALL_BUDGET, |operation| async {
				let advertisement = inner.certify(operation).await?;
				let connection = inner.connect().await?;
				let topic =
					inbox_topic(&inner.identity, &advertisement.advertisement().fields.endpoint_id)
						.map_err(|_| MediaSignalingError::Unavailable)?;
				// No advertisement is visible before its receiving inbox exists.
				let subscription =
					statement_store_rpc::subscribe_match_all(&connection.rpc, &[topic])
						.await
						.map_err(|_| MediaSignalingError::Unavailable)?;
				let statement = inner.sign_advertisement(&advertisement)?;
				inner.submit(&connection, &statement).await?;
				inner.install(&connection, advertisement, statement)?;
				Ok((connection, subscription))
			})
			.await?;
		inner.emit(MediaSignalingEvent::Ready)?;
		let driver = inner.clone();
		inner.services.spawner.spawn(Box::pin(async move {
			let result = driver.drive(connection, subscription).await;
			driver.terminate(result.err().unwrap_or(MediaSignalingError::Closed));
		}));
		let events = Box::pin(EventStream { inner, ended: false });
		Ok((owner, events))
	}

	/// Connected endpoint without a transport, for service tests that
	/// deliver already-authenticated messages directly.
	#[cfg(test)]
	pub(super) fn connected_for_test(
		services: Arc<RuntimeServices>,
		authority: Arc<dyn MediaAuthority>,
		session: AuthoritySession,
		identity: MediaIdentity,
		advertisement: VerifiedAdvertisement,
	) -> (Arc<Self>, BoxStream<'static, Result<MediaSignalingEvent>>) {
		let secrets = RuntimeSecrets::generate(identity.clone(), REPLAY_CAPACITY)
			.expect("test secrets generate");
		let inner = Inner::new(services, authority, session, identity, secrets);
		{
			let mut state = inner.state.lock().expect("media signaling state poisoned");
			let live = state.live.as_mut().expect("new endpoint is live");
			live.advertisement = Some(advertisement);
			let key = schnorrkel::MiniSecretKey::from_bytes(&[19; 32]).unwrap()
				.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
			live.allowance = Some(PreparedAllowance {
				key: StatementStoreAllowanceKey::from_secret_bytes(key.secret.to_bytes().to_vec()).unwrap(),
				checked_at: Instant::now(),
			});
		}
		let owner = Arc::new(Self { inner: inner.clone() });
		(owner, Box::pin(EventStream { inner, ended: false }))
	}

	#[cfg(test)]
	pub(super) fn deliver_for_test(&self, message: AuthenticatedMediaMessage) -> Result<()> {
		self.inner.emit(MediaSignalingEvent::Message(Box::new(message)))
	}

	pub(super) fn advertisement(&self) -> Result<VerifiedAdvertisement> {
		self.inner.with_live(|live, now| {
			let advertisement =
				live.advertisement.as_ref().ok_or(MediaSignalingError::NotConnected)?;
			if advertisement.advertisement().fields.expires_at <= now {
				return Err(MediaSignalingError::TimedOut);
			}
			Ok(advertisement.clone())
		})
	}

	pub(super) fn now(&self) -> Result<u64> {
		self.inner.with_live(|_, now| Ok(now))
	}

	/// Paired hosts reserve the product quota for packets after scoped Calling
	/// consent. Both roles discover endpoints through the bootstrap proof, and a
	/// wallet-local host continues to sign packets with its identity allowance.
	pub(super) async fn prepare_calling(&self, cx: &CallContext, revision: u64) -> Result<()> {
		self.check_calling_allowance(cx, revision, true).await
	}

	/// Answer with existing capacity only; never queue behind wallet reviews.
	pub(super) async fn require_calling(&self, cx: &CallContext, revision: u64) -> Result<()> {
		self.check_calling_allowance(cx, revision, false).await
	}

	async fn check_calling_allowance(&self, cx: &CallContext, revision: u64, allow_increase: bool) -> Result<()> {
		let inner = &self.inner;
		let budget = if allow_increase { CALL_ALLOWANCE_BUDGET } else { CALL_BUDGET };
		inner.bounded(cx, budget, |operation| async move {
			let _allowance = if allow_increase {
				inner.allowance_gate.lock().await
			} else {
				inner.allowance_gate.try_lock().ok_or(MediaSignalingError::InsufficientIncomingCapacity)?
			};
			let check_permission = || {
				if inner.services.media_permission_revision() == revision {
					Ok(())
				} else {
					Err(MediaSignalingError::PermissionRequired)
				}
			};
			check_permission()?;
			if inner.authority.uses_identity_signer() {
				return Ok(());
			}
			let needs_read = inner.with_live(|live, _| match &live.allowance {
				Some(grant) if grant.checked_at.elapsed() < Duration::from_secs(MAX_PACKET_LIFETIME) =>
					Ok(None),
				grant => Ok(Some(grant.as_ref().map(|grant| grant.key.clone()))),
			})?;
			let Some(existing) = needs_read else { return Ok(()); };
			let product = ProductContext::new(
				canonical_product(&inner.identity.product_id)
					.map_err(|_| MediaSignalingError::InvalidPeer)?,
			);
			let key = inner.provision_calling(&operation, &product, existing, allow_increase, &check_permission).await?;
			let _permission = inner.services.media_permission_gate.lock().await;
			check_permission()?;
			inner.with_live(|live, _| {
				live.allowance = Some(PreparedAllowance { key, checked_at: Instant::now() });
				Ok(())
			})
		}).await.map_err(|error| match error {
			MediaSignalingError::TimedOut if allow_increase => MediaSignalingError::PermissionRequired,
			MediaSignalingError::TimedOut => MediaSignalingError::InsufficientIncomingCapacity,
			error => error,
		})
	}

	pub(super) fn revoke_calling(&self) {
		if let Some(live) = self.inner.state.lock().expect("media signaling state poisoned").live.as_mut() {
			live.allowance = None;
		}
	}

	pub(super) async fn lookup(
		&self,
		peer: &MediaIdentity,
		cx: &CallContext,
	) -> Result<Vec<VerifiedAdvertisement>> {
		self.inner
			.bounded(cx, CALL_BUDGET, |_| async {
				let _guard = self.inner.lookup_gate.lock().await;
				self.lookup_snapshot(peer).await
			})
			.await
	}

	// The caller owns lookup_gate and its single encompassing deadline.
	async fn lookup_snapshot(&self, peer: &MediaIdentity) -> Result<Vec<VerifiedAdvertisement>> {
		if peer.network != self.inner.identity.network ||
			peer.product_id != self.inner.identity.product_id
		{
			return Err(MediaSignalingError::InvalidPeer);
		}
		let topic = advertisement_topic(peer).map_err(|_| MediaSignalingError::InvalidPeer)?;
		let own_endpoint = self.inner.with_live(|live, _| {
			Ok(live
				.advertisement
				.as_ref()
				.ok_or(MediaSignalingError::NotConnected)?
				.advertisement()
				.fields
				.endpoint_id)
		})?;
		// A lookup connection of its own: dropping it on cancellation,
		// overflow or timeout also ends a subscription whose ID never
		// arrived, without retiring the inbox connection.
		let rpc = self
			.inner
			.services
			.statement_store
			.client_with_request_id_prefix(
				"media-advertisement-lookup",
				ADVERTISEMENT_LOOKUP_REQUEST_ID_PREFIX,
			)
			.await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		self.inner.ensure_current()?;
		let mut subscription = statement_store_rpc::subscribe_match_all(&rpc, &[topic])
			.await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		let mut endpoints: BTreeMap<[u8; 32], VerifiedAdvertisement> = BTreeMap::new();
		let mut count = 0usize;
		for _ in 0..LOOKUP_PAGE_CAPACITY {
			let value = subscription
				.next()
				.await
				.ok_or(MediaSignalingError::Unavailable)?
				.map_err(|_| MediaSignalingError::Unavailable)?;
			let Some(page) = bounded_page(value, MAX_ADVERTISEMENT_BYTES)? else { continue };
			count =
				count.checked_add(page.statements.len()).ok_or(MediaSignalingError::Overflow)?;
			if count > LOOKUP_STATEMENT_CAPACITY {
				return Err(MediaSignalingError::Overflow);
			}
			let now = self.now()?;
			for statement in page.statements {
				let Some((data, expiry)) =
					verified_payload(&statement, &topic, MAX_ADVERTISEMENT_BYTES, now)
				else {
					continue;
				};
				let Ok(advertisement) = decode_advertisement(&data, peer, now) else { continue };
				let fields = &advertisement.advertisement().fields;
				if fields.endpoint_id == own_endpoint ||
					fields.expires_at <= now ||
					expiry != fields.expires_at
				{
					continue;
				}
				if let Some(old) = endpoints.get(&fields.endpoint_id) {
					if old.advertisement().fields.issued_at >= fields.issued_at {
						continue;
					}
				} else if endpoints.len() >= ENDPOINT_CAPACITY {
					return Err(MediaSignalingError::Overflow);
				}
				endpoints.insert(fields.endpoint_id, advertisement);
			}
			// Remaining pages are the initial snapshot, not a live lookup.
			// Drop unsubscribes even on cancellation, overflow, or timeout.
			if page.remaining.unwrap_or(0) == 0 {
				let now = self.now()?;
				endpoints.retain(|_, advertisement| {
					advertisement.advertisement().fields.expires_at > now
				});
				return Ok(endpoints.into_values().collect());
			}
		}
		Err(MediaSignalingError::Overflow)
	}

	pub(super) async fn send(
		&self,
		recipient: &VerifiedAdvertisement,
		plaintext: &[u8],
		cx: &CallContext,
	) -> Result<()> {
		self.inner
			.bounded(cx, CALL_BUDGET, |_| async {
				let renewed;
				let recipient =
					if recipient.advertisement().fields.expires_at.saturating_sub(self.now()?) <=
						MAX_PACKET_LIFETIME
					{
						// The outer send deadline also covers gate wait, discovery and
						// final submit. There is no nested fresh five-second budget.
						renewed = self.renewed_recipient(recipient).await?;
						&renewed
					} else {
						recipient
					};
				let (connection, statement) = self.inner.with_live(|live, now| {
					let sender =
						live.advertisement.as_ref().ok_or(MediaSignalingError::NotConnected)?;
					let expiry = now
						.checked_add(MAX_PACKET_LIFETIME)
						.ok_or(MediaSignalingError::Unavailable)?
						.min(sender.advertisement().fields.expires_at)
						.min(recipient.advertisement().fields.expires_at);
					let packet =
						seal_packet(&live.secrets, sender, recipient, plaintext, now, expiry)
							.map_err(|_| MediaSignalingError::InvalidPeer)?;
					let topic = inbox_topic(
						&recipient.identity(),
						&recipient.advertisement().fields.endpoint_id,
					)
					.map_err(|_| MediaSignalingError::InvalidPeer)?;
					let statement = self.inner.sign(live.allowance.as_ref().map(|grant| &grant.key), packet, topic, expiry)?;
					Ok((live.connection.clone().ok_or(MediaSignalingError::NotConnected)?, statement))
				})?;
				self.inner.submit(&connection, &statement).await
			})
			.await
	}

	async fn renewed_recipient(
		&self,
		previous: &VerifiedAdvertisement,
	) -> Result<VerifiedAdvertisement> {
		let _guard = self.inner.lookup_gate.lock().await;
		// Recheck after acquiring the gate: concurrent sends to this endpoint
		// reuse the first completed renewal instead of opening more snapshots.
		let cached = self.inner.with_live(|live, now| {
			live.recipient_certificates.retain(|advertisement| {
				advertisement.advertisement().fields.expires_at.saturating_sub(now) >
					MAX_PACKET_LIFETIME
			});
			Ok(live
				.recipient_certificates
				.iter()
				.find(|advertisement| {
					same_endpoint(previous, advertisement) &&
						advertisement.advertisement().fields.expires_at >
							previous.advertisement().fields.expires_at
				})
				.cloned())
		})?;
		if let Some(cached) = cached {
			return Ok(cached);
		}
		let candidates = self.lookup_snapshot(&previous.identity()).await?;
		self.inner.with_live(|live, now| {
			let renewed = candidates
				.into_iter()
				.find(|advertisement| {
					let fields = &advertisement.advertisement().fields;
					same_endpoint(previous, advertisement) &&
						fields.issued_at >= previous.advertisement().fields.issued_at &&
						fields.expires_at > previous.advertisement().fields.expires_at &&
						fields.expires_at.saturating_sub(now) > MAX_PACKET_LIFETIME
				})
				.ok_or(MediaSignalingError::NotConnected)?;
			if let Some(cached) = live
				.recipient_certificates
				.iter_mut()
				.find(|advertisement| same_endpoint(&renewed, advertisement))
			{
				*cached = renewed.clone();
			} else if live.recipient_certificates.len() < ENDPOINT_CAPACITY {
				live.recipient_certificates.push(renewed.clone());
			}
			Ok(renewed)
		})
	}

	pub(super) fn close(&self) {
		self.inner.terminate(MediaSignalingError::Closed);
	}
}

impl Drop for MediaSignaling {
	fn drop(&mut self) {
		self.close();
	}
}

impl Inner {
	fn new(
		services: Arc<RuntimeServices>,
		authority: Arc<dyn MediaAuthority>,
		session: AuthoritySession,
		identity: MediaIdentity,
		secrets: RuntimeSecrets,
	) -> Arc<Self> {
		Arc::new(Self {
			services,
			authority,
			session,
			identity,
			origin: Instant::now(),
			closed: CancellationToken::default(),
			state: Mutex::new(State {
				live: Some(Live {
					secrets,
					advertisement: None,
					advertised_statement: None,
					allowance: None,
					connection: None,
					clock: EffectiveClock::new(current_unix_secs(), Duration::ZERO),
					recipient_certificates: Vec::new(),
				}),
				events: VecDeque::with_capacity(EVENT_CAPACITY),
				terminal: None,
			}),
			event_waker: AtomicWaker::new(),
			lookup_gate: futures::lock::Mutex::new(()),
			allowance_gate: futures::lock::Mutex::new(()),
		})
	}

	async fn provision_calling(
		&self,
		cx: &CallContext,
		product: &ProductContext,
		existing: Option<StatementStoreAllowanceKey>,
		allow_increase: bool,
		check_permission: impl Fn() -> Result<()>,
	) -> Result<StatementStoreAllowanceKey> {
		check_permission()?;
		let key = match existing {
			Some(key) => key,
			None if allow_increase =>
				self.request_calling_allowance(cx, product, OnExistingAllowancePolicy::Ignore).await?,
			None => self.authority.kept_statement_allowance(&self.session, product).await
				.map_err(allowance_error)?.ok_or(MediaSignalingError::InsufficientIncomingCapacity)?,
		};
		let client = self.services.statement_store.chain_client("Media signaling allowance").await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		let rpc = client.rpc();
		let mut capacity = allowance_capacity(rpc, &key.public_key).await?;
		if !allow_increase && !fits_call(capacity) {
			return Err(MediaSignalingError::InsufficientIncomingCapacity);
		}
		for _ in 0..MAX_ALLOWANCE_INCREASES {
			if fits_call(capacity) {
				return Ok(key);
			}
			check_permission()?;
			let increased = self.request_calling_allowance(cx, product, OnExistingAllowancePolicy::Increase).await?;
			if increased.public_key != key.public_key {
				return Err(MediaSignalingError::PermissionRequired);
			}
			let next = allowance_capacity(rpc, &key.public_key).await?;
			// A review that did not add capacity cannot be retried as another
			// increase: the transaction may already have spent a slot.
			if next.0 <= capacity.0 || next.1 <= capacity.1 {
				return Err(MediaSignalingError::PermissionRequired);
			}
			capacity = next;
		}
		if fits_call(capacity) { Ok(key) } else { Err(MediaSignalingError::PermissionRequired) }
	}

	async fn request_calling_allowance(
		&self,
		cx: &CallContext,
		product: &ProductContext,
		policy: OnExistingAllowancePolicy,
	) -> Result<StatementStoreAllowanceKey> {
		self.authority.statement_allowance(cx, &self.session, product, policy).await.map_err(allowance_error)
	}

	fn ensure_current(&self) -> Result<()> {
		if let Some(error) = self.state.lock().expect("media signaling state poisoned").terminal {
			return Err(error);
		}
		let valid = self.authority.current_session().is_some_and(|current| {
			super::media_identity::same_session(&current, &self.session)
		});
		if !valid {
			self.terminate(MediaSignalingError::NotConnected);
			return Err(MediaSignalingError::NotConnected);
		}
		Ok(())
	}

	fn terminal(&self) -> MediaSignalingError {
		self.state
			.lock()
			.expect("media signaling state poisoned")
			.terminal
			.unwrap_or(MediaSignalingError::Closed)
	}

	fn with_live<T>(&self, action: impl FnOnce(&mut Live, u64) -> Result<T>) -> Result<T> {
		self.ensure_current()?;
		let mut state = self.state.lock().expect("media signaling state poisoned");
		let error = state.terminal.unwrap_or(MediaSignalingError::Closed);
		let live = state.live.as_mut().ok_or(error)?;
		let now = live
			.clock
			.now(current_unix_secs(), self.origin.elapsed())
			.map_err(|_| MediaSignalingError::Unavailable)?;
		action(live, now)
	}

	fn terminate(&self, error: MediaSignalingError) {
		let released = {
			let mut state = self.state.lock().expect("media signaling state poisoned");
			if state.terminal.is_some() {
				return;
			}
			// Fence first. Drop RPC handles outside the lock: their cleanup
			// can invoke executor wakers, including an inline host executor.
			state.terminal = Some(error);
			(state.live.take(), std::mem::take(&mut state.events))
		};
		self.closed.cancel();
		drop(released);
		self.event_waker.wake();
	}

	fn emit(&self, event: MediaSignalingEvent) -> Result<()> {
		self.ensure_current()?;
		let mut state = self.state.lock().expect("media signaling state poisoned");
		if let Some(error) = state.terminal {
			return Err(error);
		}
		if state.events.len() >= EVENT_CAPACITY {
			drop(state);
			self.terminate(MediaSignalingError::Overflow);
			return Err(MediaSignalingError::Overflow);
		}
		state.events.push_back(event);
		drop(state);
		self.event_waker.wake();
		Ok(())
	}

	async fn bounded<T, F, Fut>(
		&self,
		caller: &CallContext,
		budget: Duration,
		action: F,
	) -> Result<T>
	where
		F: FnOnce(CallContext) -> Fut,
		Fut: Future<Output = Result<T>>,
	{
		self.ensure_current()?;
		let duration = caller.timeout().unwrap_or(budget).min(budget);
		let cancellation = CancellationToken::default();
		let _cancel_on_drop = CancelOnDrop(cancellation.clone());
		let mut operation = CallContext::with_parts(caller.request_id().to_owned(), cancellation);
		operation.set_timeout(duration);
		let call = action(operation).fuse();
		let cancelled = caller.cancel().cancelled().fuse();
		let closed = self.closed.cancelled().fuse();
		let deadline = futures_timer::Delay::new(duration).fuse();
		pin_mut!(call, cancelled, closed, deadline);
		let result = select_biased! {
			_ = closed => Err(self.terminal()),
			reason = cancelled => Err(match reason {
				CancellationReason::TimedOut { .. } => MediaSignalingError::TimedOut,
				_ => MediaSignalingError::Closed,
			}),
			_ = deadline => Err(MediaSignalingError::TimedOut),
			result = call => result,
		};
		self.ensure_current()?;
		result
	}

	async fn watch_authority(
		self: Arc<Self>,
		mut changes: BoxStream<
			'static,
			truapi::versioned::account::HostAccountConnectionStatusSubscribeItem,
		>,
	) {
		loop {
			let changed = changes.next().fuse();
			let closed = self.closed.cancelled().fuse();
			// Signing-host activation generations can change without changing
			// the outward connected/disconnected shape. Check those as well.
			let tick = futures_timer::Delay::new(RETRY_DELAY).fuse();
			pin_mut!(changed, closed, tick);
			select_biased! {
				_ = closed => return,
				event = changed => {
					if event.is_none() || matches!(event, Some(truapi::versioned::account::HostAccountConnectionStatusSubscribeItem::V1(truapi::v01::HostAccountConnectionStatusSubscribeItem::Disconnected))) {
						self.terminate(MediaSignalingError::NotConnected);
						return;
					}
				},
				_ = tick => {},
			}
			if self.ensure_current().is_err() {
				return;
			}
		}
	}

	async fn certify(&self, cx: CallContext) -> Result<VerifiedAdvertisement> {
		let unsigned = self.with_live(|live, now| {
			let expiry = now
				.checked_add(MAX_ADVERTISEMENT_LIFETIME)
				.ok_or(MediaSignalingError::Unavailable)?;
			live.secrets
				.unsigned_advertisement(now, expiry)
				.map_err(|_| MediaSignalingError::Unavailable)
		})?;
		let signature = self
			.authority
			.certify_media_endpoint(&cx, &self.session, unsigned.clone())
			.await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		self.with_live(|_, now| {
			unsigned
				.authenticate(signature, now)
				.map_err(|_| MediaSignalingError::Unavailable)
		})
	}

	async fn connect(&self) -> Result<Connection> {
		self.ensure_current()?;
		let rpc = self
			.services
			.statement_store
			.client("media-signaling")
			.await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		self.ensure_current()?;
		Ok(Connection { rpc, failed: CancellationToken::default() })
	}

	fn sign(
		&self,
		allowance: Option<&StatementStoreAllowanceKey>,
		payload: Vec<u8>,
		topic: [u8; 32],
		expiry: u64,
	) -> Result<Vec<u8>> {
		let statement = match allowance {
			Some(key) => media_statement_fields(payload, vec![topic], expiry)
				.and_then(|fields| sign_media_fields(*key.as_secret_bytes(), key.public_key, fields)),
			// Before Calling consent the bootstrap advertisement and the
			// existing best-effort refusal path do not request a product grant.
			None => self.authority.sign_media_statement(&self.session, payload, vec![topic], expiry),
		};
		statement.map_err(|_| MediaSignalingError::Unavailable)
	}

	async fn submit(&self, connection: &Connection, statement: &[u8]) -> Result<()> {
		self.ensure_current()?;
		if connection.failed.is_cancelled() {
			return Err(MediaSignalingError::NotConnected);
		}
		// Only new/known acknowledgements succeed; no allowance acquisition,
		// SSO retry helper, fire-and-forget submit, or product permission path.
		// A cancelled in-flight request must not leave a pending request on a
		// reused client forever. Retire that transport, retaining the key epoch.
		let mut pending = FailConnectionOnDrop(Some(connection.failed.clone()));
		if statement_store_rpc::submit(&connection.rpc, statement).await.is_err() {
			connection.failed.cancel();
			return Err(MediaSignalingError::Unavailable);
		}
		pending.0.take();
		self.ensure_current()
	}

	fn sign_advertisement(&self, advertisement: &VerifiedAdvertisement) -> Result<Arc<[u8]>> {
		let topic = advertisement_topic(&self.identity)
			.map_err(|_| MediaSignalingError::Unavailable)?;
		self.sign(
			None,
			advertisement.advertisement().encode(),
			topic,
			advertisement.advertisement().fields.expires_at,
		).map(Into::into)
	}

	fn install(&self, connection: &Connection, advertisement: VerifiedAdvertisement, statement: Arc<[u8]>) -> Result<()> {
		self.with_live(|live, now| {
			if advertisement.advertisement().fields.expires_at <= now {
				return Err(MediaSignalingError::TimedOut);
			}
			live.advertisement = Some(advertisement);
			live.advertised_statement = Some(statement);
			live.connection = Some(connection.clone());
			Ok(())
		})
	}

	fn receive(&self, value: Value) -> Result<()> {
		let Some(page) = bounded_page(value, MAX_PACKET_BYTES)? else { return Ok(()) };
		for statement in page.statements {
			// Overflow ends the endpoint and every call on it. Leave messages a
			// lagging consumer has no room for unadmitted, as if lost in transit:
			// replay records only admitted packets, so a later delivery succeeds.
			if self.state.lock().expect("media signaling state poisoned").events.len() >=
				MESSAGE_CAPACITY
			{
				break;
			}
			let message = self.with_live(|live, now| {
				let advertisement =
					live.advertisement.as_ref().ok_or(MediaSignalingError::NotConnected)?;
				let topic =
					inbox_topic(&self.identity, &advertisement.advertisement().fields.endpoint_id)
						.map_err(|_| MediaSignalingError::Unavailable)?;
				let Some((data, expiry)) =
					verified_payload(&statement, &topic, MAX_PACKET_BYTES, now)
				else {
					return Ok(None);
				};
				let Ok(packet) = open_packet(&live.secrets, advertisement, &data, now) else {
					return Ok(None);
				};
				if expiry != packet.expires_at() {
					return Ok(None);
				}
				match live.secrets.admit_replay(&packet, now) {
					Ok(()) => {},
					Err(MediaProtocolError::Replay) => return Ok(None),
					Err(MediaProtocolError::ReplayFull) => {
						return Err(MediaSignalingError::Overflow);
					},
					Err(_) => return Err(MediaSignalingError::Unavailable),
				}
				let (sender, _message_id, expires_at, plaintext) = packet.into_parts();
				Ok(Some(AuthenticatedMediaMessage { sender, expires_at, plaintext }))
			})?;
			if let Some(message) = message {
				self.emit(MediaSignalingEvent::Message(Box::new(message)))?;
			}
		}
		Ok(())
	}

	async fn drive(
		&self,
		mut connection: Connection,
		mut subscription: RpcSubscription<Value>,
	) -> Result<()> {
		let mut maintenance = futures_timer::Delay::new(RETRY_DELAY);
		loop {
			let step = {
				let item = subscription.next().fuse();
				let closed = self.closed.cancelled().fuse();
				let failed = connection.failed.cancelled().fuse();
				let tick = (&mut maintenance).fuse();
				pin_mut!(item, closed, failed, tick);
				select_biased! {
					_ = closed => return Err(self.terminal()),
					_ = failed => DriverStep::Reconnect,
					_ = tick => DriverStep::Maintenance,
					value = item => match value {
						Some(Ok(value)) => DriverStep::Message(value),
						Some(Err(_)) | None => DriverStep::Reconnect,
					},
				}
			};
			let reconnect = match step {
				DriverStep::Message(value) => {
					self.receive(value)?;
					false
				},
				DriverStep::Maintenance => {
					maintenance.reset(RETRY_DELAY);
					let renew = self.with_live(|live, now| {
						let advertisement =
							live.advertisement.as_ref().ok_or(MediaSignalingError::NotConnected)?;
						Ok(now.saturating_sub(advertisement.advertisement().fields.issued_at) >=
							RENEW_AFTER)
					})?;
					if renew {
						let result = self
							.bounded(&CallContext::default(), CALL_BUDGET, |cx| async {
								let advertisement = self.certify(cx).await?;
								let statement = self.sign_advertisement(&advertisement)?;
								self.submit(&connection, &statement).await?;
								self.install(&connection, advertisement, statement)
							})
							.await;
						if result.is_err() {
							self.ensure_current()?;
							connection.failed.cancel();
						}
					}
					connection.failed.is_cancelled()
				},
				DriverStep::Reconnect => true,
			};
			if reconnect {
				// End the old inbox before opening the replacement. Keys,
				// certificate and replay records remain inside the same Live.
				drop(subscription);
				self.with_live(|live, _| {
					live.connection = None;
					Ok(())
				})?;
				self.emit(MediaSignalingEvent::Reconnecting)?;
				(connection, subscription) = self.reconnect().await?;
				self.emit(MediaSignalingEvent::Ready)?;
				maintenance.reset(RETRY_DELAY);
			}
		}
	}

	async fn reconnect(&self) -> Result<(Connection, RpcSubscription<Value>)> {
		self.bounded(&CallContext::default(), RECONNECT_BUDGET, |_| async {
			loop {
				let attempt = self
					.bounded(&CallContext::default(), CALL_BUDGET, |cx| async {
						let cached = self.with_live(|live, now| {
							Ok(live.advertisement.as_ref().zip(live.advertised_statement.as_ref())
								.filter(|(advertisement, _)| now.saturating_sub(
									advertisement.advertisement().fields.issued_at,
								) < RENEW_AFTER && advertisement.advertisement().fields.expires_at > now)
								.map(|(advertisement, statement)| (advertisement.clone(), statement.clone())))
						})?;
						let (advertisement, statement) = match cached {
							// Sr25519 proof bytes are randomized. Retrying the exact
							// statement is Known, rather than a lower/equal priority insert.
							Some(published) => published,
							None => {
								let advertisement = self.certify(cx).await?;
								let statement = self.sign_advertisement(&advertisement)?;
								(advertisement, statement)
							}
						};
						let connection = self.connect().await?;
						let topic = inbox_topic(
							&self.identity,
							&advertisement.advertisement().fields.endpoint_id,
						)
						.map_err(|_| MediaSignalingError::Unavailable)?;
						let subscription =
							statement_store_rpc::subscribe_match_all(&connection.rpc, &[topic])
								.await
								.map_err(|_| MediaSignalingError::Unavailable)?;
						self.submit(&connection, &statement).await?;
						self.install(&connection, advertisement, statement)?;
						Ok((connection, subscription))
					})
					.await;
				if let Ok(connected) = attempt {
					return Ok(connected);
				}
				self.ensure_current()?;
				futures_timer::Delay::new(RETRY_DELAY).await;
			}
		})
		.await
	}
}

fn allowance_error(error: AuthorityError) -> MediaSignalingError {
	match error {
		AuthorityError::Rejected | AuthorityError::Cancelled(_) |
		AuthorityError::Unavailable { .. } | AuthorityError::ConfirmationFailed(_) =>
			MediaSignalingError::PermissionRequired,
		AuthorityError::Disconnected => MediaSignalingError::NotConnected,
		_ => MediaSignalingError::Unavailable,
	}
}

async fn allowance_capacity(rpc: &AllowanceRpc, account: &[u8; 32]) -> Result<(u32, u32)> {
	let mut key = [0u8; ALLOWANCE_STORAGE_PREFIX.len() + 32];
	key[..ALLOWANCE_STORAGE_PREFIX.len()].copy_from_slice(ALLOWANCE_STORAGE_PREFIX);
	key[ALLOWANCE_STORAGE_PREFIX.len()..].copy_from_slice(account);
	let bytes = rpc.get_storage(&key).await.map_err(|_| MediaSignalingError::Unavailable)?;
	let Some(bytes) = bytes else { return Ok((0, 0)); };
	let mut input = bytes.as_slice();
	let total = <(u32, u32)>::decode(&mut input).map_err(|_| MediaSignalingError::Unavailable)?;
	if input.is_empty() { Ok(total) } else { Err(MediaSignalingError::Unavailable) }
}

fn fits_call((count, bytes): (u32, u32)) -> bool {
	count >= CALL_STATEMENT_COUNT && bytes >= CALL_STATEMENT_BYTES
}

enum DriverStep {
	Message(Value),
	Maintenance,
	Reconnect,
}

struct FailConnectionOnDrop(Option<CancellationToken>);

impl Drop for FailConnectionOnDrop {
	fn drop(&mut self) {
		if let Some(failed) = self.0.take() {
			failed.cancel();
		}
	}
}

struct CancelOnDrop(CancellationToken);

impl Drop for CancelOnDrop {
	fn drop(&mut self) {
		self.0.cancel();
	}
}

struct EventStream {
	inner: Arc<Inner>,
	ended: bool,
}

impl Stream for EventStream {
	type Item = Result<MediaSignalingEvent>;

	fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
		let this = self.get_mut();
		if this.ended {
			return Poll::Ready(None);
		}
		this.inner.event_waker.register(cx.waker());
		// Do not deliver an already queued plaintext after authority loss.
		let _ = this.inner.ensure_current();
		let mut state = this.inner.state.lock().expect("media signaling state poisoned");
		if let Some(error) = state.terminal {
			this.ended = true;
			return Poll::Ready(Some(Err(error)));
		}
		match state.events.pop_front() {
			Some(event) => Poll::Ready(Some(Ok(event))),
			None => Poll::Pending,
		}
	}
}

impl Drop for EventStream {
	fn drop(&mut self) {
		self.inner.terminate(MediaSignalingError::Closed);
	}
}

// Bound the existing RPC parser before it decodes hex or allocates statement
// vectors. Invalid individual entries must not suppress valid siblings.
fn bounded_page(mut value: Value, payload_limit: usize) -> Result<Option<NewStatements>> {
	if value.get("event").and_then(Value::as_str) != Some("newStatements") {
		return Ok(None);
	}
	let Some(statements) = value
		.get_mut("data")
		.and_then(|data| data.get_mut("statements"))
		.and_then(Value::as_array_mut)
	else {
		return Ok(None);
	};
	if statements.len() > PAGE_CAPACITY {
		return Err(MediaSignalingError::Overflow);
	}
	let mut bytes = 0usize;
	statements.retain(|statement| {
		let Some(encoded) = statement.as_str() else { return false };
		let encoded = encoded.strip_prefix("0x").unwrap_or(encoded);
		if encoded.len() > (payload_limit + STATEMENT_OVERHEAD) * 2 ||
			encoded.len() % 2 != 0 ||
			!encoded.bytes().all(|byte| byte.is_ascii_hexdigit())
		{
			return false;
		}
		bytes = bytes.saturating_add(encoded.len() / 2);
		true
	});
	if bytes > PAGE_BYTES {
		return Err(MediaSignalingError::Overflow);
	}
	Ok(parse_new_statements_result(String::new(), &value).ok())
}

fn verified_payload(
	statement: &[u8],
	topic: &[u8; 32],
	limit: usize,
	now: u64,
) -> Option<(Vec<u8>, u64)> {
	if statement.len() > limit + STATEMENT_OVERHEAD {
		return None;
	}
	// Bound the field vector before the generic decoder sees its compact count.
	// No private framing: both shape and proof use the existing statement codec.
	if Compact::<u32>::decode(&mut &statement[..]).ok()?.0 != 4 {
		return None;
	}
	let shape = decode_signed_statement(statement).ok()?;
	if shape.topics.as_slice() != [*topic] ||
		shape.channel.is_some() ||
		shape.decryption_key.is_some()
	{
		return None;
	}
	let expiry = shape.expiry?;
	// The low word is the sender's store priority, not part of V1 media framing.
	if expiry >> 32 < now {
		return None;
	}
	if shape.data.as_ref()?.len() > limit {
		return None;
	}
	drop(shape);
	let verified = decode_verified_statement_data(statement, None).ok()?;
	Some((verified.data, expiry >> 32))
}

fn same_endpoint(left: &VerifiedAdvertisement, right: &VerifiedAdvertisement) -> bool {
	let left = &left.advertisement().fields;
	let right = &right.advertisement().fields;
	left.network == right.network &&
		left.product_id == right.product_id &&
		left.account == right.account &&
		left.endpoint_id == right.endpoint_id &&
		left.signing_key == right.signing_key &&
		left.encryption_key == right.encryption_key
}

#[cfg(test)]
pub(super) mod tests {
	use super::*;
	use crate::{
		host_logic::{
			media_protocol::{ACCOUNT_SIGNING_CONTEXT, UnsignedAdvertisement},
			session::SessionState,
			statement_store::{decode_signed_statement, decode_verified_statement_data},
		},
		runtime::{HostRole, pairing_host::PairingHost},
		test_support::{
			StubPlatform, new_statements_frame, runtime_config, sso_session_info,
			subscribe_ack_frame,
		},
	};
	use schnorrkel::{ExpansionMode, MiniSecretKey};
	use std::sync::atomic::{AtomicBool, Ordering};

	fn allowance(seed: u8) -> StatementStoreAllowanceKey {
		let key = MiniSecretKey::from_bytes(&[seed; 32]).unwrap()
			.expand_to_keypair(ExpansionMode::Ed25519);
		StatementStoreAllowanceKey::from_secret_bytes(key.secret.to_bytes().to_vec()).unwrap()
	}

	pub(in crate::runtime) enum Review {
		LocalWallet,
		Allow,
		SlowSettlement(Duration),
		Decline,
		PauseAfter(u32, Arc<AtomicBool>),
		Pending,
	}

	struct AllowanceAuthority {
		session: Arc<SessionState>,
		paired: StatementStoreAllowanceKey,
		product: StatementStoreAllowanceKey,
		review: Review,
		grants: Arc<Mutex<u32>>,
	}

	#[async_trait::async_trait]
	impl MediaAuthority for AllowanceAuthority {
		fn current_session(&self) -> Option<AuthoritySession> {
			self.session.current().as_ref().map(super::super::authority::authority_session)
		}

		fn session_state(&self) -> Arc<SessionState> {
			self.session.clone()
		}

		async fn product_subtree(&self, _: &CallContext, _: &AuthoritySession, _: &ProductContext)
			-> Result<[u8; 32], AuthorityError> {
			unreachable!("test starts with a certified endpoint")
		}

		async fn certify_media_endpoint(&self, _: &CallContext, _: &AuthoritySession, _: UnsignedAdvertisement)
			-> Result<[u8; 64], AuthorityError> {
			unreachable!("a reconnect must reuse the live certificate")
		}

		fn uses_identity_signer(&self) -> bool {
			matches!(self.review, Review::LocalWallet)
		}

		async fn statement_allowance(&self, cx: &CallContext, _: &AuthoritySession, product: &ProductContext, policy: OnExistingAllowancePolicy)
			-> Result<StatementStoreAllowanceKey, AuthorityError> {
			assert_eq!(product.product_id, canonical_product("vox.dot").unwrap());
			if matches!(self.review, Review::LocalWallet) {
				panic!("a local wallet needs no product allowance for calling");
			}
			// Advance simulated settlement time once per actual registration, not
			// when reusing an existing grant. No test waits on wall-clock minutes.
			let settle = |grants| {
				if let Review::SlowSettlement(delay) = self.review {
					if cx.timeout().is_some_and(|budget| delay * (grants + 1) >= budget) {
						return Err(AuthorityError::Unavailable { reason: "simulated settlement exceeded the allowance deadline".into() });
					}
				}
				Ok(())
			};
			match policy {
				OnExistingAllowancePolicy::Ignore => {
					let mut grants = self.grants.lock().unwrap();
					if *grants == 0 {
						settle(*grants)?;
						*grants = 1;
					}
				},
				OnExistingAllowancePolicy::Increase => {
					if matches!(self.review, Review::Pending) {
						return futures::future::pending().await;
					}
					let mut grants = self.grants.lock().unwrap();
					match &self.review {
						Review::Allow | Review::SlowSettlement(_) => {},
						Review::PauseAfter(count, resume) if *grants < *count || resume.load(Ordering::Acquire) => {},
						Review::Decline | Review::PauseAfter(..) => return Err(AuthorityError::Rejected),
						_ => unreachable!(),
					}
					assert!(*grants < 6, "an already sufficient grant should not be increased");
					settle(*grants)?;
					*grants += 1;
				},
			}
			Ok(self.product.clone())
		}

		async fn kept_statement_allowance(&self, _: &AuthoritySession, _: &ProductContext)
			-> Result<Option<StatementStoreAllowanceKey>, AuthorityError> {
			Ok((*self.grants.lock().unwrap() > 0).then(|| self.product.clone()))
		}

		fn sign_media_statement(&self, _: &AuthoritySession, payload: Vec<u8>, topics: Vec<[u8; 32]>, expires_at: u64)
			-> Result<Vec<u8>, AuthorityError> {
			sign_media_fields(
				*self.paired.as_secret_bytes(), self.paired.public_key,
				media_statement_fields(payload, topics, expires_at)?,
			)
		}
	}

	type Statements = Arc<Mutex<Vec<Vec<u8>>>>;

	async fn paired_endpoint(seed: u8, review: Review, statements: &Statements) -> (MediaSignaling, [u8; 32], [u8; 32]) {
		paired_endpoint_with_grants(seed, review, statements, Arc::new(Mutex::new(0))).await
	}

	async fn paired_endpoint_with_grants(
		seed: u8, review: Review, statements: &Statements, grants: Arc<Mutex<u32>>,
	) -> (MediaSignaling, [u8; 32], [u8; 32]) {
		let (config, _) = runtime_config("vox.dot");
		let paired = allowance(seed + 50);
		let product = allowance(seed + 100);
		let paired_key = paired.public_key;
		let product_key = product.public_key;
		let bootstrap_slots = if matches!(review, Review::LocalWallet) { 50 } else { 1 };
		let store = statements.clone();
		let quota = grants.clone();
		let platform = StubPlatform {
			rpc_responder: Some(Arc::new(move |request| {
				let request: Value = serde_json::from_str(request).unwrap();
				let id = request["id"].as_str().unwrap();
				match request["method"].as_str().unwrap() {
					"state_getStorage" => {
						let key = request["params"][0].as_str().unwrap();
						assert_eq!(key, format!("0x{}{}", hex::encode(ALLOWANCE_STORAGE_PREFIX), hex::encode(product_key)));
						let grants = *quota.lock().unwrap();
						let value = format!("0x{}", hex::encode((2 * grants, 51_200 * grants).encode()));
						vec![serde_json::json!({"jsonrpc": "2.0", "id": id, "result": value}).to_string()]
					},
					"statement_submit" => {
						let bytes = hex::decode(&request["params"][0].as_str().unwrap()[2..]).unwrap();
						let proof = decode_verified_statement_data(&bytes, None).unwrap();
						let mut store = store.lock().unwrap();
						let result = if store.contains(&bytes) {
							serde_json::json!({"status": "known"})
						} else if store.iter().filter(|statement| {
							decode_verified_statement_data(statement, Some(proof.signer)).is_ok()
						}).count() >= if proof.signer == paired_key { bootstrap_slots } else { 2 * *quota.lock().unwrap() as usize } {
							serde_json::json!({"status": "rejected", "reason": {"accountFull": {}}})
						} else {
							assert!(proof.signer == paired_key || proof.signer == product_key);
							store.push(bytes);
							serde_json::json!({"status": "new"})
						};
						vec![serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()]
					},
					"statement_subscribeStatement" => {
						let topic: [u8; 32] = hex::decode(&request["params"][0]["matchAll"][0].as_str().unwrap()[2..]).unwrap().try_into().unwrap();
						let matching = store.lock().unwrap().iter()
							.filter(|statement| decode_signed_statement(statement).unwrap().topics.contains(&topic))
							.cloned().collect::<Vec<_>>();
						vec![subscribe_ack_frame(id, "snapshot"), new_statements_frame("snapshot", matching)]
					},
					_ => Vec::new(),
				}
			})),
			..StubPlatform::default()
		};
		let services = RuntimeServices::new(
			Arc::new(platform), config.host.host_info.clone(), config.stack.clone(),
			crate::Spawner::for_test(),
		);
		let session = SessionState::new();
		session.set_session(sso_session_info());
		let authority = Arc::new(AllowanceAuthority { session, paired, product, review, grants });
		let (secrets, ad) = endpoint(seed, current_unix_secs());
		let authority_session = authority.current_session().unwrap();
		let inner = Inner::new(services, authority, authority_session, ad.identity(), secrets);
		let connection = inner.connect().await.unwrap();
		let statement = inner.sign_advertisement(&ad).unwrap();
		inner.submit(&connection, &statement).await.unwrap();
		inner.install(&connection, ad, statement).unwrap();
		(MediaSignaling { inner }, paired_key, product_key)
	}

	/// A scoped endpoint with the counted allowance reviewer and no prepared proof.
	pub(in crate::runtime) async fn endpoint_for_grant_test(
		review: Review,
	) -> (
		Arc<MediaSignaling>, BoxStream<'static, Result<MediaSignalingEvent>>,
		Arc<RuntimeServices>, MediaIdentity, Arc<Mutex<u32>>,
	) {
		let grants = Arc::new(Mutex::new(0));
		let (endpoint, _, _) = paired_endpoint_with_grants(1, review, &Statements::default(), grants.clone()).await;
		let events = Box::pin(EventStream { inner: endpoint.inner.clone(), ended: false });
		let services = endpoint.inner.services.clone();
		let identity = endpoint.inner.identity.clone();
		(Arc::new(endpoint), events, services, identity, grants)
	}

	#[test]
	fn a_refused_increase_resumes_from_the_partial_grant() {
		futures::executor::block_on(async {
			let resume = Arc::new(AtomicBool::new(false));
			let (endpoint, _events, _services, _, grants) =
				endpoint_for_grant_test(Review::PauseAfter(3, resume.clone())).await;
			let cx = CallContext::default();
			assert_eq!(endpoint.prepare_calling(&cx, 0).await, Err(MediaSignalingError::PermissionRequired));
			assert_eq!(*grants.lock().unwrap(), 3);
			assert_eq!(endpoint.require_calling(&cx, 0).await, Err(MediaSignalingError::InsufficientIncomingCapacity));
			assert_eq!(*grants.lock().unwrap(), 3, "answering never opens another review");
			resume.store(true, Ordering::Release);
			endpoint.prepare_calling(&cx, 0).await.unwrap();
			endpoint.require_calling(&cx, 0).await.unwrap();
			assert_eq!(*grants.lock().unwrap(), 6);
		});
	}

	#[test]
	fn bootstrap_and_product_proofs_retain_a_full_v1_exchange_in_both_directions() {
		futures::executor::block_on(async {
			let store = Statements::default();
			let (a, a_paired, a_product) = paired_endpoint(1, Review::Allow, &store).await;
			let (b, b_paired, b_product) = paired_endpoint(2, Review::Allow, &store).await;
			let cx = CallContext::default();
			let passive = a.lookup(&b.inner.identity, &cx).await.unwrap().pop().unwrap();
			let discovered = b.lookup(&a.inner.identity, &cx).await.unwrap().pop().unwrap();
			a.prepare_calling(&cx, 0).await.unwrap();
			b.prepare_calling(&cx, 0).await.unwrap();
			b.require_calling(&cx, 0).await.unwrap();
			a.prepare_calling(&cx, 0).await.unwrap(); // Reuse the full grant.
			for packet in [b"invite".as_slice(), b"commit", b"offer", b"ice-0", b"ice-1",
				b"ice-2", b"ice-3", b"ice-4", b"ice-5", b"end"]
			{
				a.send(&passive, packet, &cx).await.unwrap();
			}
			for packet in [b"accept".as_slice(), b"answer", b"ice-0", b"ice-1", b"ice-2",
				b"ice-3", b"ice-4", b"ice-5", b"end"]
			{
				b.send(&discovered, packet, &cx).await.unwrap();
			}
			{
				let store = store.lock().unwrap();
				assert_eq!(store.len(), 21);
				decode_verified_statement_data(&store[0], Some(a_paired)).unwrap();
				decode_verified_statement_data(&store[1], Some(b_paired)).unwrap();
				for statement in &store[2..12] {
					decode_verified_statement_data(statement, Some(a_product)).unwrap();
				}
				for statement in &store[12..] {
					decode_verified_statement_data(statement, Some(b_product)).unwrap();
				}
				b.inner.receive(page(&store[2..12])).unwrap();
				a.inner.receive(page(&store[12..])).unwrap();
			}
			assert_eq!(drain(&a.inner), 9);
			assert_eq!(drain(&b.inner), 10);

			// A full node recognizes the original paired advertisement bytes
			// across reconnect, without consuming a signaling slot.
			let retained = store.lock().unwrap().len();
			drop(b.inner.reconnect().await.unwrap());
			assert_eq!(store.lock().unwrap().len(), retained);
		});
	}

	#[test]
	fn local_wallet_replays_identity_signed_discovery_and_sends_on_the_same_allowance() {
		futures::executor::block_on(async {
			let store = Statements::default();
			let (a, a_identity, _) = paired_endpoint(1, Review::LocalWallet, &store).await;
			let (b, b_identity, _) = paired_endpoint(2, Review::LocalWallet, &store).await;
			let cx = CallContext::default();
			let a_ad = b.lookup(&a.inner.identity, &cx).await.unwrap().pop().unwrap();
			let b_ad = a.lookup(&b.inner.identity, &cx).await.unwrap().pop().unwrap();
			a.prepare_calling(&cx, 0).await.unwrap();
			b.prepare_calling(&cx, 0).await.unwrap();
			for control in [b"invite".as_slice(), b"commit", b"offer", b"candidate"] {
				a.send(&b_ad, control, &cx).await.unwrap();
			}
			b.send(&a_ad, b"answer", &cx).await.unwrap();
			drop(a.inner.reconnect().await.unwrap());
			let store = store.lock().unwrap();
			assert_eq!(store.len(), 7);
			decode_verified_statement_data(&store[0], Some(a_identity)).unwrap();
			decode_verified_statement_data(&store[1], Some(b_identity)).unwrap();
			for packet in &store[2..6] {
				decode_verified_statement_data(packet, Some(a_identity)).unwrap();
			}
			decode_verified_statement_data(&store[6], Some(b_identity)).unwrap();
			b.inner.receive(page(&store[2..6])).unwrap();
			a.inner.receive(page(&store[6..7])).unwrap();
			assert_eq!(drain(&b.inner), 4);
			assert_eq!(drain(&a.inner), 1);
		});
	}

	#[test]
	fn unapproved_product_allowance_keeps_the_reachable_bootstrap_advertisement() {
		futures::executor::block_on(async {
			for review in [Review::Decline, Review::Pending] {
				let store = Statements::default();
				let (endpoint, paired, _) = paired_endpoint(1, review, &store).await;
				let mut cx = CallContext::default();
				cx.set_timeout(Duration::from_millis(5));
				assert_eq!(endpoint.prepare_calling(&cx, 0).await, Err(MediaSignalingError::PermissionRequired));
				assert!(endpoint.inner.with_live(|live, _| Ok(live.allowance.is_none())).unwrap());
				// The full two-slot paired account accepts only the identical
				// known bootstrap statement. Re-signing would time out here.
				drop(endpoint.inner.reconnect().await.unwrap());
				let store = store.lock().unwrap();
				assert_eq!(store.len(), 1);
				decode_verified_statement_data(&store[0], Some(paired)).unwrap();
			}
		});
	}

	const NETWORK: [u8; 32] = [7; 32];

	fn endpoint(seed: u8, now: u64) -> (RuntimeSecrets, VerifiedAdvertisement) {
		let account = MiniSecretKey::from_bytes(&[seed; 32])
			.unwrap()
			.expand_to_keypair(ExpansionMode::Ed25519);
		let identity = MediaIdentity {
			network: NETWORK,
			product_id: "vox.dot".into(),
			account: account.public.to_bytes(),
		};
		let secrets = RuntimeSecrets::generate(identity, REPLAY_CAPACITY).unwrap();
		let unsigned = secrets.unsigned_advertisement(now, now + 600).unwrap();
		let signature = account
			.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input())
			.to_bytes();
		(secrets, unsigned.authenticate(signature, now).unwrap())
	}

	fn page(statements: &[Vec<u8>]) -> Value {
		let statements: Vec<_> = statements
			.iter()
			.map(|statement| format!("0x{}", hex::encode(statement)))
			.collect();
		serde_json::json!({ "event": "newStatements", "data": { "statements": statements } })
	}

	fn drain(inner: &Inner) -> usize {
		let mut state = inner.state.lock().unwrap();
		state
			.events
			.drain(..)
			.filter(|event| matches!(event, MediaSignalingEvent::Message(_)))
			.count()
	}

	#[test]
	fn statement_priority_does_not_change_authenticated_media_expiry() {
		use crate::host_logic::statement_store::{StatementField, sign_statement_fields};

		let signer = MiniSecretKey::from_bytes(&[42; 32])
			.unwrap()
			.expand_to_keypair(ExpansionMode::Ed25519);
		let now = 1_800_000_000;
		let topic = [7; 32];
		for priority in [0, 1, u32::MAX] {
			let fields = vec![
				StatementField::Expiry(((now + 60) << 32) | u64::from(priority)),
				StatementField::Topic1(topic),
				StatementField::Data(vec![1, 2, 3]),
			];
			let statement =
				sign_statement_fields(signer.secret.to_bytes(), signer.public.to_bytes(), fields)
					.unwrap()
					.encode();
			assert_eq!(
				verified_payload(&statement, &topic, MAX_PACKET_BYTES, now),
				Some((vec![1, 2, 3], now + 60)),
			);
			assert!(verified_payload(&statement, &topic, MAX_PACKET_BYTES, now + 61).is_none());
		}
	}

	#[test]
	fn a_full_page_never_overflows_the_endpoint() {
		let (config, _) = runtime_config("vox.dot");
		let services = RuntimeServices::new(
			Arc::new(StubPlatform::default()),
			config.host.host_info.clone(),
			config.stack.clone(),
			crate::Spawner::for_test(),
		);
		let pairing = PairingHost::new(services.clone(), config);
		pairing.accounts().session_state().set_session(sso_session_info());
		let authority = pairing.accounts().clone();
		let session = authority.current_session().unwrap();
		let now = current_unix_secs();
		let (local_secrets, local) = endpoint(1, now);
		let (sender_secrets, sender) = endpoint(2, now);
		let fields = &local.advertisement().fields;
		let identity = MediaIdentity {
			network: NETWORK,
			product_id: fields.product_id.clone(),
			account: fields.account,
		};
		let topic = inbox_topic(&identity, &fields.endpoint_id).unwrap();
		let inner =
			Inner::new(services, authority.clone(), session.clone(), identity, local_secrets);
		inner.state.lock().unwrap().live.as_mut().unwrap().advertisement = Some(local.clone());
		let seal = |count: usize| -> Vec<Vec<u8>> {
			(0..count)
				.map(|index| {
					let packet = seal_packet(
						&sender_secrets,
						&sender,
						&local,
						&index.to_le_bytes(),
						now,
						now + 60,
					)
					.unwrap();
					authority.sign_media_statement(&session, packet, vec![topic], now + 60).unwrap()
				})
				.collect()
		};

		// One page carries more admitted packets than the old 128-event queue.
		inner.receive(page(&seal(PAGE_CAPACITY))).unwrap();
		assert!(inner.ensure_current().is_ok());
		assert_eq!(drain(&inner), PAGE_CAPACITY);

		// A consumer that has not drained leaves room for only part of the next
		// page: the rest stays unadmitted and the endpoint stays up.
		inner.receive(page(&seal(PAGE_CAPACITY - 8))).unwrap();
		let extra = seal(16);
		inner.receive(page(&extra)).unwrap();
		inner.emit(MediaSignalingEvent::Reconnecting).unwrap();
		inner.emit(MediaSignalingEvent::Ready).unwrap();
		assert!(inner.ensure_current().is_ok());
		assert_eq!(drain(&inner), PAGE_CAPACITY);
		// Unadmitted packets were not replay-recorded; admitted ones were.
		inner.receive(page(&extra)).unwrap();
		assert_eq!(drain(&inner), 8);
		assert!(inner.ensure_current().is_ok());
	}

	// dot.li's light client returns no stored statements, so it routes the
	// requests carrying this prefix, and only those, to a trusted RPC node.
	#[test]
	fn an_advertisement_lookup_runs_on_its_own_marked_connection() {
		let (config, _) = runtime_config("vox.dot");
		let now = current_unix_secs();
		let (_, local) = endpoint(1, now);
		let (_, remote) = endpoint(2, now);
		let peer = remote.identity();
		let topic = advertisement_topic(&peer).unwrap();
		let signer_services = RuntimeServices::new(
			Arc::new(StubPlatform::default()),
			config.host.host_info.clone(),
			config.stack.clone(),
			crate::Spawner::for_test(),
		);
		let signing_pairing = PairingHost::new(signer_services, config.clone());
		signing_pairing.accounts().session_state().set_session(sso_session_info());
		let signer = signing_pairing.accounts();
		let statement = signer
			.sign_media_statement(
				&signer.current_session().unwrap(),
				remote.advertisement().encode(),
				vec![topic],
				remote.advertisement().fields.expires_at,
			)
			.unwrap();

		// Only a request carrying the lookup prefix is ever answered.
		let platform = StubPlatform {
			rpc_responses: vec![
				subscribe_ack_frame(
					&format!("{ADVERTISEMENT_LOOKUP_REQUEST_ID_PREFIX}1"),
					"lookup",
				),
				new_statements_frame("lookup", vec![statement]),
			],
			..StubPlatform::default()
		};
		let sent = platform.sent_rpc.clone();
		let services = RuntimeServices::new(
			Arc::new(platform),
			config.host.host_info.clone(),
			config.stack.clone(),
			crate::Spawner::for_test(),
		);
		let pairing = PairingHost::new(services.clone(), config);
		pairing.accounts().session_state().set_session(sso_session_info());
		let authority = pairing.accounts().clone();
		let session = authority.current_session().unwrap();
		let identity = MediaIdentity {
			network: NETWORK,
			product_id: "vox.dot".into(),
			account: local.advertisement().fields.account,
		};
		let (signaling, _events) =
			MediaSignaling::connected_for_test(services, authority, session, identity, local);

		let found =
			futures::executor::block_on(signaling.lookup(&peer, &CallContext::default())).unwrap();

		assert_eq!(found.len(), 1);
		assert!(same_endpoint(&found[0], &remote));
		// The session's own statement traffic shares this fixture's request log.
		let topic = hex::encode(topic);
		let lookups: Vec<(String, String)> = sent
			.lock()
			.expect("rpc list mutex poisoned")
			.iter()
			.filter_map(|request| {
				let request = serde_json::from_str::<Value>(request).unwrap();
				let method = request["method"].as_str()?;
				(request["params"].to_string().contains(&topic) ||
					method == "statement_unsubscribeStatement")
					.then(|| (method.to_owned(), request["id"].as_str().unwrap().to_owned()))
			})
			.collect();
		assert_eq!(
			lookups,
			[
				(
					"statement_subscribeStatement".to_owned(),
					format!("{ADVERTISEMENT_LOOKUP_REQUEST_ID_PREFIX}1")
				),
				(
					"statement_unsubscribeStatement".to_owned(),
					format!("{ADVERTISEMENT_LOOKUP_REQUEST_ID_PREFIX}2")
				),
			]
		);
	}
}
