//! Pairing, serving and unpairing the hosts of the active wallet.

use core::{convert::Infallible, future::Future, ops::ControlFlow, time::Duration};
use std::{
	collections::HashMap,
	sync::{Arc, Mutex, OnceLock},
};

use futures::{
	StreamExt,
	channel::{mpsc, oneshot},
	future::{self, AbortHandle},
	select_biased,
	stream::{BoxStream, FuturesUnordered},
};
use tokio::sync::RwLock;
use tracing::{Instrument, debug, instrument::WithSubscriber, warn};

use super::{
	device_sync::{DeviceSyncCheckpoint, DeviceSyncError},
	paired_host::{PairedHost, PairedHostChange, PairedHostRemoval, PairingId},
	store::{self, StoredHost},
};
use crate::{
	host_logic::sso::pairing::{PairingDeeplinkDecodeError, PairingStackRefusal},
	platform::{PairedHostSlotError, PairedHostSlots, PairedSsoPeer, UserConfirmationReview},
	runtime::{
		AccountHolder,
		authority::{AuthorityError, AuthoritySession},
		keyed_locks::KeyedLocks,
		services::RuntimeServices,
		signing_host::WalletAccountHolder,
		sso_responder_service::{
			PairingCode, ResponderExit, ResumePairingError, SsoResponderService,
		},
	},
	store::{Db, DbError},
	subscribers::Subscribers,
	time::{self, Backoff, RealTimer},
	unix_time,
};

/// How long unpairing waits for the paired host to be told.
const DISCONNECT_NOTICE_LIMIT: Duration = Duration::from_secs(30);

/// Retry after an interruption, starting over after a sustained run.
pub fn serving_pauses() -> impl FnMut(Duration) -> Duration {
	let mut pauses = Backoff::new(Duration::from_secs(1), Duration::from_secs(30));
	move |served_for| {
		if served_for > Duration::from_secs(30) {
			pauses.reset();
		}
		pauses.next_pause()
	}
}

/// What a pairing host shows when it gets no statement slot.
const NO_FREE_SLOT_NOTICE: &str =
	"No free StatementStore slot. Remove a paired device or wait for a new allowance period.";

/// What a pairing host shows when pairing fails for another reason.
const PAIRING_FAILED_NOTICE: &str = "Pairing failed. Check the signing host for details.";

/// How a pairing ended that the core could attempt.
#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PairHostOutcome {
	/// The host is paired and its record is new.
	Paired {
		/// The record stored for it.
		host: PairedHost,
	},
	/// The host was already paired. Its handshake is answered again.
	AlreadyPaired {
		/// The record stored for it, with the time it first paired at.
		host: PairedHost,
	},
	/// The user declined. Nothing was sent to the host.
	Declined,
}

/// Why a host was not paired.
#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
#[must_use]
pub enum PairHostError {
	/// The pairing code could not be read. Nothing was sent.
	#[error("unreadable pairing code: {reason}")]
	UnreadableCode {
		/// What the decoder rejected.
		reason: String,
	},
	/// The pairing code is written in a version this host does not read. A
	/// newer one means the host has to update before it can pair.
	#[error("pairing code version {version} is not supported")]
	UnsupportedVersion {
		/// The version the code is written in.
		version: u16,
	},
	/// The code names a stack this host cannot pair on. Nothing was sent.
	#[error(transparent)]
	StackRefused {
		/// The reason and the link to open when the hosts use different stacks.
		#[from]
		refusal: PairingStackRefusal,
	},
	/// The wallet that approved this pairing is no longer active, or none is active.
	#[error("no wallet is active")]
	NoActiveWallet,
	/// Every statement slot is taken. Removing a paired host frees one.
	#[error("no statement slot is free")]
	NoFreeSlot,
	/// The host could not give the paired host a statement slot.
	#[error("statement slot allocation failed: {reason}")]
	SlotAllocation {
		/// What went wrong, for a log.
		reason: String,
	},
	/// The pairing prompt could not be shown.
	#[error("pairing prompt failed: {reason}")]
	Prompt {
		/// What went wrong, for a log.
		reason: String,
	},
	/// The paired host's record could not be stored.
	#[error("paired host storage failed: {reason}")]
	Storage {
		/// What went wrong, for a log.
		reason: String,
	},
	/// The answer did not reach the pairing host.
	#[error("pairing answer failed: {reason}")]
	Unanswered {
		/// What went wrong, for a log.
		reason: String,
	},
}

