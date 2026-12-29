//! Pairing, serving and unpairing the hosts of the active wallet.

use core::{convert::Infallible, future::Future, ops::ControlFlow, time::Duration};
use std::sync::{Arc, Mutex, OnceLock};

use futures::{
	StreamExt,
	channel::{mpsc, oneshot},
	select,
	stream::BoxStream,
};
use tracing::{Instrument, debug, instrument::WithSubscriber, warn};

use super::{
	paired_host::{PairedHost, PairedHostChange, PairedHostRemoval},
	paired_host_slots::{PairedHostSlotError, PairedHostSlots},
	served_hosts::{ServedHosts, ServingEnd},
	store,
};
use crate::{
	host_logic::sso::pairing::PairingDeeplinkDecodeError,
	platform::{PairHostReview, PairedSsoPeer, UserConfirmationReview},
	runtime::{
		AccountHolder,
		authority::AuthoritySession,
		services::RuntimeServices,
		signing_host::WalletAccountHolder,
		sso_responder_service::{
			PairingCode, ResponderExit, ResumePairingError, SsoResponderService,
		},
	},
	store::{Db, DbError},
	time::{Backoff, RealTimer, retry, within},
	unix_time::current_unix_secs,
};

/// How long unpairing waits for the paired host to be told.
const DISCONNECT_NOTICE_LIMIT: Duration = Duration::from_secs(30);

/// Pauses before a paired host is served again after an interruption.
const SERVE_AGAIN_PAUSES: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(30));

/// A host served this long before an interruption is served again after the
/// first pause.
const RESET_PAUSES_AFTER: Duration = Duration::from_secs(30);

/// What a pairing host shows when it gets no statement slot.
const NO_FREE_SLOT_NOTICE: &str =
	"No free StatementStore slot. Remove a paired device or wait for a new allowance period.";

/// What a pairing host shows when pairing fails for another reason.
const PAIRING_FAILED_NOTICE: &str = "Pairing failed. Check the signing host for details.";

/// How a pairing ended that the core could attempt.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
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
	/// No wallet is active to pair with.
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
			PairingDeeplinkDecodeError::TrailingBytes => {
				Self::UnreadableCode { reason: error.to_string() }
			},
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[must_use]
pub enum ServePairedHostsError {
	/// Another call is serving them already.
	#[error("the paired hosts are already being served")]
	AlreadyServing,
	/// The paired hosts could not be read or removed.
	#[error("paired host storage failed: {reason}")]
	Storage {
		/// What went wrong, for a log.
		reason: String,
	},
}

impl From<DbError> for ServePairedHostsError {
	fn from(error: DbError) -> Self {
		Self::Storage { reason: error.to_string() }
	}
}

/// Pairs, serves and unpairs the hosts of the active wallet, and keeps their
/// records in the core database.
///
/// A host is its two keys, and a statement account has one paired host.
pub struct PairedHosts {
	services: Arc<RuntimeServices>,
	wallet: Arc<WalletAccountHolder>,
	slots: OnceLock<Arc<dyn PairedHostSlots>>,
	subscribers: Mutex<Vec<mpsc::UnboundedSender<PairedHostChange>>>,
	/// Held by the approved pairing that runs, so one that fails cannot take
	/// back what another has just answered.
	pairing: futures::lock::Mutex<()>,
	/// Held by the caller that serves.
	serving: futures::lock::Mutex<()>,
}

