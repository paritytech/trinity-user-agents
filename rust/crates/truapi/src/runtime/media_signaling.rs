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
	FutureExt, Stream, StreamExt,
	future::{Fuse, FusedFuture},
	pin_mut, select_biased,
	stream::BoxStream,
	task::AtomicWaker,
};
use parity_scale_codec::{Compact, Decode, Encode};
use serde_json::Value;
use subxt_rpcs::{RpcClient, client::RpcSubscription};
use truapi::{CallContext, CancellationReason, CancellationToken};

use super::{
	AuthoritySession, MediaAccounts, RuntimeServices,
	authority::{AuthorityError, StatementStoreAllowanceKey, media_statement_fields},
	statement_allowance::{
		StatementAllowance, read_statement_allowance, rpc::RpcClient as AllowanceRpc,
	},
	statement_store_rpc,
};
use crate::{
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::{
		media_protocol::{
			AuthenticatedMediaMessage, EffectiveClock, MAX_ADVERTISEMENT_BYTES,
			MAX_ADVERTISEMENT_LIFETIME, MAX_PACKET_BYTES, MAX_PACKET_LIFETIME, MediaIdentity,
			MediaProtocolError, RuntimeSecrets, VerifiedAdvertisement, advertisement_topic,
			decode_advertisement, inbox_topic, open_packet, seal_packet,
		},
		statement_store::{
			NewStatements, decode_signed_statement, decode_verified_statement_data,
			parse_new_statements_result, sign_statement_fields,
		},
	},
	platform::{PermissionAuthorizationRequest, ProductContext},
	time::{Backoff, RealTimer, Timer},
	unix_time::current_unix_secs,
};

const CALL_BUDGET: Duration = Duration::from_secs(5);
const RETRY_DELAY: Duration = Duration::from_secs(1);
/// Between attempts to reach a Statement Store node that is down.
const RECONNECT_PAUSES: Backoff = Backoff::new(RETRY_DELAY, Duration::from_secs(10));
/// Bounds one allowance setup. A newly paired device needs six registrations
/// one after another: 40 seconds each, and a minute for slow settlement and
/// quota reads.
pub const CALL_ALLOWANCE_BUDGET: Duration = Duration::from_secs(300);
/// The caller of one link sends ten statements, with its six late ICE
/// candidates and its teardown. The rest is headroom.
const CALL_STATEMENT_COUNT: u32 = 12;
const CALL_STATEMENT_BYTES: u32 = 128 * 1024;
const MAX_ALLOWANCE_INCREASES: usize = 6;
/// A registration answers once in a block, which the node read here may not
/// have made its best yet.
const ALLOWANCE_SETTLE_BUDGET: Duration = Duration::from_secs(6);
const ALLOWANCE_POLL_INTERVAL: Duration = Duration::from_millis(500);
const RENEW_AFTER: u64 = 300;
/// Seconds between renewal attempts while the wallet does not answer, as a
/// locked phone does not.
const RENEWAL_RETRY: u64 = 30;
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

type Result<T, E = MediaSignalingError> = std::result::Result<T, E>;

/// Why signaling could not do what a call asked of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[must_use]
pub enum MediaSignalingError {
	/// No session, or its endpoint is not advertised yet.
	#[error("media authority is not connected")]
	NotConnected,
	/// This endpoint was closed.
	#[error("media signaling is closed")]
	Closed,
	/// The peer is not one this product can call.
	#[error("invalid media peer")]
	InvalidPeer,
	/// The time the caller gave ran out.
	#[error("media signaling timed out")]
	TimedOut,
	/// More messages, endpoints or packets than this endpoint can hold.
	#[error("media signaling capacity exhausted")]
	Overflow,
	/// The statement store, the clock or the entropy source failed.
	#[error("media signaling unavailable")]
	Unavailable,
	/// The peer has no certificate that outlives a packet.
	#[error("a media endpoint certificate has expired")]
	CertificateExpired,
	/// The user or the wallet did not allow the call.
	#[error("calling needs permission")]
	PermissionRequired,
	/// Answering needs more allowance, and only placing a call may ask for it.
	#[error("media signaling capacity is insufficient to answer")]
	InsufficientIncomingCapacity,
}