impl PairHostError {
	/// What the pairing host shows its user for this failure.
	fn notice(&self) -> &'static str {
		match self {
			Self::NoFreeSlot => NO_FREE_SLOT_NOTICE,
			Self::UnreadableCode { .. } |
			Self::UnsupportedVersion { .. } |
			Self::StackRefused { .. } |
			Self::NoActiveWallet |
			Self::SlotAllocation { .. } |
			Self::Prompt { .. } |
			Self::Storage { .. } |
			Self::Unanswered { .. } => PAIRING_FAILED_NOTICE,
		}
	}
}

impl From<PairingDeeplinkDecodeError> for PairHostError {
	fn from(error: PairingDeeplinkDecodeError) -> Self {
		match error {
			PairingDeeplinkDecodeError::UnsupportedVersion { version } => {
				Self::UnsupportedVersion { version }
			},
			PairingDeeplinkDecodeError::InvalidHex(_) |
			PairingDeeplinkDecodeError::InvalidHandshakeProposal(_) |
			PairingDeeplinkDecodeError::TrailingBytes => Self::UnreadableCode { reason: error.to_string() },
		}
	}
}

impl From<PairedHostSlotError> for PairHostError {
	fn from(error: PairedHostSlotError) -> Self {
		match error {
			PairedHostSlotError::NoFreeSlot => Self::NoFreeSlot,
			PairedHostSlotError::Failed { reason } => Self::SlotAllocation { reason },
		}
	}
}

impl From<DbError> for PairHostError {
	fn from(error: DbError) -> Self {
		Self::Storage { reason: error.to_string() }
	}
}

impl From<AuthorityError> for PairHostError {
	fn from(error: AuthorityError) -> Self {
		match error {
			AuthorityError::Disconnected => Self::NoActiveWallet,
			other => Self::Unanswered { reason: other.to_string() },
		}
	}
}

/// How an unpairing ended.
///
/// Either way the host is no longer paired here.
#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Unpaired {
	/// The paired host was told.
	Notified,
	/// The paired host could not be told. Its requests are no longer answered.
	Unnotified,
}

/// Why a host was not unpaired.
#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
#[must_use]
pub enum UnpairHostError {
	/// No wallet is active, so there is no paired host to remove.
	#[error("no wallet is active")]
	NoActiveWallet,
	/// The host is not paired with the active wallet.
	#[error("the host is not paired")]
	NotPaired,
	/// The paired host's record could not be read or removed.
	#[error("paired host storage failed: {reason}")]
	Storage {
		/// What went wrong, for a log.
		reason: String,
	},
}

impl From<DbError> for UnpairHostError {
	fn from(error: DbError) -> Self {
		Self::Storage { reason: error.to_string() }
	}
}

/// Why the paired hosts are not being served.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum ServePairedHostsError {
	/// Another call is serving them already.
	#[error("the paired hosts are already being served")]
	AlreadyServing,
	/// The paired hosts could not be read or removed.
	#[error("paired host storage failed: {0}")]
	Storage(#[from] DbError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServingEnd {
	PeerDisconnected,
	CannotServe,
}

enum SavedPairing {
	Existing(PairedHost),
	Stored { host: PairedHost, previous: Option<Box<StoredHost>> },
}