impl PairedHosts {
	/// The paired hosts of `wallet`.
	pub fn new(services: Arc<RuntimeServices>, wallet: Arc<WalletAccountHolder>) -> Self {
		Self {
			services,
			wallet,
			slots: OnceLock::new(),
			subscribers: Mutex::new(Vec::new()),
			pairing: futures::lock::Mutex::new(()),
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

	/// Pair with the host behind `deeplink`, once the user approves.
	///
	/// `responder` answers its handshake. The pairing host is told that
	/// pairing started before its statement slot is allocated, and that it
	/// failed when it fails after that. A host that pairs on the statement
	/// account of another takes its place.
	///
	/// A pairing the user approved runs to its end even when the caller stops
	/// waiting for it, so no host is left with a slot or a record and no
	/// answer. Only the runtime shutting down ends it early.
	pub async fn pair(
		self: &Arc<Self>,
		responder: &Arc<SsoResponderService>,
		deeplink: &str,
	) -> Result<PairHostOutcome, PairHostError> {
		let code = PairingCode::from_deeplink(deeplink)?;
		let wallet = self
			.wallet
			.current_session()
			.ok_or(PairHostError::NoActiveWallet)?
			.public_key;
		let db = self.services.core_db()?;
		let slots = self.slots.get().cloned().ok_or_else(|| PairHostError::SlotAllocation {
			reason: "the host allocates no statement slots".to_string(),
		})?;
		let review = UserConfirmationReview::PairHost(PairHostReview {
			peer: code.peer,
			metadata: code.metadata.clone(),
		});
		let approved = self
			.services
			.platform
			.confirm_user_action(review)
			.await
			.map_err(|error| PairHostError::Prompt { reason: error.reason })?;
		if !approved {
			return Ok(PairHostOutcome::Declined);
		}

		let (hosts, responder) = (self.clone(), responder.clone());
		let (outcome, pairing) = oneshot::channel();
		self.services.spawner.spawn(
			async move {
				let paired =
					hosts.pair_approved(&responder, &db, slots.as_ref(), wallet, &code).await;
				if let Err(Err(error)) = outcome.send(paired) {
					warn!(%error, "a pairing its caller stopped waiting for failed");
				}
			}
			.in_current_span()
			.with_current_subscriber(),
		);
		pairing.await.unwrap_or_else(|_| {
			Err(PairHostError::Unanswered { reason: "pairing stopped before its end".to_string() })
		})
	}

	/// Pair with the host of `code`, which the user approved under the
	/// wallet `approved_under`, and tell it how that went.
	async fn pair_approved(
		&self,
		responder: &SsoResponderService,
		db: &Db,
		slots: &dyn PairedHostSlots,
		approved_under: [u8; 32],
		code: &PairingCode,
	) -> Result<PairHostOutcome, PairHostError> {
		let _pairing = self.pairing.lock().await;
		let announced = responder
			.notify_pairing_allowance_allocation(code)
			.await
			.inspect_err(|reason| warn!(%reason, "pairing host was not told that pairing started"))
			.ok();
		let outcome = self.allocate_and_answer(responder, db, slots, approved_under, code).await;
		if let (Err(error), Some(announced)) = (&outcome, &announced) &&
			let Err(reason) =
				responder.notify_pairing_failed(announced, error.notice().to_string()).await
		{
			warn!(%reason, "pairing host was not told that pairing failed");
		}
		outcome
	}

	/// Give the host of `code` its slot, store it and answer it.
	///
	/// `approved_under` is the wallet that was active when the user approved.
	async fn allocate_and_answer(
		&self,
		responder: &SsoResponderService,
		db: &Db,
		slots: &dyn PairedHostSlots,
		approved_under: [u8; 32],
		code: &PairingCode,
	) -> Result<PairHostOutcome, PairHostError> {
		let peer = code.peer;
		// Read before the slot is asked for, so a pairing that then fails
		// does not take back the slot of a host that is paired.
		let slot_held = db
			.read(move |conn| {
				Ok(store::get(conn, &approved_under, &peer.statement_account_id)?.is_some())
			})
			.await?;
		slots.allocate(peer).await?;
		let (wallet_session, host, previous) = match self.save(db, code).await {
			Ok(saved) => saved,
			Err(error) => {
				if !slot_held {
					slots.release(peer).await;
				}
				return Err(error);
			},
		};
		let replaced = previous.as_ref().map(|previous| previous.peer).filter(|previous| *previous != peer);
		let already_paired = previous.is_some() && replaced.is_none();
		let answered = responder.establish_pairing(&wallet_session, code).await;
		if answered.is_err() && !already_paired {
			let wallet = wallet_session.public_key;
			let removed = db.write(move |tx| Ok(store::remove(tx, &wallet, &peer)?)).await;
			if let Err(error) = removed {
				warn!(%error, "record of a host that did not pair was not removed");
			}
			slots.release(peer).await;
		}
		if let Some(replaced) = replaced {
			self.publish(PairedHostChange::Removed {
				peer: replaced,
				removal: PairedHostRemoval::UnpairedHere,
			});
		}
		answered.map_err(|reason| PairHostError::Unanswered { reason })?;
		if already_paired {
			return Ok(PairHostOutcome::AlreadyPaired { host });
		}
		self.publish(PairedHostChange::Added(host.clone()));
		Ok(PairHostOutcome::Paired { host })
	}

	/// Store the host of `code` for the active wallet.
	///
	/// It is stored before it is answered, so no host holds an answer that no
	/// record can disconnect. The wallet is read here, after the slot is
	/// allocated, because a host may activate another wallet to find a free
	/// slot. Returns that wallet, the record, and the host its statement
	/// account held until now. A host that is stored already keeps its
	/// record.
	async fn save(
		&self,
		db: &Db,
		code: &PairingCode,
	) -> Result<(AuthoritySession, PairedHost, Option<PairedHost>), PairHostError> {
		let wallet_session = self.wallet.current_session().ok_or(PairHostError::NoActiveWallet)?;
		let wallet = wallet_session.public_key;
		let (peer, metadata) = (code.peer, code.metadata.clone());
		let (host, previous) = db
			.write(move |tx| {
				let previous = store::get(tx, &wallet, &peer.statement_account_id)?;
				if let Some(stored) = previous.as_ref().filter(|stored| stored.peer == peer) {
					return Ok((stored.clone(), previous));
				}
				let host = PairedHost { peer, metadata, paired_at: current_unix_secs() };
				store::save(tx, &wallet, &host)?;
				Ok((host, previous))
			})
			.await?;
		Ok((wallet_session, host, previous))
	}

	/// End the pairing with `peer`: tell it through `responder`, stop serving
	/// it and forget it.
	///
	/// The host is removed here even when it could not be told.
	pub async fn unpair(
		&self,
		responder: &SsoResponderService,
		peer: PairedSsoPeer,
	) -> Result<Unpaired, UnpairHostError> {
		let wallet = self
			.wallet
			.current_session()
			.ok_or(UnpairHostError::NoActiveWallet)?
			.public_key;
		let db = self.services.core_db()?;
		let stored = db
			.read(move |conn| Ok(store::get(conn, &wallet, &peer.statement_account_id)?))
			.await?;
		if stored.is_none_or(|stored| stored.peer != peer) {
			return Err(UnpairHostError::NotPaired);
		}
		let notice = within(DISCONNECT_NOTICE_LIMIT, responder.disconnect_paired_host(peer));
		let notified = match notice.await {
			Some(Ok(())) => true,
			Some(Err(reason)) => {
				warn!(%reason, "paired host was not told that it is unpaired");
				false
			},
			None => false,
		};
		let removal = PairedHostRemoval::UnpairedHere;
		if let Some(slots) = self.forget(&db, wallet, peer, removal).await? {
			slots.release(peer).await;
		}
		Ok(if notified { Unpaired::Notified } else { Unpaired::Unnotified })
	}

	/// Remove the record of `peer` and tell subscribers.
	///
	/// Returns the slots for the caller to release its slot from: none when
	/// it was not paired, or when no slots are installed.
	async fn forget(
		&self,
		db: &Db,
		wallet: [u8; 32],
		peer: PairedSsoPeer,
		removal: PairedHostRemoval,
	) -> Result<Option<Arc<dyn PairedHostSlots>>, DbError> {
		let removed = db.write(move |tx| Ok(store::remove(tx, &wallet, &peer)?)).await?;
		if !removed {
			return Ok(None);
		}
		self.publish(PairedHostChange::Removed { peer, removal });
		Ok(self.slots.get().cloned())
	}

	/// The hosts paired with the active wallet, oldest first.
	///
	/// None while no wallet is active.
	pub async fn list(&self) -> Result<Vec<PairedHost>, DbError> {
		let db = self.services.core_db()?;
		let Some(wallet_session) = self.wallet.current_session() else {
			return Ok(Vec::new());
		};
		let wallet = wallet_session.public_key;
		db.read(move |conn| Ok(store::list(conn, &wallet)?)).await
	}

	/// Every change to the paired hosts from now on.
	pub fn observe(&self) -> BoxStream<'static, PairedHostChange> {
		let (subscriber, changes) = mpsc::unbounded();
		self.subscribers
			.lock()
			.expect("paired host subscribers mutex poisoned")
			.push(subscriber);
		changes.boxed()
	}

	fn publish(&self, change: PairedHostChange) {
		self.subscribers
			.lock()
			.expect("paired host subscribers mutex poisoned")
			.retain(|subscriber| subscriber.unbounded_send(change.clone()).is_ok());
	}

	/// Serve the paired hosts of the active wallet through `responder`, until
	/// dropped.
	///
	/// Returns only when they cannot be served. A host that pairs is served
	/// from then on, one that is unpaired is no longer served, and one that
	/// disconnects is forgotten. Another wallet's hosts are served once that
	/// wallet is active, and none while no wallet is.
	///
	/// The slot of a host that disconnects is released on the runtime's
	/// spawner after its removal is published, so the release can still be
	/// running when the change arrives. Dropped while it removes that host's
	/// record, serving can leave the record removed with no change published
	/// and the slot held.
	pub async fn serve(
		&self,
		responder: &SsoResponderService,
	) -> Result<Infallible, ServePairedHostsError> {
		self.serve_with(|peer| self.serve_host(responder, peer)).await
	}

	/// [`Self::serve`], serving each host with `serve_host`.
	async fn serve_with<'a, Served>(
		&'a self,
		serve_host: impl Fn(PairedSsoPeer) -> Served,
	) -> Result<Infallible, ServePairedHostsError>
	where
		Served: Future<Output = ServingEnd> + Send + 'a,
	{
		use futures::FutureExt;

		let _serving = self.serving.try_lock().ok_or(ServePairedHostsError::AlreadyServing)?;
		let db = self.services.core_db()?;
		let mut wallet_changes = self.wallet.session_state().subscribe().fuse();
		let mut served = ServedHosts::default();
		let mut served_activation = None;
		let mut wallet = None;
		let mut stored = futures::stream::pending().boxed().fuse();
		loop {
			let wallet_session = self.wallet.current_session();
			let activation = wallet_session.as_ref().map(|session| session.validation_id.clone());
			if activation != served_activation {
				served = ServedHosts::default();
				served_activation = activation;
				wallet = wallet_session.map(|session| session.public_key);
				stored = match wallet {
					Some(wallet) => store::observe_list(&db, wallet),
					None => futures::stream::pending().boxed(),
				}
				.fuse();
			}
			select! {
				_ = wallet_changes.next() => {},
				paired = stored.next() => {
					let paired = paired.ok_or(DbError::Closed)??;
					served.keep_only(&paired);
					for host in paired {
						served.start(host.peer, &serve_host);
					}
				},
				ended = served.next_ended().fuse() => {
					if let ((peer, ServingEnd::PeerDisconnected), Some(wallet)) = (ended, wallet) {
						let removal = PairedHostRemoval::PeerDisconnected;
						if let Some(slots) = self.forget(&db, wallet, peer, removal).await? {
							// Released on its own, so that serving neither waits for the host's
							// work nor takes the release down with it when it is dropped.
							self.services.spawner.spawn(async move { slots.release(peer).await });
						}
					}
				},
			}
		}
	}

	/// Serve `peer` through `responder` until its serving ends, and again
	/// after an interruption.
	async fn serve_host(&self, responder: &SsoResponderService, peer: PairedSsoPeer) -> ServingEnd {
		use crate::time::Timer;

		let mut pauses = SERVE_AGAIN_PAUSES;
		retry(
			|| async {
				let started = RealTimer.now();
				match responder.resume_pairing(peer).await {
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
			|served_for| {
				if served_for > RESET_PAUSES_AFTER {
					pauses.reset();
				}
				pauses.next_pause()
			},
		)
		.await
	}
}

#[cfg(test)]
mod tests;