/// What an endpoint tells its owner.
pub enum MediaSignalingEvent {
	/// A message of another endpoint.
	Message(Box<AuthenticatedMediaMessage>),
	/// The transport was lost, and is being opened again.
	Reconnecting,
	/// The transport is up.
	Ready,
}

/// One authenticated endpoint, which sends and receives call messages.
pub struct MediaSignaling {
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
	/// The signed statement that published `advertisement`. A signature differs
	/// each time, and the store counts a new one against the allowance, so a
	/// reconnect submits these bytes again.
	advertised_statement: Option<Arc<[u8]>>,
	allowance: Option<PreparedAllowance>,
	connection: Option<Connection>,
	/// Cancelled by a call that finds no connection, to end the pause before the
	/// next attempt to open one.
	reconnect_wanted: CancellationToken,
	clock: EffectiveClock,
	// Only certificate renewals; never redirect an established endpoint/key.
	recipient_certificates: Vec<VerifiedAdvertisement>,
}

/// The product's Statement Store key, with capacity for a call when checked.
#[derive(Clone)]
struct PreparedAllowance {
	key: StatementStoreAllowanceKey,
	checked_at: Instant,
}

impl PreparedAllowance {
	/// Whether the capacity was checked recently enough to place another call.
	fn fresh(&self) -> bool {
		self.checked_at.elapsed() < Duration::from_secs(MAX_PACKET_LIFETIME)
	}
}

struct State {
	live: Option<Live>,
	events: VecDeque<MediaSignalingEvent>,
	terminal: Option<MediaSignalingError>,
}

struct Inner {
	services: Arc<RuntimeServices>,
	authority: Arc<dyn MediaAccounts>,
	product: ProductContext,
	session: AuthoritySession,
	identity: MediaIdentity,
	origin: Instant,
	closed: CancellationToken,
	state: Mutex<State>,
	event_waker: AtomicWaker,
	// A lookup holds a temporary subscription and at most 32 certificates.
	// Serialize snapshots within each caller's cancellation/deadline budget.
	lookup_gate: futures::lock::Mutex<()>,
	/// Held through one allowance setup, so two never ask the wallet at once.
	allowance_gate: futures::lock::Mutex<()>,
}

impl MediaSignaling {
	pub async fn start(
		services: Arc<RuntimeServices>,
		authority: Arc<dyn MediaAccounts>,
		session_state: Arc<crate::host_logic::session::SessionState>,
		product: ProductContext,
		session: AuthoritySession,
		identity: MediaIdentity,
		cx: &CallContext,
	) -> Result<(Arc<Self>, BoxStream<'static, Result<MediaSignalingEvent>>)> {
		if identity.network != services.stack().chains().people {
			return Err(MediaSignalingError::InvalidPeer);
		}
		advertisement_topic(&identity).map_err(|_| MediaSignalingError::InvalidPeer)?;
		let secrets = RuntimeSecrets::generate(identity.clone(), REPLAY_CAPACITY)
			.map_err(|_| MediaSignalingError::Unavailable)?;
		let inner = Inner::new(services, authority, product, session, identity, secrets);
		// This owner closes even if startup's future is dropped at any await.
		let owner = Arc::new(Self { inner: inner.clone() });
		let changes = session_state.subscribe();
		inner.ensure_current()?;
		let watcher = inner.clone();
		inner.services.spawner.spawn(async move {
			watcher.watch_authority(changes).await;
		});
		let (connection, subscription) = inner
			.bounded(cx, CALL_BUDGET, |operation| async {
				let advertisement = inner.certify(operation).await?;
				// No advertisement is visible before its receiving inbox exists.
				let endpoint_id = advertisement.advertisement().fields.endpoint_id;
				let (connection, subscription) = inner.open_inbox(&endpoint_id).await?;
				let statement = inner.sign_advertisement(&advertisement)?;
				inner.submit(&connection, &statement).await?;
				inner.install(&connection, advertisement, statement)?;
				Ok((connection, subscription))
			})
			.await?;
		inner.emit(MediaSignalingEvent::Ready)?;
		let driver = inner.clone();
		inner.services.spawner.spawn(async move {
			let result = driver.drive(connection, subscription).await;
			driver.terminate(result.err().unwrap_or(MediaSignalingError::Closed));
		});
		let events = Box::pin(EventStream { inner, ended: false });
		Ok((owner, events))
	}

