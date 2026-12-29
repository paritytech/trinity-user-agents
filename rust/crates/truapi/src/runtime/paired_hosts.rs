//! The hosts paired with the active wallet: pairing, serving and unpairing
//! them, and their records in the core database.

mod store;

use core::{future::Future, ops::ControlFlow, time::Duration};
use std::{
	collections::HashMap,
	sync::{Arc, Mutex, OnceLock},
};

use futures::{
	FutureExt, StreamExt,
	channel::mpsc,
	future::{AbortHandle, Abortable, BoxFuture},
	select,
	stream::{BoxStream, FuturesUnordered},
};
use tracing::{debug, warn};

use super::{
	AccountHolder,
	authority::AuthoritySession,
	services::RuntimeServices,
	signing_host::WalletAccountHolder,
	sso_responder_service::{
		PairingCode, ResponderExit, ResumePairingError, SsoResponderService,
	},
};
use crate::{
	host_logic::sso::pairing::PairingDeeplinkDecodeError,
	platform::{PairHostReview, PairedSsoPeer, PairingProposalMetadata, UserConfirmationReview},
	store::{Db, DbError},
	time::{Backoff, RealTimer, Timer, retry, within},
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

/// A paired host, as the core stores it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairedHost {
	/// The two keys its session is established and resumed on.
	pub peer: PairedSsoPeer,
	/// How the host described itself when it paired. Nothing verifies it.
	pub metadata: PairingProposalMetadata,
	/// When it paired, in seconds since the Unix epoch.
	pub paired_at: u64,
}

/// A change to the paired hosts.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PairedHostChange {
	/// A host paired, and its handshake is answered.
	Added(PairedHost),
	/// A paired host was removed.
	Removed {
		/// The host that was removed.
		peer: PairedSsoPeer,
		/// Why it was removed.
		removal: PairedHostRemoval,
	},
}

/// Why a paired host was removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PairedHostRemoval {
	/// The user removed the host on this device.
	UnpairedHere,
	/// The paired host ended the session.
	PeerDisconnected,
}

/// The statement slots a host gives its paired hosts. A paired host posts its
/// requests under one, and the host allocates it until the core does.
#[async_trait::async_trait]
pub trait PairedHostSlots: Send + Sync {
	/// Give `peer` a statement slot. Called for every pairing the user
	/// approves, also of a host that is already paired, so allocating twice
	/// leaves `peer` one slot.
	async fn allocate(&self, peer: PairedSsoPeer) -> Result<(), PairedHostSlotError>;

	/// Take back the slot of `peer`, which is no longer paired.
	async fn release(&self, peer: PairedSsoPeer);
}

/// Why a paired host got no statement slot.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
#[must_use]
pub enum PairedHostSlotError {
	/// Every slot is taken. Removing a paired host frees one.
	#[error("no statement slot is free")]
	NoFreeSlot,
	/// The allocation failed for another reason.
	#[error("{reason}")]
	Failed {
		/// What went wrong, for a log.
		reason: String,
	},
}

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

/// How an unpairing ended. Either way the host is no longer paired here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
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
pub struct PairedHosts {
	services: Arc<RuntimeServices>,
	wallet: Arc<WalletAccountHolder>,
	responder: Arc<SsoResponderService>,
	slots: OnceLock<Arc<dyn PairedHostSlots>>,
	subscribers: Mutex<Vec<mpsc::UnboundedSender<PairedHostChange>>>,
	serving: futures::lock::Mutex<()>,
}