/// Pairs, serves and unpairs the hosts of the active wallet, and keeps their
/// records in the core database.
///
/// A host is its two keys, and a statement account has one paired host.
pub struct PairedHosts {
	services: Arc<RuntimeServices>,
	wallet: Arc<WalletAccountHolder>,
	responder: Arc<SsoResponderService>,
	slots: OnceLock<Arc<dyn PairedHostSlots>>,
	slot_locks: KeyedLocks<[u8; 32]>,
	subscribers: Mutex<Subscribers<(), PairedHostChange>>,
	/// Held by the approved pairing that runs, so one that fails cannot take
	/// back what another has just answered.
	pairing: futures::lock::Mutex<()>,
	/// The responder needs a stored host before answering. List callers
	/// must never see a pairing the answer can still roll back.
	answering: RwLock<()>,
	/// Held by the caller that serves.
	serving: futures::lock::Mutex<()>,
}

impl PairedHosts {
	/// The paired hosts of `wallet`.
	pub fn new(
		services: Arc<RuntimeServices>,
		wallet: Arc<WalletAccountHolder>,
		responder: Arc<SsoResponderService>,
	) -> Self {
		Self {
			services,
			wallet,
			responder,
			slots: OnceLock::new(),
			slot_locks: KeyedLocks::default(),
			subscribers: Mutex::default(),
			pairing: futures::lock::Mutex::new(()),
			answering: RwLock::new(()),
			serving: futures::lock::Mutex::new(()),
		}
	}

	/// Install the host's statement slots for paired hosts.
	///
	/// Set-once, so a slot is released by the allocator that gave it. Returns
	/// whether this call installed them.
	pub fn install_slots(&self, slots: Arc<dyn PairedHostSlots>) -> bool {
		self.slots.set(slots).is_ok()
	}

	/// Pair with the host behind `code` once the user approves.
	///
	/// An approved pairing runs to completion even if the caller stops waiting,
	/// so the host is not left with a slot or a record and no answer.
	pub async fn pair(
		self: &Arc<Self>,
		code: PairingCode,
	) -> Result<PairHostOutcome, PairHostError> {
		code.require_stack(self.services.stack())?;
		let session = self.wallet.current_session().ok_or(PairHostError::NoActiveWallet)?;
		let db = self.services.core_db()?;
		let slots = self.slots.get().cloned().ok_or_else(|| PairHostError::SlotAllocation {
			reason: "the host allocates no statement slots".to_string(),
		})?;
		let approved = self
			.services
			.platform
			.confirm_user_action(UserConfirmationReview::from(&code))
			.await
			.map_err(|error| PairHostError::Prompt { reason: error.reason })?;
		if !approved {
			return Ok(PairHostOutcome::Declined);
		}

		let hosts = self.clone();
		self.finish(async move { hosts.pair_approved(&db, slots.as_ref(), &session, &code).await })
			.await
			.unwrap_or_else(|_| {
				Err(PairHostError::Unanswered {
					reason: "pairing stopped before its end".to_string(),
				})
			})
	}

	/// A caller can stop waiting after approval or disconnect. Its slot and
	/// the database record must still be updated together.
	fn finish<Output, Error>(
		&self,
		work: impl Future<Output = Result<Output, Error>> + Send + 'static,
	) -> oneshot::Receiver<Result<Output, Error>>
	where
		Output: Send + 'static,
		Error: core::fmt::Display + Send + 'static,
	{
		let (outcome, receiver) = oneshot::channel();
		self.services.spawner.spawn(
			async move {
				if let Err(Err(error)) = outcome.send(work.await) {
					warn!(%error, "a paired host operation failed after its caller stopped waiting");
				}
			}
			.in_current_span()
			.with_current_subscriber(),
		);
		receiver
	}

	async fn pair_approved(
		&self,
		db: &Db,
		slots: &dyn PairedHostSlots,
		session: &AuthoritySession,
		code: &PairingCode,
	) -> Result<PairHostOutcome, PairHostError> {
		let _pairing = self.pairing.lock().await;
		let _slot = self.slot_locks.lock(code.peer().statement_account_id).await;
		self.wallet.require_current_session(session)?;
		let announced = self
			.responder
			.notify_pairing_allowance_allocation(session, code)
			.await
			.inspect_err(|reason| warn!(%reason, "pairing host was not told that pairing started"))
			.ok();
		let outcome = self.allocate_and_answer(db, slots, session, code).await;
		if let (Err(error), Some(announced)) = (&outcome, &announced) &&
			let Err(reason) = self
				.responder
				.notify_pairing_failed(announced, error.notice().to_string())
				.await
		{
			warn!(%reason, "pairing host was not told that pairing failed");
		}
		outcome
	}