	/// Connected endpoint without a transport, for service tests that
	/// deliver already-authenticated messages directly.
	#[cfg(test)]
	pub fn connected_for_test(
		services: Arc<RuntimeServices>,
		authority: Arc<dyn MediaAccounts>,
		product: ProductContext,
		session: AuthoritySession,
		identity: MediaIdentity,
		advertisement: VerifiedAdvertisement,
	) -> (Arc<Self>, BoxStream<'static, Result<MediaSignalingEvent>>) {
		let secrets = RuntimeSecrets::generate(identity.clone(), REPLAY_CAPACITY)
			.expect("test secrets generate");
		let inner = Inner::new(services, authority, product, session, identity, secrets);
		{
			let mut state = inner.state.lock().expect("media signaling state poisoned");
			let live = state.live.as_mut().expect("new endpoint is live");
			live.advertisement = Some(advertisement);
			live.allowance = Some(PreparedAllowance {
				key: StatementStoreAllowanceKey::from_secret_bytes(
					schnorrkel::MiniSecretKey::from_bytes(&[19; 32])
						.expect("test seed is valid")
						.expand(schnorrkel::ExpansionMode::Ed25519)
						.to_bytes()
						.to_vec(),
				)
				.expect("test secret is valid"),
				checked_at: Instant::now(),
			});
		}
		let owner = Arc::new(Self { inner: inner.clone() });
		(owner, Box::pin(EventStream { inner, ended: false }))
	}

	#[cfg(test)]
	pub fn deliver_for_test(&self, message: AuthenticatedMediaMessage) -> Result<()> {
		self.inner.emit(MediaSignalingEvent::Message(Box::new(message)))
	}

	pub fn advertisement(&self) -> Result<VerifiedAdvertisement> {
		self.inner.with_live(|live, now| {
			let advertisement =
				live.advertisement.as_ref().ok_or(MediaSignalingError::NotConnected)?;
			if advertisement.advertisement().fields.expires_at <= now {
				return Err(MediaSignalingError::CertificateExpired);
			}
			Ok(advertisement.clone())
		})
	}

	pub fn now(&self) -> Result<u64> {
		self.inner.with_live(|_, now| Ok(now))
	}

	/// Get the product enough Statement Store capacity to place a call, asking
	/// the wallet for what is missing. Nothing to do where the account holder
	/// signs the packets itself.
	///
	/// `permission_revision` is the calling permission's revision when it was
	/// last read as granted. A change since then fails `PermissionRequired`.
	pub async fn prepare_calling(&self, cx: &CallContext, permission_revision: u64) -> Result<()> {
		self.check_allowance(cx, permission_revision, AllowanceUse::Place)
			.await
			.map_err(|error| match error {
				MediaSignalingError::TimedOut => MediaSignalingError::PermissionRequired,
				error => error,
			})
	}