impl PairedHosts {
	/// The paired hosts of `wallet`, answered and served by `responder`.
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
			subscribers: Mutex::new(Vec::new()),
			serving: futures::lock::Mutex::new(()),
		}
	}

	/// Install the host's statement slots for paired hosts. Set-once, so a
	/// slot is released by the allocator that gave it. Returns whether this
	/// call installed them.
	pub fn install_slots(&self, slots: Arc<dyn PairedHostSlots>) -> bool {
		self.slots.set(slots).is_ok()
	}

	/// Pair with the host behind `deeplink`, once the user approves.
	///
	/// The pairing host is told that pairing started before its statement slot
	/// is allocated, and that it failed when it fails after that.
	pub async fn pair(&self, deeplink: &str) -> Result<PairHostOutcome, PairHostError> {
		let code = PairingCode::from_deeplink(deeplink)?;
		self.wallet.current_session().ok_or(PairHostError::NoActiveWallet)?;
		let db = self.services.core_db()?;
		let slots = self.slots.get().ok_or_else(|| PairHostError::SlotAllocation {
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

		let announced = self
			.responder
			.notify_pairing_allowance_allocation(&code)
			.await
			.inspect_err(|reason| warn!(%reason, "pairing host was not told that pairing started"))
			.ok();
		let outcome = self.allocate_and_answer(&db, slots.as_ref(), &code).await;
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
		code: &PairingCode,
	) -> Result<PairHostOutcome, PairHostError> {
		let peer = code.peer;
		slots.allocate(peer).await?;
		let (wallet_session, host, already_paired) = match self.save(db, code).await {
			Ok(saved) => saved,
			Err(error) => {
				slots.release(peer).await;
				return Err(error);
			},
		};
		if let Err(reason) = self.responder.establish_pairing(&wallet_session, code).await {
			if !already_paired {
				let wallet = wallet_session.public_key;
				let removed = db
					.write(move |tx| Ok(store::remove(tx, &wallet, &peer.statement_account_id)?))
					.await;
				if let Err(error) = removed {
					warn!(%error, "record of a host that did not pair was not removed");
				}
				slots.release(peer).await;
			}
			return Err(PairHostError::Unanswered { reason });
		}
		if already_paired {
			return Ok(PairHostOutcome::AlreadyPaired { host });
		}
		self.publish(PairedHostChange::Added(host.clone()));
		Ok(PairHostOutcome::Paired { host })
	}

	/// Store the host of `code` for the active wallet, before it is answered,
	/// so no host holds an answer that no record can disconnect. Returns the
	/// wallet it is stored for, its record and whether it was already paired.
	///
	/// The wallet is read here, after the slot is allocated, because a host
	/// may activate another wallet to find a free slot.
	async fn save(
		&self,
		db: &Db,
		code: &PairingCode,
	) -> Result<(AuthoritySession, PairedHost, bool), PairHostError> {
		let wallet_session = self.wallet.current_session().ok_or(PairHostError::NoActiveWallet)?;
		let wallet = wallet_session.public_key;
		let (peer, metadata) = (code.peer, code.metadata.clone());
		let (host, already_paired) = db
			.write(move |tx| {
				let first_paired_at = store::paired_at(tx, &wallet, &peer.statement_account_id)?;
				let paired_at = first_paired_at.unwrap_or_else(current_unix_secs);
				let host = PairedHost { peer, metadata, paired_at };
				store::save(tx, &wallet, &host)?;
				Ok((host, first_paired_at.is_some()))
			})
			.await?;
		Ok((wallet_session, host, already_paired))
	}

	/// End the pairing with `peer`: tell it, stop serving it and forget it.
	///
	/// The host is removed here even when it could not be told.
	pub async fn unpair(&self, peer: PairedSsoPeer) -> Result<Unpaired, UnpairHostError> {
		let wallet = self
			.wallet
			.current_session()
			.ok_or(UnpairHostError::NoActiveWallet)?
			.public_key;
		let db = self.services.core_db()?;
		let paired = db
			.read(move |conn| Ok(store::paired_at(conn, &wallet, &peer.statement_account_id)?))
			.await?;
		if paired.is_none() {
			return Err(UnpairHostError::NotPaired);
		}
		let notice = within(DISCONNECT_NOTICE_LIMIT, self.responder.disconnect_paired_host(peer));
		let notified = match notice.await {
			Some(Ok(())) => true,
			Some(Err(reason)) => {
				warn!(%reason, "paired host was not told that it is unpaired");
				false
			},
			None => false,
		};
		self.forget(&db, wallet, peer, PairedHostRemoval::UnpairedHere).await?;
		Ok(if notified { Unpaired::Notified } else { Unpaired::Unnotified })
	}

	/// Remove the record of `peer`, tell subscribers and release its slot.
	async fn forget(
		&self,
		db: &Db,
		wallet: [u8; 32],
		peer: PairedSsoPeer,
		removal: PairedHostRemoval,
	) -> Result<(), DbError> {
		let removed = db
			.write(move |tx| Ok(store::remove(tx, &wallet, &peer.statement_account_id)?))
			.await?;
		if removed {
			self.publish(PairedHostChange::Removed { peer, removal });
			if let Some(slots) = self.slots.get() {
				slots.release(peer).await;
			}
		}
		Ok(())
	}

	/// The hosts paired with the active wallet, oldest first. None while no
	/// wallet is active.
	pub async fn list(&self) -> Result<Vec<PairedHost>, DbError> {
		let db = self.services.core_db()?;
		match self.wallet.current_session() {
			Some(session) => list(&db, session.public_key).await,
			None => Ok(Vec::new()),
		}
	}

	/// Every change to the paired hosts from now on, until the stream is
	/// dropped.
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

	/// Serve the paired hosts of the active wallet until dropped, returning
	/// only when they cannot be served.
	///
	/// A host that pairs is served from then on, one that is unpaired is no
	/// longer served, and one that disconnects is forgotten. Another wallet's
	/// hosts are served once that wallet is active, and none while no wallet
	/// is.
	pub async fn serve(&self) -> ServePairedHostsError {
		self.serve_with(|peer| self.serve_until_disconnected(peer)).await
	}

	/// [`Self::serve`], serving each host with `serve_host`, which returns
	/// whether the host disconnected.
	async fn serve_with<'a, Served>(
		&'a self,
		serve_host: impl Fn(PairedSsoPeer) -> Served,
	) -> ServePairedHostsError
	where
		Served: Future<Output = bool> + Send + 'a,
	{
		let Some(_serving) = self.serving.try_lock() else {
			return ServePairedHostsError::AlreadyServing;
		};
		let db = match self.services.core_db() {
			Ok(db) => db,
			Err(error) => return error.into(),
		};
		// Followed before the hosts are first listed, so a host that pairs
		// meanwhile is not missed.
		let mut changes = self.observe().fuse();
		let mut wallet_changes = self.wallet.session_state().subscribe().fuse();
		let mut served = ServedHosts::default();
		let mut served_activation = None;
		loop {
			let wallet_session = self.wallet.current_session();
			let activation = wallet_session.as_ref().map(|session| session.validation_id.clone());
			if activation != served_activation {
				served = ServedHosts::default();
				served_activation = activation;
			}
			let wallet = wallet_session.map(|session| session.public_key);
			let paired = match wallet {
				Some(wallet) => match list(&db, wallet).await {
					Ok(paired) => paired,
					Err(error) => return error.into(),
				},
				None => Vec::new(),
			};
			served.keep_only(&paired);
			for host in paired {
				served.start(host.peer, &serve_host);
			}
			select! {
				_ = wallet_changes.next() => {},
				_ = changes.next() => {},
				ended = served.hosts.select_next_some() => {
					let (Ok((peer, true)), Some(wallet)) = (ended, wallet) else { continue };
					served.stop(peer);
					let forgotten =
						self.forget(&db, wallet, peer, PairedHostRemoval::PeerDisconnected).await;
					if let Err(error) = forgotten {
						return error.into();
					}
				},
			}
		}
	}

	/// Serve `peer` until it disconnects, and again after an interruption.
	/// Returns whether it disconnected: `false` when its session cannot be
	/// served under the active wallet.
	async fn serve_until_disconnected(&self, peer: PairedSsoPeer) -> bool {
		let mut pauses = SERVE_AGAIN_PAUSES;
		retry(
			|| async {
				let started = RealTimer.now();
				match self.responder.resume_pairing(peer).await {
					Ok(ResponderExit::PeerDisconnected) => return ControlFlow::Break(true),
					Ok(ResponderExit::SubscriptionEnded) => {
						debug!("paired host subscription ended");
					},
					Err(ResumePairingError::Interrupted { reason }) => {
						warn!(%reason, "serving a paired host was interrupted");
					},
					Err(ResumePairingError::CannotServe { reason }) => {
						warn!(%reason, "a paired host cannot be served");
						return ControlFlow::Break(false);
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

async fn list(db: &Db, wallet: [u8; 32]) -> Result<Vec<PairedHost>, DbError> {
	db.read(move |conn| Ok(store::list(conn, &wallet)?)).await
}

/// The hosts being served, each until it disconnects or is stopped.
#[derive(Default)]
struct ServedHosts<'a> {
	hosts: FuturesUnordered<Abortable<BoxFuture<'a, (PairedSsoPeer, bool)>>>,
	stops: HashMap<[u8; 32], AbortHandle>,
}

impl<'a> ServedHosts<'a> {
	/// Serve `peer` with `serve_host`, unless it is served already.
	fn start<Served>(&mut self, peer: PairedSsoPeer, serve_host: impl Fn(PairedSsoPeer) -> Served)
	where
		Served: Future<Output = bool> + Send + 'a,
	{
		self.stops.entry(peer.statement_account_id).or_insert_with(|| {
			let (stop, registration) = AbortHandle::new_pair();
			let serving = serve_host(peer).map(move |disconnected| (peer, disconnected));
			self.hosts.push(Abortable::new(serving.boxed(), registration));
			stop
		});
	}

	/// Stop serving `peer`.
	fn stop(&mut self, peer: PairedSsoPeer) {
		if let Some(stop) = self.stops.remove(&peer.statement_account_id) {
			stop.abort();
		}
	}

	/// Stop serving every host that is not in `paired`.
	fn keep_only(&mut self, paired: &[PairedHost]) {
		self.stops.retain(|statement_account_id, stop| {
			let kept = paired
				.iter()
				.any(|host| host.peer.statement_account_id == *statement_account_id);
			if !kept {
				stop.abort();
			}
			kept
		});
	}
}

impl Drop for ServedHosts<'_> {
	fn drop(&mut self) {
		for stop in self.stops.values() {
			stop.abort();
		}
	}
}

#[cfg(test)]
mod tests;