	async fn allocate_and_answer(
		&self,
		db: &Db,
		slots: &dyn PairedHostSlots,
		approved: &AuthoritySession,
		code: &PairingCode,
	) -> Result<PairHostOutcome, PairHostError> {
		let peer = code.peer();
		let wallet = approved.public_key;
		let slot_held = db
			.read(move |conn| Ok(store::get(conn, &wallet, &peer.statement_account_id)?.is_some()))
			.await?;
		self.wallet.require_current_session(approved)?;
		slots.allocate(peer).await?;
		// The allocator can switch wallets to find a slot. A later switch must not inherit it.
		let allocated = self.wallet.current_session();
		let answering = self.answering.write().await;
		let (session, saved) = match self.save(db, allocated, code).await {
			Ok(saved) => saved,
			Err(error) => {
				drop(answering);
				if !slot_held {
					slots.release(peer).await;
				}
				return Err(error);
			},
		};
		let answer = self
			.responder
			.establish_pairing(&session, code)
			.await
			.map_err(PairHostError::from);
		let (host, previous) = match saved {
			SavedPairing::Existing(host) => {
				return answer.map(|()| PairHostOutcome::AlreadyPaired { host });
			},
			SavedPairing::Stored { host, previous } => (host, previous),
		};
		if let Err(error) = answer {
			let wallet = session.public_key;
			if let Some(previous) = previous {
				db.write(move |tx| Ok(previous.restore(tx, &wallet)?)).await?;
			} else {
				db.write(move |tx| Ok(store::remove(tx, &wallet, host.pairing_id)?)).await?;
				drop(answering);
				slots.release(peer).await;
			}
			return Err(error);
		}
		if let Some(previous) = previous {
			self.publish(PairedHostChange::Removed {
				peer: previous.host.peer,
				removal: PairedHostRemoval::UnpairedHere,
			});
		}
		self.publish(PairedHostChange::Added(host.clone()));
		Ok(PairHostOutcome::Paired { host })
	}

	/// Store before answering so every answered host can be disconnected.
	async fn save(
		&self,
		db: &Db,
		allocated: Option<AuthoritySession>,
		code: &PairingCode,
	) -> Result<(AuthoritySession, SavedPairing), PairHostError> {
		let session = allocated.ok_or(PairHostError::NoActiveWallet)?;
		self.wallet.require_current_session(&session)?;
		let wallet = session.public_key;
		let peer = code.peer();
		let metadata = code.metadata();
		let saved = db
			.write(move |tx| {
				let previous = match store::get(tx, &wallet, &peer.statement_account_id)? {
					Some(stored) if stored.host.peer == peer => {
						return Ok(SavedPairing::Existing(stored.host));
					},
					previous => previous.map(Box::new),
				};
				let host =
					store::insert(tx, &wallet, peer, metadata, unix_time::current_unix_secs())?;
				Ok(SavedPairing::Stored { host, previous })
			})
			.await?;
		Ok((session, saved))
	}

	/// End the pairing even if the host cannot be told.
	pub async fn unpair(
		self: &Arc<Self>,
		peer: PairedSsoPeer,
	) -> Result<Unpaired, UnpairHostError> {
		let session = self.wallet.current_session().ok_or(UnpairHostError::NoActiveWallet)?;
		let wallet = session.public_key;
		let hosts = self.clone();
		self.finish(async move {
			let _slot = hosts.slot_locks.lock(peer.statement_account_id).await;
			let db = hosts.services.core_db()?;
			let stored = db
				.read(move |conn| Ok(store::get(conn, &wallet, &peer.statement_account_id)?))
				.await?
				.filter(|stored| stored.host.peer == peer)
				.ok_or(UnpairHostError::NotPaired)?;
			let notice = time::within(
				DISCONNECT_NOTICE_LIMIT,
				hosts.responder.disconnect_paired_host(&session, peer),
			);
			let outcome = match notice.await {
				Some(Ok(())) => Unpaired::Notified,
				Some(Err(reason)) => {
					warn!(%reason, "paired host was not told that it is unpaired");
					Unpaired::Unnotified
				},
				None => Unpaired::Unnotified,
			};
			hosts.forget(&db, wallet, stored.host, PairedHostRemoval::UnpairedHere).await?;
			Ok(outcome)
		})
		.await
		.map_err(|_| DbError::Closed)?
	}