	/// Like [`Self::prepare_calling`], to answer a call. An invitation expires
	/// too soon to ask the wallet, so missing capacity fails
	/// `InsufficientIncomingCapacity`.
	pub async fn require_calling(&self, cx: &CallContext, permission_revision: u64) -> Result<()> {
		self.check_allowance(cx, permission_revision, AllowanceUse::Answer)
			.await
			.map_err(|error| match error {
				MediaSignalingError::TimedOut => MediaSignalingError::InsufficientIncomingCapacity,
				error => error,
			})
	}

	async fn check_allowance(
		&self,
		cx: &CallContext,
		permission_revision: u64,
		purpose: AllowanceUse,
	) -> Result<()> {
		let inner = &self.inner;
		if inner.authority.signs_packets() {
			return inner.check_permission(permission_revision);
		}
		let budget = match purpose {
			AllowanceUse::Place => CALL_ALLOWANCE_BUDGET,
			AllowanceUse::Answer => CALL_BUDGET,
		};
		inner
			.bounded(cx, budget, |operation| async move {
				inner.check_permission(permission_revision)?;
				if inner.prepared_allowance()?.as_ref().is_some_and(PreparedAllowance::fresh) {
					return Ok(());
				}
				let _setup = match purpose {
					AllowanceUse::Place => {
						// The wallet gets minutes to answer, too long to wait for a
						// call that could not be placed.
						inner.connection()?;
						inner.allowance_gate.lock().await
					},
					AllowanceUse::Answer => inner
						.allowance_gate
						.try_lock()
						.ok_or(MediaSignalingError::InsufficientIncomingCapacity)?,
				};
				inner.check_permission(permission_revision)?;
				let prepared = inner.prepared_allowance()?;
				if prepared.as_ref().is_some_and(PreparedAllowance::fresh) {
					return Ok(());
				}
				let held = prepared.map(|prepared| prepared.key);
				let key = match purpose {
					AllowanceUse::Place => {
						inner.provision(&operation, held, permission_revision).await?
					},
					AllowanceUse::Answer => inner.sufficient_allowance(held).await?,
				};
				let _permission = inner.services.media_permission_gate.lock().await;
				inner.check_permission(permission_revision)?;
				inner.with_live(|live, _| {
					live.allowance = Some(PreparedAllowance { key, checked_at: Instant::now() });
					Ok(())
				})
			})
			.await
	}

	pub async fn lookup(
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
			.client("media-advertisement-lookup")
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

	pub async fn send(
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
				let allowance = self.inner.packet_allowance().await?;
				let statement = self.inner.with_live(|live, now| {
					let sender =
						live.advertisement.as_ref().ok_or(MediaSignalingError::NotConnected)?;
					if sender.advertisement().fields.expires_at <= now {
						return Err(MediaSignalingError::CertificateExpired);
					}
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
					self.inner.sign(allowance.as_ref(), packet, topic, expiry)
				})?;
				self.inner.submit(&self.inner.connection()?, &statement).await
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
					previous.same_endpoint(advertisement) &&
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
					previous.same_endpoint(advertisement) &&
						fields.issued_at >= previous.advertisement().fields.issued_at &&
						fields.expires_at > previous.advertisement().fields.expires_at &&
						fields.expires_at.saturating_sub(now) > MAX_PACKET_LIFETIME
				})
				.ok_or(MediaSignalingError::CertificateExpired)?;
			if let Some(cached) = live
				.recipient_certificates
				.iter_mut()
				.find(|advertisement| renewed.same_endpoint(advertisement))
			{
				*cached = renewed.clone();
			} else if live.recipient_certificates.len() < ENDPOINT_CAPACITY {
				live.recipient_certificates.push(renewed.clone());
			}
			Ok(renewed)
		})
	}

	pub fn close(&self) {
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
		authority: Arc<dyn MediaAccounts>,
		product: ProductContext,
		session: AuthoritySession,
		identity: MediaIdentity,
		secrets: RuntimeSecrets,
	) -> Arc<Self> {
		Arc::new(Self {
			services,
			authority,
			product,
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
					reconnect_wanted: CancellationToken::default(),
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

	fn check_permission(&self, permission_revision: u64) -> Result<()> {
		let request = PermissionAuthorizationRequest::Calling {
			network: self.identity.network,
			account: self.identity.account,
		};
		if self.services.permission_revision(&self.product.product_id, &request) !=
			permission_revision
		{
			return Err(MediaSignalingError::PermissionRequired);
		}
		Ok(())
	}

	/// The connection to the Statement Store. While there is none, asking for it
	/// has the next attempt to open one start now.
	fn connection(&self) -> Result<Connection> {
		self.with_live(|live, _| {
			Ok(live.connection.clone().ok_or_else(|| live.reconnect_wanted.clone()))
		})?
		.map_err(|reconnect_wanted| {
			// Outside the lock, since a waker may run the driver inline.
			reconnect_wanted.cancel();
			MediaSignalingError::NotConnected
		})
	}

	/// What the last call was set up with.
	fn prepared_allowance(&self) -> Result<Option<PreparedAllowance>> {
		self.with_live(|live, _| Ok(live.allowance.clone()))
	}

	/// The product's key to sign a packet with. A refusal or a hang-up can
	/// precede any setup, so the kept key serves those.
	async fn packet_allowance(&self) -> Result<Option<StatementStoreAllowanceKey>> {
		if self.authority.signs_packets() {
			return Ok(None);
		}
		if let Some(prepared) = self.prepared_allowance()? {
			return Ok(Some(prepared.key));
		}
		Ok(self
			.authority
			.kept_statement_allowance(&self.session, &self.product)
			.await
			.unwrap_or_default())
	}

	/// The key in `held`, or the kept one, when it has capacity for a call.
	async fn sufficient_allowance(
		&self,
		held: Option<StatementStoreAllowanceKey>,
	) -> Result<StatementStoreAllowanceKey> {
		let key = match held {
			Some(key) => key,
			None => self
				.authority
				.kept_statement_allowance(&self.session, &self.product)
				.await
				.map_err(allowance_error)?
				.ok_or(MediaSignalingError::InsufficientIncomingCapacity)?,
		};
		if !fits_call(allowance_capacity(&self.allowance_rpc().await?, &key).await?) {
			return Err(MediaSignalingError::InsufficientIncomingCapacity);
		}
		Ok(key)
	}

	/// The key in `held`, or the product's own, increased until it has capacity
	/// for a call.
	async fn provision(
		&self,
		cx: &CallContext,
		held: Option<StatementStoreAllowanceKey>,
		permission_revision: u64,
	) -> Result<StatementStoreAllowanceKey> {
		let request = |policy| async move {
			self.authority
				.statement_allowance(cx, &self.session, &self.product, policy)
				.await
				.map_err(allowance_error)
		};
		let key = match held {
			Some(key) => key,
			None => request(OnExistingAllowancePolicy::Ignore).await?,
		};
		let rpc = self.allowance_rpc().await?;
		let mut capacity = allowance_capacity(&rpc, &key).await?;
		let mut served_owed_slot = false;
		for _ in 0..MAX_ALLOWANCE_INCREASES {
			if fits_call(capacity) {
				return Ok(key);
			}
			self.check_permission(permission_revision)?;
			let increased = request(OnExistingAllowancePolicy::Increase).await?;
			if increased.public_key != key.public_key {
				return Err(MediaSignalingError::PermissionRequired);
			}
			let next = increased_capacity(&rpc, &key, capacity).await?;
			// The wallet answers one increase with a slot it registered for a
			// withdrawn request, which `capacity` already counts. A second one
			// that adds nothing may have spent a slot, so it is the last.
			if next == capacity && std::mem::replace(&mut served_owed_slot, true) {
				return Err(MediaSignalingError::PermissionRequired);
			}
			capacity = next;
		}
		if fits_call(capacity) { Ok(key) } else { Err(MediaSignalingError::PermissionRequired) }
	}

	async fn allowance_rpc(&self) -> Result<AllowanceRpc> {
		self.services
			.statement_store
			.chain_client("media-signaling-allowance")
			.await
			.map(|client| client.rpc().clone())
			.map_err(|_| MediaSignalingError::Unavailable)
	}

	fn ensure_current(&self) -> Result<()> {
		if let Some(error) = self.state.lock().expect("media signaling state poisoned").terminal {
			return Err(error);
		}
		let valid = self.authority.current_session().is_some_and(|current| {
			current.validation_id == self.session.validation_id &&
				current.public_key == self.session.public_key &&
				current.identity_account_id == self.session.identity_account_id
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
		let cancel_on_drop = CancelOnDrop(cancellation.clone());
		let mut operation = CallContext::with_parts(caller.request_id().to_owned(), cancellation);
		operation.set_timeout(duration);
		let call = action(operation).fuse();
		let cancelled = caller.cancel().cancelled().fuse();
		let closed = self.closed.cancelled().fuse();
		let deadline = futures_timer::Delay::new(duration).fuse();
		pin_mut!(call, cancelled, closed, deadline);
		let result = select_biased! {
			_ = closed => {
				cancel_on_drop.0.cancel();
				Err(self.terminal())
			},
			reason = cancelled => {
				// The wallet is asked to withdraw its review only when the call
				// is dropped with its reason set.
				cancel_on_drop.0.cancel_with_reason(reason.clone());
				Err(match reason {
					CancellationReason::TimedOut { .. } => MediaSignalingError::TimedOut,
					_ => MediaSignalingError::Closed,
				})
			},
			_ = deadline => {
				cancel_on_drop.0.cancel_with_reason(CancellationReason::TimedOut { timeout: duration });
				Err(MediaSignalingError::TimedOut)
			},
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
					if event.is_none() || matches!(event, Some(truapi::versioned::account::HostAccountConnectionStatusSubscribeItem::V1(truapi::latest::HostAccountConnectionStatusSubscribeItem::Disconnected))) {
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
			.certify_endpoint(&cx, &self.session, &self.product, unsigned.clone())
			.await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		self.with_live(|_, now| {
			unsigned
				.authenticate(signature, now)
				.map_err(|_| MediaSignalingError::Unavailable)
		})
	}

	/// Connects and subscribes to what is sent to `endpoint_id`.
	async fn open_inbox(
		&self,
		endpoint_id: &[u8; 32],
	) -> Result<(Connection, RpcSubscription<Value>)> {
		self.ensure_current()?;
		let rpc = self
			.services
			.statement_store
			.client("media-signaling")
			.await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		self.ensure_current()?;
		let topic = inbox_topic(&self.identity, endpoint_id)
			.map_err(|_| MediaSignalingError::Unavailable)?;
		let subscription = statement_store_rpc::subscribe_match_all(&rpc, &[topic])
			.await
			.map_err(|_| MediaSignalingError::Unavailable)?;
		Ok((Connection { rpc, failed: CancellationToken::default() }, subscription))
	}

	/// Sign with the product's `allowance`. Without one the account holder
	/// signs, which is how an endpoint is found before calls are allowed.
	fn sign(
		&self,
		allowance: Option<&StatementStoreAllowanceKey>,
		payload: Vec<u8>,
		topic: [u8; 32],
		expiry: u64,
	) -> Result<Vec<u8>> {
		let Some(key) = allowance else {
			return self
				.authority
				.sign_statement(&self.session, payload, vec![topic], expiry)
				.map_err(|_| MediaSignalingError::Unavailable);
		};
		let fields = media_statement_fields(payload, vec![topic], expiry)
			.map_err(|_| MediaSignalingError::Unavailable)?;
		sign_statement_fields(*key.as_secret_bytes(), key.public_key, fields)
			.map(|statement| statement.encode())
			.map_err(|_| MediaSignalingError::Unavailable)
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

	/// Never spends the product's allowance, whose slots the packets need.
	fn sign_advertisement(&self, advertisement: &VerifiedAdvertisement) -> Result<Arc<[u8]>> {
		let topic =
			advertisement_topic(&self.identity).map_err(|_| MediaSignalingError::Unavailable)?;
		let advertisement = advertisement.advertisement();
		self.sign(None, advertisement.encode(), topic, advertisement.fields.expires_at)
			.map(Into::into)
	}

	fn install(
		&self,
		connection: &Connection,
		advertisement: VerifiedAdvertisement,
		statement: Arc<[u8]>,
	) -> Result<()> {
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
				Ok(Some(packet.into_message()))
			})?;
			if let Some(message) = message {
				self.emit(MediaSignalingEvent::Message(Box::new(message)))?;
			}
		}
		Ok(())
	}

	/// Whether the certificate is old enough to renew, and the time now.
	fn renewal_due(&self) -> Result<(bool, u64)> {
		self.with_live(|live, now| {
			let advertisement =
				live.advertisement.as_ref().ok_or(MediaSignalingError::NotConnected)?;
			let age = now.saturating_sub(advertisement.advertisement().fields.issued_at);
			Ok((age >= RENEW_AFTER, now))
		})
	}

	async fn renew(&self, connection: Connection) {
		let renewed = self
			.bounded(&CallContext::default(), CALL_BUDGET, |cx| async {
				let advertisement = self.certify(cx).await?;
				let statement = self.sign_advertisement(&advertisement)?;
				self.submit(&connection, &statement).await?;
				self.install(&connection, advertisement, statement)
			})
			.await;
		if let Err(error) = renewed {
			tracing::debug!(%error, "media endpoint certificate not renewed; retrying");
		}
	}

	/// Keeps the endpoint connected and its certificate renewed. A lost
	/// transport or an expired certificate only stops signaling until it is
	/// replaced: calls that already run do so without it.
	async fn drive(
		&self,
		mut connection: Connection,
		mut subscription: RpcSubscription<Value>,
	) -> Result<()> {
		let mut maintenance = futures_timer::Delay::new(RETRY_DELAY);
		// Runs beside the inbox, which keeps delivering while the wallet is asked.
		let renewal = Fuse::terminated();
		pin_mut!(renewal);
		let mut renew_not_before = 0;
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
					() = renewal => continue,
					_ = tick => DriverStep::Maintenance,
					value = item => match value {
						Some(Ok(value)) => DriverStep::Message(value),
						Some(Err(_)) | None => DriverStep::Reconnect,
					},
				}
			};
			match step {
				DriverStep::Message(value) => {
					self.receive(value)?;
				},
				DriverStep::Maintenance => {
					maintenance.reset(RETRY_DELAY);
					let (due, now) = self.renewal_due()?;
					if due && now >= renew_not_before && renewal.is_terminated() {
						renew_not_before = now.saturating_add(RENEWAL_RETRY);
						renewal.set(self.renew(connection.clone()).fuse());
					}
				},
				DriverStep::Reconnect => {
					// End the old inbox before opening the replacement. Keys,
					// certificate and replay records remain inside the same Live.
					renewal.set(Fuse::terminated());
					drop(subscription);
					self.with_live(|live, _| {
						live.connection = None;
						Ok(())
					})?;
					self.emit(MediaSignalingEvent::Reconnecting)?;
					(connection, subscription) = self.reconnect(&RealTimer).await?;
					self.emit(MediaSignalingEvent::Ready)?;
					maintenance.reset(RETRY_DELAY);
				},
			}
		}
	}

	/// Reopens the inbox on a new connection with the certificate in hand, so a
	/// silent wallet cannot keep the endpoint offline. Tries until the endpoint
	/// closes, pausing on `timer`.
	async fn reconnect(&self, timer: &dyn Timer) -> Result<(Connection, RpcSubscription<Value>)> {
		let mut pauses = RECONNECT_PAUSES;
		loop {
			let reconnect_wanted = CancellationToken::default();
			self.with_live(|live, _| {
				live.reconnect_wanted = reconnect_wanted.clone();
				Ok(())
			})?;
			if let Ok(connected) = self.reopen_inbox().await {
				return Ok(connected);
			}
			self.ensure_current()?;
			let closed = self.closed.cancelled().fuse();
			let wanted = reconnect_wanted.cancelled().fuse();
			let pause = timer.sleep(pauses.next_pause()).fuse();
			pin_mut!(closed, wanted, pause);
			select_biased! {
				_ = closed => return Err(self.terminal()),
				_ = wanted => {},
				() = pause => {},
			}
		}
	}

	async fn reopen_inbox(&self) -> Result<(Connection, RpcSubscription<Value>)> {
		self.bounded(&CallContext::default(), CALL_BUDGET, |_| async {
			let (endpoint_id, unexpired_statement) = self.with_live(|live, now| {
				let (advertisement, statement) = live
					.advertisement
					.as_ref()
					.zip(live.advertised_statement.clone())
					.ok_or(MediaSignalingError::NotConnected)?;
				let fields = &advertisement.advertisement().fields;
				Ok((fields.endpoint_id, (fields.expires_at > now).then_some(statement)))
			})?;
			let (connection, subscription) = self.open_inbox(&endpoint_id).await?;
			if let Some(statement) = unexpired_statement {
				self.submit(&connection, &statement).await?;
			}
			self.with_live(|live, _| {
				live.connection = Some(connection.clone());
				Ok(())
			})?;
			Ok((connection, subscription))
		})
		.await
	}
}

/// What a call's allowance is checked for.
#[derive(Clone, Copy)]
enum AllowanceUse {
	Place,
	Answer,
}

fn fits_call(capacity: StatementAllowance) -> bool {
	capacity.max_count >= CALL_STATEMENT_COUNT && capacity.max_size >= CALL_STATEMENT_BYTES
}

async fn allowance_capacity(
	rpc: &AllowanceRpc,
	key: &StatementStoreAllowanceKey,
) -> Result<StatementAllowance> {
	let best = rpc.best_head().await.map_err(|_| MediaSignalingError::Unavailable)?;
	read_statement_allowance(rpc, &key.public_key, &best)
		.await
		.map_err(|_| MediaSignalingError::Unavailable)
}

/// The capacity of `key` once it is above `previous`, or `previous` when it
/// does not rise within [`ALLOWANCE_SETTLE_BUDGET`].
async fn increased_capacity(
	rpc: &AllowanceRpc,
	key: &StatementStoreAllowanceKey,
	previous: StatementAllowance,
) -> Result<StatementAllowance> {
	let started = Instant::now();
	loop {
		let capacity = allowance_capacity(rpc, key).await?;
		if capacity.max_count > previous.max_count && capacity.max_size > previous.max_size {
			return Ok(capacity);
		}
		if started.elapsed() >= ALLOWANCE_SETTLE_BUDGET {
			return Ok(previous);
		}
		futures_timer::Delay::new(ALLOWANCE_POLL_INTERVAL).await;
	}
}

fn allowance_error(error: AuthorityError) -> MediaSignalingError {
	match error {
		AuthorityError::Rejected |
		AuthorityError::Cancelled(_) |
		AuthorityError::Unavailable { .. } |
		AuthorityError::ConfirmationFailed(_) => MediaSignalingError::PermissionRequired,
		AuthorityError::Disconnected => MediaSignalingError::NotConnected,
		AuthorityError::ChainUnavailable { .. } |
		AuthorityError::NotSupported { .. } |
		AuthorityError::Unknown { .. } => MediaSignalingError::Unavailable,
	}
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

#[cfg(test)]
pub mod tests;