	async fn forget(
		&self,
		db: &Db,
		wallet: [u8; 32],
		host: PairedHost,
		removal: PairedHostRemoval,
	) -> Result<(), DbError> {
		let removed = db.write(move |tx| Ok(store::remove(tx, &wallet, host.pairing_id)?)).await?;
		if removed {
			self.publish(PairedHostChange::Removed { peer: host.peer, removal });
			if let Some(slots) = self.slots.get() {
				slots.release(host.peer).await;
			}
		}
		Ok(())
	}

	/// The hosts paired with the active wallet, oldest first.
	///
	/// Waits for an in-flight handshake to confirm or restore its record.
	/// Returns an empty list while no wallet is active.
	pub async fn list(&self) -> Result<Vec<PairedHost>, DbError> {
		let _answered = self.answering.read().await;
		let db = self.services.core_db()?;
		let Some(wallet_session) = self.wallet.current_session() else {
			return Ok(Vec::new());
		};
		let wallet = wallet_session.public_key;
		db.read(move |conn| Ok(store::list(conn, &wallet)?)).await
	}

	/// Where device sync can resume for the active wallet's pairing.
	///
	/// A session must keep the id it started with. Once the pairing ends,
	/// reads and writes fail with [`DeviceSyncError::NotPaired`].
	pub async fn device_sync_checkpoint(
		&self,
		id: PairingId,
	) -> Result<DeviceSyncCheckpoint, DeviceSyncError> {
		let (db, wallet) = self.sync_scope()?;
		db.read(move |conn| Ok(store::device_sync_checkpoint(conn, &wallet, id)?))
			.await?
			.ok_or(DeviceSyncError::NotPaired)
	}

	/// Advance through a completed outgoing scan, in milliseconds since the Unix epoch.
	///
	/// An older acknowledgement cannot move the checkpoint back. Fails if
	/// the pairing no longer belongs to the active wallet.
	pub async fn advance_device_sync_checkpoint(
		&self,
		id: PairingId,
		through_ms: u64,
	) -> Result<(), DeviceSyncError> {
		let (db, wallet) = self.sync_scope()?;
		let paired = db
			.write(move |tx| {
				Ok(store::advance_device_sync_checkpoint(tx, &wallet, id, through_ms)?)
			})
			.await?;
		paired.then_some(()).ok_or(DeviceSyncError::NotPaired)
	}

	/// Remember an offer independently of the outgoing scan.
	///
	/// Fails if the pairing no longer belongs to the active wallet.
	pub async fn save_device_sync_offer(
		&self,
		id: PairingId,
		offer_id: String,
	) -> Result<(), DeviceSyncError> {
		let (db, wallet) = self.sync_scope()?;
		let paired = db
			.write(move |tx| Ok(store::save_device_sync_offer(tx, &wallet, id, &offer_id)?))
			.await?;
		paired.then_some(()).ok_or(DeviceSyncError::NotPaired)
	}

	fn sync_scope(&self) -> Result<(Db, [u8; 32]), DeviceSyncError> {
		let session = self.wallet.current_session().ok_or(DeviceSyncError::NotPaired)?;
		Ok((self.services.core_db()?, session.public_key))
	}

	/// Every change to the paired hosts from now on.
	pub fn observe(&self) -> BoxStream<'static, PairedHostChange> {
		let (subscriber, changes) = mpsc::unbounded();
		self.subscribers
			.lock()
			.expect("paired host subscribers mutex poisoned")
			.register((), subscriber);
		changes.boxed()
	}

	fn publish(&self, change: PairedHostChange) {
		self.subscribers
			.lock()
			.expect("paired host subscribers mutex poisoned")
			.send(&(), &change);
	}

	/// Serve the paired hosts of the active wallet until dropped.
	///
	/// Returns only when they cannot be served. A host that pairs is served
	/// from then on, one that is unpaired is no longer served, and one that
	/// disconnects is forgotten. Another wallet's hosts are served once that
	/// wallet is active, and none while no wallet is.
	///
	/// A removal in progress finishes even if serving stops. Its slot is
	/// released after the change is published.
	pub async fn serve(self: &Arc<Self>) -> Result<Infallible, ServePairedHostsError> {
		self.serve_with(|session, peer| self.serve_host(session, peer)).await
	}

	async fn serve_with<Served>(
		self: &Arc<Self>,
		serve_host: impl Fn(AuthoritySession, PairedSsoPeer) -> Served,
	) -> Result<Infallible, ServePairedHostsError>
	where
		Served: Future<Output = ServingEnd>,
	{
		let _serving = self.serving.try_lock().ok_or(ServePairedHostsError::AlreadyServing)?;
		let db = self.services.core_db()?;
		let mut wallet_changes = self.wallet.activation_changes().fuse();
		loop {
			let Some(session) = self.wallet.current_session() else {
				wallet_changes.next().await;
				continue;
			};
			let wallet = session.public_key;
			let serve_one = |host: PairedHost| {
				let peer = host.peer;
				let serve = serve_host(session.clone(), peer);
				async move {
					let ServingEnd::PeerDisconnected = serve.await else {
						return Ok(());
					};
					let hosts = self.clone();
					self.finish(async move {
						let _slot = hosts.slot_locks.lock(peer.statement_account_id).await;
						let db = hosts.services.core_db()?;
						hosts.forget(&db, wallet, host, PairedHostRemoval::PeerDisconnected).await
					})
					.await
					.unwrap_or(Err(DbError::Closed))
				}
			};
			let mut stored = store::observe_list(&db, wallet).fuse();
			let mut serving = FuturesUnordered::new();
			let mut stops = HashMap::<PairingId, AbortHandle>::new();
			loop {
				select_biased! {
					_ = wallet_changes.next() => break,
					paired = stored.next() => {
						let paired = paired.ok_or(DbError::Closed)??;
						stops.retain(|id, stop| {
							let kept = paired.iter().any(|host| host.pairing_id == *id);
							if !kept {
								stop.abort();
							}
							kept
						});
						for host in paired {
							stops.entry(host.pairing_id).or_insert_with(|| {
								let (task, stop) = future::abortable(serve_one(host));
								serving.push(task);
								stop
							});
						}
					},
					ended = serving.select_next_some() => {
						if let Ok(result) = ended {
							result?;
						}
					},
				}
			}
		}
	}

	/// Retry a subscription that ended while the host is still paired.
	async fn serve_host(&self, session: AuthoritySession, peer: PairedSsoPeer) -> ServingEnd {
		use crate::time::Timer;

		time::retry(
			|| async {
				let started = RealTimer.now();
				match self.responder.resume_pairing(&session, peer).await {
					Ok(ResponderExit::PeerDisconnected) => {
						return ControlFlow::Break(ServingEnd::PeerDisconnected);
					},
					Ok(ResponderExit::SubscriptionEnded) => {
						debug!("paired host subscription ended");
					},
					Err(ResumePairingError::Interrupted { reason }) => {
						warn!(%reason, "serving a paired host was interrupted");
					},
					Err(ResumePairingError::CannotServe { reason }) => {
						warn!(%reason, "a paired host cannot be served");
						return ControlFlow::Break(ServingEnd::CannotServe);
					},
				}
				ControlFlow::Continue(RealTimer.now().saturating_sub(started))
			},
			serving_pauses(),
		)
		.await
	}
}

#[cfg(test)]
mod tests;
