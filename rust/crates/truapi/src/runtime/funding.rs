//! Host-global registry of funding sessions.
//!
//! A session outlives the surface that opened it and is not scoped to one
//! product connection: the Balance card opens one, and a product that reloads
//! attaches to it with `status_subscribe`. So the registry hangs off
//! [`RuntimeServices`] rather than off a product runtime.
//!
//! Every change goes through [`FundingRegistry::commit`], which serialises
//! writes so persisted snapshots land in order, persists before anyone hears of
//! the change, and then notifies subscribers and, once the write lock is
//! released, the host. Background work is never started from a commit
//! directly: a commit wakes the reconciler, one task that derives from the
//! sessions which worker holds, settlement followers, engine lookups, worker
//! hand-overs and timers must exist, and brings them in line one pass at a
//! time.

#[cfg(not(target_arch = "wasm32"))]
mod store;
#[cfg(test)]
pub(crate) use store::put_session_row;
#[cfg(test)]
pub(crate) use store::{fail_writes, stored_sessions};

/// A wasm core has no core database, so it holds no funding session: every
/// commit fails before it changes anything.
#[cfg(target_arch = "wasm32")]
mod store {
	use super::PackedSession;
	use crate::host_logic::funding::{FundingSession, FundingSessionError};

	pub(super) enum Db {}

	pub(super) async fn load(
		db: &Db,
	) -> Result<(Vec<FundingSession>, Vec<PackedSession>), FundingSessionError> {
		match *db {}
	}

	pub(super) async fn write(
		db: &Db,
		_sessions: &[&FundingSession],
		_removed: Vec<String>,
		_summaries: &[PackedSession],
	) -> Result<(), FundingSessionError> {
		match *db {}
	}
}

use std::{
	collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
	sync::{
		Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
};

use core::{hash::Hash, ops::ControlFlow, time::Duration};

use futures::{
	channel::{mpsc, oneshot},
	future::{self, BoxFuture, Either},
	lock::Mutex as AsyncMutex,
	stream::{self, BoxStream, StreamExt},
};
use parity_scale_codec::{Decode, Encode};
use truapi::latest::{
	FundingAssignment, FundingCancelAnswer, FundingCancelDecision, FundingDirection,
	FundingFailure, FundingFrameOutcome, FundingQuoteAnswer, FundingQuoteAsk, FundingUpdate,
	GenericError, HostFundingReportError, HostFundingStatusSubscribeItem,
	HostPaymentStatusSubscribeError, HostPaymentStatusSubscribeItem,
	HostPaymentTopUpStatusSubscribeError, HostPaymentTopUpStatusSubscribeItem,
};

use super::{
	WorkerHold,
	funding_telemetry::{Common, FrameClose, FrameTarget, FundingAttributes as _, Telemetry},
	services::RuntimeServices,
};
use crate::{
	host_logic::{
		funding::{
			AdoptedFunding, CancelCall, CancelConfirmation, CancelOutcome, CancelTerms,
			FundingChoice, FundingSession, FundingSessionError, FundingSessionSummary, Settlement,
			StartRecord, StartedFunds, UNACKNOWLEDGED_LIMIT, getcash_jobs, retained,
		},
		funding_providers::FundingSelection,
	},
	logging::CoreEvent,
	markers,
	platform::{
		ExecutableKind, FundingPlatform, FundingPresentOutcome, FundingPresentation,
		ProductContext, ProductId, ProductStorageScope,
	},
	runtime::payment_id::host_payment_id,
	time::{Backoff, retry, within},
	unix_time::current_unix_millis,
	wake::WakeSignal,
};

/// Wait before retrying an expiry sweep whose write failed.
const SWEEP_RETRY_MS: u64 = 30_000;
/// First wait before reading a top-up's or payment's status again, when the
/// last read ended without an outcome.
const FOLLOW_RETRY_FIRST: Duration = Duration::from_secs(1);
/// Longest wait between those reads.
const FOLLOW_RETRY_LONGEST: Duration = Duration::from_mins(5);
/// How long a top-up or payment the host does not know is waited for after a
/// report named it, or after the core recorded it with no host call in
/// flight, before it counts as having moved nothing. A payment the provider
/// requested can wait this long on the user's approval.
const UNKNOWN_FUNDS_GRACE_MS: u64 = 60 * 60 * 1_000;
/// How long the host's engine may take to say whether it holds funds.
const ENGINE_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Wait before asking the engine again about recorded funds it could not
/// place.
const RESOLVE_RETRY_MS: u64 = 30_000;
/// How long a provider's worker may take to answer one call before it counts
/// as unanswered.
const CALL_TIMEOUT: Duration = Duration::from_mins(1);
/// Wait before handing a worker its sessions again after a call went
/// unanswered.
const CATCH_UP_RETRY_MS: u64 = 5_000;

/// An ended session in the session pack, with whether the host has told the
/// user how it ended. One it has not is handed to it again when funding
/// resumes.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
struct PackedSession {
	/// The session as history keeps it.
	summary: FundingSessionSummary,
	/// Whether the host told the user how the session ended.
	acknowledged: bool,
	/// Whether money moved for the session, which its summary does not
	/// store.
	money_moved: bool,
}

impl From<&FundingSession> for PackedSession {
	fn from(session: &FundingSession) -> Self {
		Self {
			summary: session.summary(),
			acknowledged: session.acknowledged,
			money_moved: session.money_moved(),
		}
	}
}

type Subscribers = HashMap<String, Vec<mpsc::UnboundedSender<HostFundingStatusSubscribeItem>>>;

/// A provider worker's connection, through which the core calls it. Each
/// call takes the worker's one answer; a worker that errs, goes away or never
/// answers gives none.
pub trait FundingProviderLink: Send + Sync {
	/// Hand the worker a session. Returns whether it took it.
	fn assign(&self, session: FundingAssignment) -> BoxFuture<'static, bool>;
	/// Ask the worker to price `ask`, and take its answer.
	fn quote(&self, ask: FundingQuoteAsk) -> BoxFuture<'static, Option<FundingQuoteAnswer>>;
	/// Ask the worker to stop a session, and take its answer.
	fn cancel(&self, intent: String) -> BoxFuture<'static, Option<FundingCancelAnswer>>;
	/// Tell the worker the user's answer to its cancel offer. Returns whether
	/// it heard it.
	fn settle_cancel(
		&self,
		intent: String,
		decision: FundingCancelDecision,
	) -> BoxFuture<'static, bool>;
}

/// A provider's worker connection, and how far handing it what it serves
/// has got.
struct Link {
	link: Arc<dyn FundingProviderLink>,
	/// Tells this connection from a later one of the same provider.
	generation: u64,
	catch_up: CatchUp,
}

/// Every provider's worker connection, and who waits for one to connect.
#[derive(Default)]
struct Links {
	/// The generation the next link takes.
	next_generation: u64,
	/// Each provider's worker connection, by product id.
	by_provider: HashMap<ProductId, Link>,
	/// Callers waiting for a provider's worker to connect, by product id.
	waiters: HashMap<ProductId, WakeSignal>,
}

impl Links {
	fn selected(&self, provider_id: &ProductId, link: &Arc<dyn FundingProviderLink>) -> bool {
		self.by_provider
			.get(provider_id)
			.is_some_and(|held| Arc::ptr_eq(&held.link, link))
	}

	/// Link `generation` of `provider_id`, unless a later link replaced it.
	fn current(&mut self, provider_id: &ProductId, generation: u64) -> Option<&mut Link> {
		self.by_provider
			.get_mut(provider_id)
			.filter(|held| held.generation == generation)
	}
}

/// Whether a worker connection has been handed every session it serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatchUp {
	/// The worker has not said it is ready.
	Connecting,
	/// Due once the clock passes `not_before_ms`, in Unix milliseconds.
	Due { not_before_ms: u64 },
	/// Being handed over.
	Running,
	/// Being handed over, and due again once that ends, as a call outside
	/// it went unanswered meanwhile.
	RunningThenDue,
	/// Every call was answered on this connection.
	Done,
}

/// A call the core puts to a provider's worker about one session.
enum ProviderCall {
	Assign(Box<FundingAssignment>),
	Cancel(String, CancelCall),
}

/// How to reach the reconciler task, and when it asked to run again.
#[derive(Default)]
struct Reconciler {
	/// Wakes the task, once one runs.
	wake: Option<mpsc::UnboundedSender<()>>,
	/// The earliest time a background step asked to be tried again, in Unix
	/// milliseconds.
	retry_at: Option<u64>,
}

/// Session changes the host has not been told of yet, in commit order.
#[derive(Default)]
struct Announcements {
	/// Each change, with the status a product is told.
	pending: VecDeque<(String, HostFundingStatusSubscribeItem)>,
	/// Whether a caller is delivering them.
	delivering: bool,
	/// The [`FundingRegistry::is_in_progress`] the host was last told.
	in_progress: Option<bool>,
}

/// One change the host is told of.
enum Announcement {
	Session(String, HostFundingStatusSubscribeItem),
	InProgress(bool),
}

/// What changed in what a host draws its funding screens from, which it
/// reads back from the core. Native hosts get it through their funding
/// callbacks; a host without one gets only
/// [`FundingPlatform::funding_session_changed`].
pub trait FundingFeed: Send + Sync {
	/// Session `intent` changed. Every session the host has to hear of comes
	/// through here once more when funding resumes.
	fn funding_session_changed(&self, intent: String);

	/// Whether a provider still works on any session: once funding resumes,
	/// and again whenever it changes. A host that remembers it starts
	/// funding at its next launch, so the providers carry on from their last
	/// checkpoint without waiting for a product.
	fn funding_in_progress_changed(&self, in_progress: bool);

	/// What session `intent`'s overlay offers changed: before the overlay
	/// shows, after each selection the host reports while it is up, and
	/// after each quote list, which can teach the core new limits.
	fn funding_options_changed(&self, intent: String);

	/// The host's configuration changed the funding providers it offers.
	fn funding_providers_changed(&self) {}
}

/// What commits change, behind one lock: a commit replaces it and tells the
/// watchers under that lock, so a reader never sees one part of a commit
/// without the rest.
#[derive(Default)]
struct Held {
	/// Sessions held in full, by intent.
	sessions: HashMap<String, FundingSession>,
	/// Ended sessions compacted out of `sessions`, by intent. Should a
	/// session sit in both, the full record wins.
	pack: HashMap<String, PackedSession>,
	/// Sessions whose overlay is still up, with what the user picked in it so
	/// far: live in memory, so the overlay can quote and pick a provider for
	/// them, but not stored until the user starts them. Closing the overlay
	/// drops its selection with it.
	presenting: HashMap<String, Option<FundingSelection>>,
	subscribers: Subscribers,
	/// Sessions past the moment they count as taking longer whose host has
	/// heard so, as nothing else changes in them then.
	told_longer: HashSet<String>,
}

/// What a commit's edit works on: copies of the sessions and their
/// overlays, which become current once what changed is stored, and the pack
/// as it stands, with the rows the edit rewrites kept apart. A commit whose
/// write fails drops it, so none of it reaches memory.
pub struct Draft<'a> {
	/// Sessions held in full, by intent.
	pub sessions: HashMap<String, FundingSession>,
	/// Sessions whose overlay is up, with what the user picked in each.
	presenting: HashMap<String, Option<FundingSelection>>,
	pack: &'a HashMap<String, PackedSession>,
	/// Rows of the pack this edit rewrites, by intent.
	repacked: HashMap<String, PackedSession>,
}

impl Draft<'_> {
	/// Compacted session `intent`, as this edit leaves it.
	fn packed(&self, intent: &str) -> Option<&PackedSession> {
		self.repacked.get(intent).or_else(|| self.pack.get(intent))
	}
}

/// What a commit makes current once it is stored.
struct Update {
	/// The sessions still held in full.
	kept: HashMap<String, FundingSession>,
	/// Sessions compacted as they ended.
	ended: Vec<FundingSession>,
	presenting: HashMap<String, Option<FundingSelection>>,
	/// Kept sessions whose row is written.
	put: Vec<String>,
	/// Sessions whose row is deleted.
	removed: Vec<String>,
	/// Pack rows written: the sessions compacted, then those rewritten.
	packed: Vec<PackedSession>,
}

impl Update {
	/// Whether anything is written.
	fn writes(&self) -> bool {
		!self.put.is_empty() || !self.removed.is_empty() || !self.packed.is_empty()
	}
}

impl Held {
	/// What making `sessions`, `presenting` and `repacked` current changes,
	/// compacting what ended by `now_ms`.
	fn update(
		&self,
		sessions: HashMap<String, FundingSession>,
		presenting: HashMap<String, Option<FundingSelection>>,
		repacked: HashMap<String, PackedSession>,
		now_ms: u64,
	) -> Update {
		let (kept, ended) = retained(sessions.into_values(), now_ms);
		let kept: HashMap<String, FundingSession> =
			kept.into_iter().map(|session| (session.intent.clone(), session)).collect();
		// An assigned session is stored even while its overlay is up, as its
		// provider's reports are stored before they are answered. A session
		// only shown in the overlay is not stored, so holding one changes
		// nothing worth writing.
		let stored = |presenting: &HashMap<String, _>, session: &FundingSession| {
			!presenting.contains_key(&session.intent) || session.provider_id.is_some()
		};
		let put = kept
			.values()
			.filter(|session| {
				stored(&presenting, session) &&
					self.sessions
						.get(&session.intent)
						.is_none_or(|held| held != *session || !stored(&self.presenting, held))
			})
			.map(|session| session.intent.clone())
			.collect();
		let removed = self
			.sessions
			.values()
			.filter(|held| {
				stored(&self.presenting, held) &&
					!kept.get(&held.intent).is_some_and(|session| stored(&presenting, session))
			})
			.map(|held| held.intent.clone())
			.collect();
		let packed = ended.iter().map(PackedSession::from).chain(repacked.into_values()).collect();
		Update { kept, ended, presenting, put, removed, packed }
	}

	/// Make stored `update` current. Returns the sessions it compacted as
	/// they ended, by intent.
	fn apply(&mut self, update: Update) -> HashMap<String, FundingSession> {
		let Update { kept, ended, presenting, packed, .. } = update;
		self.pack
			.extend(packed.into_iter().map(|packed| (packed.summary.intent.clone(), packed)));
		self.sessions = kept;
		// A selection the host reported while the write was in flight stands.
		self.presenting = presenting
			.into_iter()
			.map(|(intent, selection)| {
				let current = self.presenting.remove(&intent).unwrap_or(selection);
				(intent, current)
			})
			.collect();
		ended.into_iter().map(|session| (session.intent.clone(), session)).collect()
	}
}

/// Host-global funding sessions, their subscribers and the host surface.
#[derive(Default)]
pub struct FundingRegistry {
	/// The sessions, their overlays and their watchers.
	held: Mutex<Held>,
	announcements: Mutex<Announcements>,
	/// Held across every load and write, so persisted snapshots land in
	/// order.
	writes: AsyncMutex<()>,
	/// Whether persisted sessions have been loaded. Set under
	/// [`Self::writes`], and readable without it.
	loaded: AtomicBool,
	platform: OnceLock<Arc<dyn FundingPlatform>>,
	feed: OnceLock<Arc<dyn FundingFeed>>,
	/// The core database the sessions are stored in.
	db: OnceLock<store::Db>,
	/// Each provider's worker connection, and who waits for one.
	links: Mutex<Links>,
	/// Each session's hold on its provider's worker, kept in line with the
	/// sessions by [`Self::hold_workers`].
	holding: Mutex<HashMap<String, WorkerHold>>,
	/// Sessions whose top-ups or payment are being followed to an outcome.
	following: Mutex<HashSet<String>>,
	/// Ids of funds whose host call is in flight, so no second call under
	/// one id runs meanwhile and the reconciler leaves their record alone.
	starting: Mutex<HashSet<[u8; 32]>>,
	/// Recorded funds the host has not taken, by id, with when the reconciler
	/// may next ask the engine about them: `u64::MAX` while it is asking.
	resolving: Mutex<HashMap<[u8; 32], u64>>,
	/// The reconciler task's handle and when it is next due.
	reconciler: Mutex<Reconciler>,
	/// The services the registry belongs to, for worker references and
	/// following top-ups and payments. Empty in a registry built on its own.
	services: Weak<RuntimeServices>,
	/// Each session's provider frames, the one on screen and the one held
	/// until the host opens it, under one lock so a frame moves from held to
	/// open, or is closed, in one step.
	frames: Mutex<HashMap<String, SessionFrames>>,
	/// The number the next provider frame takes, so a frame that replaced
	/// another outlives it.
	next_frame: AtomicU64,
	/// Each overlay that is up, by session: a cancel closes it by taking its
	/// sender, and the overlay settles by taking it back. Whoever removes it
	/// under this lock decides, so a cancel and the host's answer never both
	/// ask the provider.
	overlays: Mutex<HashMap<String, CloseOverlay>>,
	/// What funding telemetry keeps across facts. Taken after `held` when
	/// both are, never before.
	telemetry: Mutex<Telemetry>,
	/// Every funding fact this registry emitted, so a test reads its own
	/// rather than whatever the process-wide sink holds.
	#[cfg(test)]
	emitted: Mutex<Vec<CoreEvent>>,
}

/// Closes an overlay that is up for a cancel. The cancel sends the sender
/// it waits on, which the overlay holds until it started or discarded the
/// session and drops on return.
type CloseOverlay = oneshot::Sender<oneshot::Sender<()>>;

/// A session's provider frames, each with its number and the provider
/// showing it.
#[derive(Default)]
struct SessionFrames {
	/// The frame on screen.
	open: Option<(u64, ProductContext)>,
	/// The frame held until the host opens it, with its waiting call.
	waiting: Option<(u64, ProductContext, oneshot::Sender<FrameGate>)>,
}

impl SessionFrames {
	fn is_empty(&self) -> bool {
		self.open.is_none() && self.waiting.is_none()
	}
}

/// What a held provider frame does once the host decides.
#[derive(Debug)]
enum FrameGate {
	/// Present it now.
	Present,
	/// Present nothing, and answer the provider this.
	Answer(FundingFrameOutcome),
}

impl FundingRegistry {
	/// Install the host's funding surface. Set-once; returns whether this call
	/// installed it.
	pub fn install_platform(&self, platform: Arc<dyn FundingPlatform>) -> bool {
		self.platform.set(platform).is_ok()
	}

	/// The host's funding surface, when one is installed.
	pub fn platform(&self) -> Option<Arc<dyn FundingPlatform>> {
		self.platform.get().cloned()
	}

	/// Install the feed the host draws its funding screens from, before the
	/// funding surface, whose install resumes funding. Set-once; returns
	/// whether this call installed it.
	pub fn install_feed(&self, feed: Arc<dyn FundingFeed>) -> bool {
		self.feed.set(feed).is_ok()
	}

	/// The host's funding feed, when one is installed.
	pub fn feed(&self) -> Option<Arc<dyn FundingFeed>> {
		self.feed.get().cloned()
	}

	/// Every session the host has heard of that the registry holds in full,
	/// with its progress at `now_ms`, newest opened first.
	pub fn entries(&self, now_ms: u64) -> Vec<crate::host_logic::funding::FundingBookEntry> {
		let mut entries: Vec<crate::host_logic::funding::FundingBookEntry> = self
			.announced()
			.into_iter()
			.map(|session| crate::host_logic::funding::FundingBookEntry {
				progress: session.progress(now_ms),
				session,
			})
			.collect();
		entries.sort_by_key(|entry| core::cmp::Reverse(entry.session.opened_at_ms));
		entries
	}

	/// Install the core database the sessions are stored in. Set-once;
	/// returns whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_db(&self, db: crate::store::Db) -> bool {
		self.db.set(db).is_ok()
	}

	/// The core database, or a storage error while none is installed.
	fn db(&self) -> Result<&store::Db, FundingSessionError> {
		self.db.get().ok_or_else(|| FundingSessionError::Storage {
			reason: "no core database configured".to_string(),
		})
	}

	/// A registry belonging to `services`.
	pub fn new(services: Weak<RuntimeServices>) -> Self {
		Self { services, ..Self::default() }
	}

	/// Assign open session `intent` to the provider the user chose, and hand
	/// it to that provider. Returns whether it was open and unassigned.
	pub async fn select_provider(
		&self,
		now_ms: u64,
		intent: &str,
		provider_id: &ProductId,
		choice: FundingChoice,
	) -> Result<bool, FundingSessionError> {
		let intent = intent.to_string();
		let provider = provider_id.clone();
		let assigned = self
			.commit(now_ms, move |draft| {
				let assigned = draft.sessions.get_mut(&intent).and_then(|session| {
					session.assign(&provider, choice, now_ms).then(|| session.assignment())
				});
				let changed = assigned.iter().map(|session| session.intent.clone()).collect();
				(assigned, changed)
			})
			.await?;
		let Some(session) = assigned else {
			return Ok(false);
		};
		self.call(provider_id, vec![ProviderCall::Assign(Box::new(session))]);
		Ok(true)
	}

	/// Take over `funding`, which `provider_id` began outside the core: each
	/// becomes an open session assigned to that provider and is handed to it.
	/// One whose intent the registry already holds, in full or compacted, is
	/// left as it is, so adopting the same funding again changes nothing, and
	/// one with no intent, no amount or progress its direction cannot have is
	/// not a session and is passed over. Funding that already finished goes
	/// straight to history as its provider's, with no call to the provider
	/// and no change announced.
	/// All of it is stored in one write. Returns the intents of the sessions
	/// the provider now serves.
	pub async fn adopt(
		&self,
		now_ms: u64,
		provider_id: &ProductId,
		funding: Vec<AdoptedFunding>,
	) -> Result<Vec<String>, FundingSessionError> {
		let provider = provider_id.clone();
		let adopted = self
			.commit(now_ms, move |draft| {
				let mut adopted = Vec::new();
				for funding in funding {
					if funding.intent.is_empty() || funding.amount == 0 {
						tracing::warn!(intent = %funding.intent, "funding to adopt names no session");
						continue;
					}
					let known = draft.sessions.contains_key(&funding.intent) ||
						draft.packed(&funding.intent).is_some();
					if known {
						continue;
					}
					let intent = funding.intent.clone();
					let ended = funding.progress.is_ended();
					let Some(session) = FundingSession::adopted(funding, &provider, now_ms) else {
						tracing::warn!(%intent, "funding to adopt does not fit its direction");
						continue;
					};
					// Funding that finished elsewhere is history only: nothing
					// changed for the host to hear of or the provider to do.
					if ended {
						draft.repacked.insert(intent, PackedSession::from(&session));
						continue;
					}
					adopted.push(session.assignment());
					draft.sessions.insert(session.intent.clone(), session);
				}
				let changed = adopted.iter().map(|session| session.intent.clone()).collect();
				(adopted, changed)
			})
			.await?;
		let intents = adopted.iter().map(|session| session.intent.clone()).collect();
		let calls = adopted
			.into_iter()
			.map(|session| ProviderCall::Assign(Box::new(session)))
			.collect();
		self.call(provider_id, calls);
		Ok(intents)
	}

	/// Take `link` as the way to call `provider_id`'s worker, in place of any
	/// earlier one. Nothing is sent until [`Self::connected`], apart from
	/// calls made in the meantime. Returns false if this link is already selected.
	pub fn link(&self, provider_id: &ProductId, link: Arc<dyn FundingProviderLink>) -> bool {
		let mut links = self.lock_links();
		if links.selected(provider_id, &link) {
			return false;
		}
		let generation = links.next_generation;
		links.next_generation += 1;
		links
			.by_provider
			.insert(provider_id.clone(), Link { link, generation, catch_up: CatchUp::Connecting });
		true
	}

	/// Drop `link`, unless a newer one replaced it.
	pub fn unlink(&self, provider_id: &ProductId, link: &Arc<dyn FundingProviderLink>) {
		let mut links = self.lock_links();
		if links.selected(provider_id, link) {
			links.by_provider.remove(provider_id);
		}
	}

	/// The worker on `provider_id`'s link is ready: the reconciler assigns it
	/// every session it still serves, oldest first, each followed by the
	/// cancel call it has not answered, one call at a time, and repeats the
	/// lot while a call goes unanswered. Once per link, so a worker that
	/// checks its connection again is not handed everything again. A worker
	/// treats every call as idempotent, as one sent before it was ready is
	/// repeated then.
	pub fn connected(&self, provider_id: &ProductId) {
		let readied = {
			let mut links = self.lock_links();
			let readied = links
				.by_provider
				.get_mut(provider_id)
				.filter(|held| held.catch_up == CatchUp::Connecting)
				.map(|held| held.catch_up = CatchUp::Due { not_before_ms: 0 })
				.is_some();
			if let Some(waiters) = links.waiters.remove(provider_id) {
				waiters.wake();
			}
			readied
		};
		if readied {
			self.wake();
		}
	}

	/// The link to `provider_id`'s worker once that worker has connected,
	/// waiting for it when it has not, and past `besides`, a link a call just
	/// failed on, for the connection that follows it. A caller holds the
	/// worker meanwhile, so the host runs it, and bounds the wait itself.
	pub async fn connected_link_besides(
		&self,
		provider_id: &ProductId,
		besides: Option<&Arc<dyn FundingProviderLink>>,
	) -> Arc<dyn FundingProviderLink> {
		loop {
			let mut connected = {
				let mut links = self.lock_links();
				if let Some(held) = links.by_provider.get(provider_id).filter(|held| {
					held.catch_up != CatchUp::Connecting &&
						!besides.is_some_and(|failed| Arc::ptr_eq(&held.link, failed))
				}) {
					return held.link.clone();
				}
				links.waiters.entry(provider_id.clone()).or_default().subscribe()
			};
			connected.next().await;
		}
	}

	/// What `provider_id`'s worker has to hear when it connects: each session
	/// it serves, oldest first, followed by its pending cancel call.
	fn pending_calls(&self, provider_id: &ProductId) -> Vec<ProviderCall> {
		let held = self.lock_held();
		let mut served: Vec<&FundingSession> = held
			.sessions
			.values()
			.filter(|session| {
				session.serves_provider() && session.provider_id.as_ref() == Some(provider_id)
			})
			.collect();
		served.sort_by_key(|session| session.opened_at_ms);
		served
			.into_iter()
			.flat_map(|session| {
				core::iter::once(ProviderCall::Assign(Box::new(session.assignment()))).chain(
					session
						.pending_cancel_call()
						.map(|call| ProviderCall::Cancel(session.intent.clone(), call)),
				)
			})
			.collect()
	}

	/// Store `update` from `provider` on session `intent`. A `Crediting`,
	/// `Collecting` or `Refunding` update names funds recorded for that
	/// session alone, and uses them up.
	pub async fn report(
		&self,
		now_ms: u64,
		provider: &ProductContext,
		intent: &str,
		update: FundingUpdate,
	) -> Result<Result<(), HostFundingReportError>, FundingSessionError> {
		let intent = intent.to_string();
		let provider_id = &provider.product_id;
		let host_id = |id: &[u8; 32]| host_payment_id(provider, *id);
		self.commit(now_ms, move |draft| {
			let reported = match draft.sessions.get_mut(&intent) {
				Some(session) => session.report(provider_id, update, host_id, now_ms),
				None => Err(HostFundingReportError::NotFound),
			};
			let changed = Vec::from_iter(reported.is_ok().then_some(intent));
			(reported, changed)
		})
		.await
	}

	/// Take `host_id` for one host call at a time: `None` while another call
	/// under it is in flight. The id is free again once the guard drops.
	pub fn begin_start(self: &Arc<Self>, host_id: [u8; 32]) -> Option<Claim<[u8; 32]>> {
		self.claim(|registry| &registry.starting, host_id)
	}

	/// Take `key` in `set`, or `None` while it is taken.
	fn claim<K: Eq + Hash + Clone>(
		self: &Arc<Self>,
		set: fn(&FundingRegistry) -> &Mutex<HashSet<K>>,
		key: K,
	) -> Option<Claim<K>> {
		lock(set(self))
			.insert(key.clone())
			.then(|| Claim { registry: self.clone(), set, key })
	}

	/// Whether session `intent` recorded funds under `host_id`.
	pub fn recorded_start(&self, intent: &str, host_id: &[u8; 32]) -> bool {
		self.lock_held()
			.sessions
			.get(intent)
			.is_some_and(|session| session.started.iter().any(|record| record.host_id == *host_id))
	}

	/// Whether a session of `provider_id` recorded funds under `host_id`.
	pub fn holds_start(&self, provider_id: &ProductId, host_id: &[u8; 32]) -> bool {
		self.lock_held().sessions.values().any(|session| {
			session.provider_id.as_ref() == Some(provider_id) &&
				session.started.iter().any(|record| record.host_id == *host_id)
		})
	}

	/// Record funds `provider_id` starts for session `intent`, before the
	/// host is asked. The session must be served by `provider_id` and open in
	/// their direction; a withdrawal whose payout failed takes top-ups too,
	/// as its refund, and a top-up the user cancelled before paying takes one
	/// as a payment that arrived anyway, and opens again. `None` when the
	/// session takes no such funds; a `Conflict` when another of its sessions
	/// holds their id.
	pub async fn record_start(
		&self,
		now_ms: u64,
		provider_id: &ProductId,
		intent: &str,
		asked: FundsAsked,
	) -> Result<Option<StartRecord>, FundingSessionError> {
		let FundsAsked { direction, host_id, amount, terms } = asked;
		self.commit(now_ms, |draft| {
			let sessions = &mut draft.sessions;
			let elsewhere = sessions.values().any(|session| {
				session.intent != intent &&
					session.provider_id.as_ref() == Some(provider_id) &&
					session.started.iter().any(|record| record.host_id == host_id)
			});
			let Some(session) = sessions.get_mut(intent).filter(|session| {
				session.provider_id.as_ref() == Some(provider_id) &&
					((!session.is_terminal() && session.direction == direction) ||
						(direction == FundingDirection::In &&
							(session.awaits_refund() ||
								session.takes_late_arrival(now_ms))))
			}) else {
				return (None, Vec::new());
			};
			if elsewhere {
				return (Some(StartRecord::Conflict), Vec::new());
			}
			// A payment for a top-up the user cancelled arrived anyway.
			let reopened = session.takes_late_arrival(now_ms);
			if reopened {
				session.reopen_for_late_arrival();
			}
			let recorded = session.record_start(direction, host_id, amount, terms, now_ms);
			// Recorded funds stop the session expiring, which its watchers see.
			let changed = Vec::from_iter(
				(reopened || recorded == StartRecord::New).then(|| intent.to_string()),
			);
			(Some(recorded), changed)
		})
		.await
	}

	/// Settle the record of funds under `host_id` on session `intent` once
	/// the host answered: kept as taken when `taken`, dropped otherwise
	/// unless the host took them before.
	pub async fn finish_start(
		&self,
		now_ms: u64,
		intent: &str,
		host_id: [u8; 32],
		taken: bool,
	) -> Result<(), FundingSessionError> {
		self.commit(now_ms, |draft| {
			let changed = draft.sessions.get_mut(intent).is_some_and(|session| {
				if taken { session.accept_start(&host_id) } else { session.forget_start(&host_id) }
			});
			((), Vec::from_iter(changed.then(|| intent.to_string())))
		})
		.await
	}

	/// Whether session `intent` is assigned to `provider_id` and still has
	/// work for it: open, or released and awaiting its payout outcome.
	pub fn is_serving(&self, provider_id: &ProductId, intent: &str) -> bool {
		self.get(intent).is_some_and(|session| {
			session.serves_provider() && session.provider_id.as_ref() == Some(provider_id)
		})
	}

	/// Snapshot one session.
	pub fn get(&self, intent: &str) -> Option<FundingSession> {
		self.lock_held().sessions.get(intent).cloned()
	}

	/// How session `intent` ended, whether held in full or compacted. `None`
	/// while it is open or when no such session is held.
	#[cfg(test)]
	pub fn ended(&self, intent: &str) -> Option<HostFundingStatusSubscribeItem> {
		let held = self.lock_held();
		match held.sessions.get(intent) {
			Some(session) => session.is_terminal().then(|| session.wire_item()),
			None => held.pack.get(intent).map(|packed| packed.summary.wire_item()),
		}
	}

	/// Every session held in full whose overlay is no longer up: those the
	/// host has heard of.
	pub fn announced(&self) -> Vec<FundingSession> {
		let held = self.lock_held();
		held.sessions
			.values()
			.filter(|session| !held.presenting.contains_key(&session.intent))
			.cloned()
			.collect()
	}

	/// Whether session `intent`'s payment moved, so its provider's frame is
	/// done: it ended, held in full or compacted, or reached a milestone past
	/// Started. `false` for a session the core does not hold.
	pub fn frame_done(&self, intent: &str) -> bool {
		let held = self.lock_held();
		match held.sessions.get(intent) {
			Some(session) => session.frame_done(),
			None => held.pack.contains_key(intent),
		}
	}

	/// Hold the frame `provider` asks to show for session `intent` until
	/// the host opens it with [`Self::open_frame`]. The host hears of it
	/// through [`FundingPlatform::provider_frame_requested`] and opens it at
	/// once while the user looks at the session, or once they tap a notice.
	/// A frame already waiting answers `Dismissed`, as this one replaces it.
	/// The returned ticket tracks the frame until it drops, so the core can
	/// close it once the payment moved.
	pub fn request_frame(
		&self,
		intent: &str,
		provider: ProductContext,
		target: FrameTarget,
	) -> FrameTicket<'_> {
		let frame = self.next_frame.fetch_add(1, Ordering::Relaxed);
		let (sender, receiver) = oneshot::channel();
		let replaced = self.lock_frames().entry(intent.to_string()).or_default().waiting.replace((
			frame,
			provider.clone(),
			sender,
		));
		let requested = CoreEvent::new(markers::FUNDING_FRAME_REQUESTED)
			.label("target", target)
			.flag("replaced", replaced.is_some());
		if let Some((_, _, replaced)) = replaced {
			let _ = replaced.send(FrameGate::Answer(FundingFrameOutcome::Dismissed));
		}
		self.report_facts(intent, None, None, vec![requested]);
		// The payment may have moved before the frame was held, when
		// `close_moved_frame` found nothing to drop.
		if self.frame_done(intent) {
			self.take_waiting(intent, Some(frame), FrameGate::Answer(FundingFrameOutcome::Closed));
		} else if let Some(platform) = self.platform().filter(|_| self.holds_waiting(intent, frame))
		{
			platform.provider_frame_requested(&provider, intent.to_string());
			// A payment that moved while the host was told dropped the frame:
			// the host reads that nothing waits and takes its notice down.
			if !self.holds_waiting(intent, frame) {
				self.retell(intent);
			}
		}
		FrameTicket {
			registry: self,
			intent: intent.to_string(),
			frame,
			receiver: Some(receiver),
			target,
			requested_ms: current_unix_millis(),
			opened_ms: None,
			withdrawn: false,
			shown: None,
		}
	}

	/// Close session `intent`'s provider frames through `platform` once its
	/// payment moved: a held one answers `Closed`, an open one is closed.
	fn close_moved_frame(&self, platform: &dyn FundingPlatform, intent: &str) {
		if !self.frame_done(intent) {
			return;
		}
		let Some(frames) = self.lock_frames().remove(intent) else {
			return;
		};
		if let Some((_, _, waiting)) = frames.waiting {
			let _ = waiting.send(FrameGate::Answer(FundingFrameOutcome::Closed));
		}
		if let Some((_, provider)) = frames.open {
			platform.close_provider_frame(&provider, intent.to_string());
		}
	}

	/// The host opens session `intent`'s held provider frame. Returns
	/// whether one was waiting; a worker that stopped waiting has nothing
	/// left to show.
	pub fn open_frame(&self, intent: &str) -> bool {
		self.take_waiting(intent, None, FrameGate::Present)
	}

	/// Whether session `intent` holds a provider frame until the host opens
	/// it, so the host can show its notice again after redrawing.
	pub fn frame_waiting(&self, intent: &str) -> bool {
		self.lock_frames().get(intent).is_some_and(|frames| {
			frames.waiting.as_ref().is_some_and(|(_, _, waiting)| !waiting.is_canceled())
		})
	}

	/// Whether session `intent` has a provider frame on screen.
	pub fn frame_open(&self, intent: &str) -> bool {
		self.lock_frames().get(intent).is_some_and(|frames| frames.open.is_some())
	}

	/// Close session `intent`'s open provider frame, so one the host opened
	/// but the worker has not presented yet shows nothing. Returns whether
	/// one was open.
	pub fn close_open_frame(&self, intent: &str) -> bool {
		let mut frames = self.lock_frames();
		let Some(session) = frames.get_mut(intent) else {
			return false;
		};
		let closed = session.open.take().is_some();
		if session.is_empty() {
			frames.remove(intent);
		}
		closed
	}

	/// Whether frame number `frame` of session `intent` is still held.
	fn holds_waiting(&self, intent: &str, frame: u64) -> bool {
		self.lock_frames().get(intent).is_some_and(|frames| {
			frames.waiting.as_ref().is_some_and(|(number, _, _)| *number == frame)
		})
	}

	/// Whether frame number `frame` of session `intent` is the open one.
	fn holds_open(&self, intent: &str, frame: u64) -> bool {
		self.lock_frames()
			.get(intent)
			.is_some_and(|frames| frames.open.as_ref().is_some_and(|(number, _)| *number == frame))
	}

	/// Drop session `intent`'s held frame, answering its provider `outcome`.
	/// Returns whether one was waiting.
	pub fn drop_waiting_frame(&self, intent: &str, outcome: FundingFrameOutcome) -> bool {
		self.take_waiting(intent, None, FrameGate::Answer(outcome))
	}

	/// Answer session `intent`'s held frame with `gate`, only frame number
	/// `frame` when given. One presented becomes the session's open frame in
	/// the same step. Returns whether the waiting call took the answer.
	fn take_waiting(&self, intent: &str, frame: Option<u64>, gate: FrameGate) -> bool {
		let answered = {
			let mut frames = self.lock_frames();
			let Some(session) = frames.get_mut(intent) else {
				return false;
			};
			let Some((number, provider, waiting)) = session
				.waiting
				.take_if(|(number, _, _)| frame.is_none_or(|frame| frame == *number))
			else {
				return false;
			};
			let present = matches!(gate, FrameGate::Present);
			let answered = waiting.send(gate).is_ok();
			if answered && present {
				session.open = Some((number, provider));
			}
			if session.is_empty() {
				frames.remove(intent);
			}
			answered
		};
		self.retell(intent);
		answered
	}

	/// Tell the host session `intent` changed though its record did not: its
	/// held provider frame was opened or dropped. The status says nothing of
	/// a held frame, so the host reads `funding_frame_waiting` on hearing it.
	fn retell(&self, intent: &str) {
		{
			let held = self.lock_held();
			if let Some(session) = held.sessions.get(intent) {
				self.tell_host(&held, session);
			}
		}
		self.announce();
	}

	/// The sessions whose overlay is up.
	pub fn presenting(&self) -> Vec<String> {
		self.lock_held().presenting.keys().cloned().collect()
	}

	/// Record what the user picked in session `intent`'s overlay. Returns
	/// whether its overlay is up; a closed one keeps nothing.
	pub fn select(&self, intent: &str, selection: FundingSelection) -> bool {
		self.lock_held()
			.presenting
			.get_mut(intent)
			.map(|held| *held = Some(selection))
			.is_some()
	}

	/// What the user picked so far in session `intent`'s overlay.
	pub fn selection(&self, intent: &str) -> Option<FundingSelection> {
		self.lock_held().presenting.get(intent).cloned().flatten()
	}

	/// Whether a provider still works on any session: one in flight, or a
	/// withdrawal whose payout or refund it has not reported.
	pub fn is_in_progress(&self) -> bool {
		self.lock_held().sessions.values().any(FundingSession::has_working_provider)
	}

	/// Every ended session, held in full or compacted into the pack, as
	/// summaries newest first, each once: what the host shows as history. A
	/// cancel that moved nothing is left out.
	pub fn history(&self) -> Vec<FundingSessionSummary> {
		let mut history: Vec<_> = {
			let held = self.lock_held();
			let recorded = held
				.sessions
				.values()
				.filter(|session| session.is_terminal())
				.map(FundingSession::summary);
			let compacted = held
				.pack
				.values()
				.filter(|packed| !held.sessions.contains_key(&packed.summary.intent))
				.map(|packed| packed.summary.clone());
			recorded
				.chain(compacted)
				.filter(|summary| !summary.cancelled_unmoved())
				.collect()
		};
		history.sort_by_key(|summary| core::cmp::Reverse(summary.settled_at_ms()));
		history
	}

	/// Ended session `intent`'s summary, held in full or compacted.
	pub fn summary(&self, intent: &str) -> Option<FundingSessionSummary> {
		let held = self.lock_held();
		match held.sessions.get(intent) {
			Some(session) => session.is_terminal().then(|| session.summary()),
			None => held.pack.get(intent).map(|packed| packed.summary.clone()),
		}
	}

	/// Who opened session `intent`, held in full or in the pack: `None` when
	/// no such session is held, `Some(None)` when the host opened it.
	pub fn owner(&self, intent: &str) -> Option<Option<ProductId>> {
		let held = self.lock_held();
		if let Some(session) = held.sessions.get(intent) {
			return Some(session.owner_product_id.clone());
		}
		held.pack.get(intent).map(|packed| packed.summary.owner_product_id.clone())
	}

	/// Record that the host told the user how ended session `intent` went,
	/// so it is no longer handed over when funding resumes. The session may
	/// be held in full, as one its provider still works on, or compacted
	/// already. Returns whether the session was ended and not yet
	/// acknowledged.
	pub async fn acknowledge(
		&self,
		now_ms: u64,
		intent: &str,
	) -> Result<bool, FundingSessionError> {
		self.commit(now_ms, |draft| {
			if let Some(session) = draft
				.sessions
				.get_mut(intent)
				.filter(|session| session.is_terminal() && !session.acknowledged)
			{
				session.acknowledged = true;
				return (true, Vec::new());
			}
			let Some(packed) = draft.packed(intent).filter(|packed| !packed.acknowledged) else {
				return (false, Vec::new());
			};
			let packed = PackedSession { acknowledged: true, ..packed.clone() };
			draft.repacked.insert(intent.to_string(), packed);
			(true, Vec::new())
		})
		.await
	}

	/// Cancel session `intent` at the user's request, by what it went
	/// through so far. One whose overlay is up never started: the overlay
	/// closes as though the user dismissed it, and the session is dropped.
	/// One that started ends if no provider serves it; otherwise its
	/// provider is asked to stop, and asked again it ends unless money
	/// moved. An ended or unknown session is `Refused`.
	pub async fn cancel(
		&self,
		now_ms: u64,
		intent: &str,
	) -> Result<CancelOutcome, FundingSessionError> {
		if let Some(settled) = self.close_overlay(intent) {
			// Resolves, as `Canceled`, once `finish_presenting` started or
			// discarded the session.
			let _ = settled.await;
			if !self.holds(intent) {
				return Ok(CancelOutcome::Cancelled);
			}
			// The session started, by the user or because a provider took
			// it while the overlay was up, and is cancelled like any started
			// session.
		}
		self.cancel_started(now_ms, intent).await
	}

	/// Cancel session `intent` as one that started: end it if no provider
	/// serves it, otherwise ask the provider to stop. One whose overlay is
	/// still up is `Refused`.
	async fn cancel_started(
		&self,
		now_ms: u64,
		intent: &str,
	) -> Result<CancelOutcome, FundingSessionError> {
		let target = intent.to_string();
		let before = self.get(intent);
		let (outcome, provider) = self
			.commit(now_ms, move |draft| {
				if draft.presenting.contains_key(&target) {
					return ((CancelOutcome::Refused, None), Vec::new());
				}
				let Some(session) = draft.sessions.get_mut(&target) else {
					return ((CancelOutcome::Refused, None), Vec::new());
				};
				let outcome = session.cancel(now_ms);
				let provider = session.provider_id.clone();
				let changed = match outcome {
					CancelOutcome::Cancelled | CancelOutcome::Requested => vec![target],
					CancelOutcome::Pending | CancelOutcome::TooLate | CancelOutcome::Refused => {
						Vec::new()
					},
				};
				((outcome, provider), changed)
			})
			.await?;
		if let Some(before) = before {
			if outcome == CancelOutcome::Requested {
				self.telemetry().cancel_asked(intent, now_ms);
			}
			let asked = CoreEvent::new(markers::FUNDING_CANCEL_REQUESTED)
				.label("result", outcome)
				.label("status_at", before.status(now_ms))
				.flag("money_moved", before.money_moved());
			self.report_facts(intent, None, None, vec![asked]);
		}
		if let (CancelOutcome::Requested, Some(provider)) = (outcome, provider) {
			self.call(
				&provider,
				vec![ProviderCall::Cancel(intent.to_string(), CancelCall::Cancel)],
			);
		}
		Ok(outcome)
	}

	/// Let a cancel close session `intent`'s overlay until
	/// [`Self::settle_overlay`], returning what hears it. `None` when an
	/// overlay for `intent` is already up.
	fn show_overlay(&self, intent: &str) -> Option<oneshot::Receiver<oneshot::Sender<()>>> {
		let (close, closing) = oneshot::channel();
		match lock(&self.overlays).entry(intent.to_string()) {
			Entry::Occupied(_) => None,
			Entry::Vacant(entry) => {
				entry.insert(close);
				Some(closing)
			},
		}
	}

	/// Close session `intent`'s overlay for a cancel. Returns what resolves
	/// once the overlay started or discarded the session, or `None` when no
	/// overlay is up to close: it settled already, another cancel closed it,
	/// or its task is gone.
	fn close_overlay(&self, intent: &str) -> Option<oneshot::Receiver<()>> {
		let mut overlays = lock(&self.overlays);
		let close = overlays.remove(intent)?;
		let (settled, settling) = oneshot::channel();
		// Sent under the lock, so an overlay settling that finds itself
		// removed also finds what this cancel waits on.
		close.send(settled).ok()?;
		Some(settling)
	}

	/// Stop a cancel from closing session `intent`'s overlay, `closing`
	/// being what [`Self::show_overlay`] returned, and say whether a cancel
	/// closed it first.
	fn settle_overlay(&self, intent: &str, closing: &oneshot::Receiver<oneshot::Sender<()>>) -> bool {
		match lock(&self.overlays).entry(intent.to_string()) {
			Entry::Occupied(entry) if entry.get().is_connected_to(closing) => {
				entry.remove();
				false
			},
			_ => true,
		}
	}

	/// Whether session `intent` is held, in full or in the pack.
	fn holds(&self, intent: &str) -> bool {
		let held = self.lock_held();
		held.sessions.contains_key(intent) || held.pack.contains_key(intent)
	}

	/// Answer the provider's cancel offer on session `intent`, and pass the
	/// answer to the provider.
	pub async fn confirm_cancel(
		&self,
		now_ms: u64,
		intent: &str,
		terms: Option<CancelTerms>,
	) -> Result<CancelConfirmation, FundingSessionError> {
		let target = intent.to_string();
		let (confirmation, call) = self
			.commit(now_ms, move |draft| {
				let Some(session) = draft.sessions.get_mut(&target) else {
					return ((CancelConfirmation::NoOffer, None), Vec::new());
				};
				let confirmation = session.confirm_cancel(terms, now_ms);
				if confirmation == CancelConfirmation::NoOffer {
					return ((confirmation, None), Vec::new());
				}
				let call = session.provider_id.clone().zip(session.pending_cancel_call());
				((confirmation, call), vec![target])
			})
			.await?;
		if self.get(intent).is_some() {
			let confirmed =
				CoreEvent::new(markers::FUNDING_CANCEL_CONFIRMED).label("result", &confirmation);
			self.report_facts(intent, None, None, vec![confirmed]);
		}
		if let Some((provider, call)) = call {
			self.call(&provider, vec![ProviderCall::Cancel(intent.to_string(), call)]);
		}
		Ok(confirmation)
	}

	/// Watch one session: its current stage at once, then one item per change,
	/// in commit order and never repeated. The stream ends after a terminal
	/// stage, so a session that has already ended, including one the host
	/// recorded or one compacted into the pack, yields that one item. It never
	/// errors; dropping it stops watching. `None` when no such session is held.
	pub fn subscribe(
		&self,
		intent: &str,
	) -> Option<BoxStream<'static, HostFundingStatusSubscribeItem>> {
		// A commit replaces the sessions and fans out to their subscribers
		// under this lock, so holding it from the read to the registration
		// means every change is heard once.
		let mut held = self.lock_held();
		let Some(session) = held.sessions.get(intent).cloned() else {
			let item = held.pack.get(intent)?.summary.wire_item();
			return Some(stream::once(async move { item }).boxed());
		};
		let terminal = session.is_terminal();
		let current = stream::once(async move { session.wire_item() });
		if terminal {
			return Some(current.boxed());
		}
		let (sender, receiver) = mpsc::unbounded();
		let senders = held.subscribers.entry(intent.to_string()).or_default();
		// A product that reloads subscribes again without the session
		// changing, so watchers it left are dropped here too.
		senders.retain(|sender| !sender.is_closed());
		senders.push(sender);
		Some(current.chain(receiver).boxed())
	}

	/// Hold `session` in memory while its overlay is up, so the overlay can
	/// work with it, but keep it out of storage until [`Self::start`].
	/// Returns `false`, holding nothing new, when a session with its intent
	/// is already held, in full or in the pack.
	async fn present(
		&self,
		now_ms: u64,
		session: FundingSession,
	) -> Result<bool, FundingSessionError> {
		let intent = session.intent.clone();
		let presented = self
			.commit(now_ms, |draft| {
				if draft.sessions.contains_key(&session.intent) ||
					draft.packed(&session.intent).is_some()
				{
					return (false, Vec::new());
				}
				draft.presenting.insert(session.intent.clone(), None);
				draft.sessions.insert(session.intent.clone(), session);
				(true, Vec::new())
			})
			.await;
		if presented.is_err() {
			let _ = self.discard(&intent).await;
		}
		presented
	}

	/// The user started presented session `intent`: store it and announce
	/// it. A session that cannot be stored is discarded, as the caller is
	/// told it failed; until then it stays presented, so no other commit
	/// stores it.
	async fn start(&self, now_ms: u64, intent: &str) -> Result<(), FundingSessionError> {
		// Leaving the overlay inside the commit, so no other commit stores
		// the session before this one announces it.
		let started = self
			.commit(now_ms, |draft| {
				draft.presenting.remove(intent);
				((), vec![intent.to_string()])
			})
			.await;
		if started.is_err() && !self.discard(intent).await {
			// A provider took it under the overlay, so it is stored and runs
			// as started: announce it like any started session.
			let mut held = self.lock_held();
			if let Some(session) = held.sessions.get(intent).cloned() {
				self.fan_out(&mut held, &session);
			}
		}
		started
	}

	/// Drop presented session `intent`, unless a provider took it while the
	/// overlay was up: that provider may already be working on it, and the
	/// session is stored from then on. Returns whether it was dropped.
	///
	/// An unassigned presented session was never stored, so this cannot
	/// fail; holding the write lock keeps any commit from storing it on the
	/// way out. Its product may be watching it, so the stream ends as
	/// cancelled: the user never started it.
	async fn discard(&self, intent: &str) -> bool {
		let _writes = self.writes.lock().await;
		let watchers = {
			let mut held = self.lock_held();
			held.presenting.remove(intent);
			if held.sessions.get(intent).is_some_and(|session| session.provider_id.is_some()) {
				// Its provider may be working on it and it is stored, so it
				// runs as started instead of staying hidden under an overlay
				// that is gone.
				return false;
			}
			held.sessions.remove(intent);
			held.subscribers.remove(intent).unwrap_or_default()
		};
		let cancelled =
			HostFundingStatusSubscribeItem::Failed { reason: FundingFailure::Cancelled };
		for sender in watchers {
			// A watcher that already went away has nothing to hear.
			let _ = sender.unbounded_send(cancelled.clone());
		}
		true
	}

	/// Apply `edit` to a [`Draft`], persist what changed, then make it current
	/// and notify every session `edit` names. A write that fails drops the
	/// draft, so memory keeps what was stored.
	///
	/// Persisted sessions are loaded first on the first call, and every
	/// commit expires the sessions past their deadline, so a long suspend
	/// cannot leave an overdue session open.
	pub async fn commit<R>(
		&self,
		now_ms: u64,
		edit: impl FnOnce(&mut Draft<'_>) -> (R, Vec<String>),
	) -> Result<R, FundingSessionError> {
		let writes = self.writes.lock().await;
		let db = self.db()?;
		if !self.loaded.load(Ordering::Acquire) {
			// Held as stored, so a commit writes only the rows it changes.
			let (sessions, summaries) = store::load(db).await?;
			// A session already taking longer when loaded was flagged by the
			// process that stored it; its host still hears of it below.
			let longer_before: Vec<String> = sessions
				.iter()
				.filter(|session| session.longer_at_ms().is_some_and(|at_ms| at_ms <= now_ms))
				.map(|session| session.intent.clone())
				.collect();
			{
				let mut held = self.lock_held();
				held.sessions
					.extend(sessions.into_iter().map(|session| (session.intent.clone(), session)));
				held.pack.extend(
					summaries.into_iter().map(|packed| (packed.summary.intent.clone(), packed)),
				);
			}
			let mut telemetry = self.telemetry();
			for intent in &longer_before {
				telemetry.flagged_before(intent, super::funding_telemetry::Flag::TakingLonger);
			}
			drop(telemetry);
			self.loaded.store(true, Ordering::Release);
		}
		let mut lapsed = Vec::new();
		// The write lock keeps every commit out until this one is done, so
		// what the draft was copied from is still current when it lands.
		let (result, mut changed, mut update) = {
			let held = self.lock_held();
			let mut draft = Draft {
				sessions: held.sessions.clone(),
				presenting: held.presenting.clone(),
				pack: &held.pack,
				repacked: HashMap::new(),
			};
			let (result, edited) = edit(&mut draft);
			// A session the host is told about must be stored too, which
			// covers one leaving the overlay: started, though nothing in it
			// changed.
			let announces = !edited.is_empty();
			let mut changed = edited;
			for session in draft.sessions.values_mut() {
				if session.expire_if_due(now_ms) {
					changed.push(session.intent.clone());
				}
				// Nothing to tell the user about a cancel that moved nothing.
				if session.is_terminal() &&
					!session.acknowledged &&
					session.summary().cancelled_unmoved()
				{
					session.acknowledged = true;
				}
				if session.lapse_cancel_offer(now_ms) {
					changed.push(session.intent.clone());
					lapsed.extend(session.provider_id.clone().map(|provider| {
						(
							provider,
							ProviderCall::Cancel(
								session.intent.clone(),
								CancelCall::Settle(FundingCancelDecision::Declined),
							),
						)
					}));
				}
			}
			let Draft { sessions, presenting, repacked, .. } = draft;
			let edits = announces ||
				!repacked.is_empty() ||
				sessions != held.sessions ||
				presenting.len() != held.presenting.len() ||
				presenting.keys().any(|intent| !held.presenting.contains_key(intent));
			let update = edits.then(|| held.update(sessions, presenting, repacked, now_ms));
			(result, changed, update)
		};
		if let Some(update) = update.as_mut().filter(|update| update.writes()) {
			let put: Vec<&FundingSession> =
				update.put.iter().filter_map(|intent| update.kept.get(intent)).collect();
			store::write(db, &put, core::mem::take(&mut update.removed), &update.packed).await?;
		}
		let (taking_longer, transitions) = {
			// Replaced and fanned out under one lock, so a subscriber either
			// reads the sessions before this commit and hears it, or reads
			// them after and does not.
			let mut held = self.lock_held();
			// What each stored session was before, for telemetry: those the
			// write changed, and those it compacted as they ended.
			let transitions: Vec<_> = update
				.iter()
				.flat_map(|update| {
					update
						.put
						.iter()
						.filter_map(|intent| update.kept.get(intent))
						.chain(&update.ended)
				})
				.filter_map(|session| {
					let before = held.sessions.get(&session.intent);
					(before != Some(session)).then(|| (before.cloned(), session.clone()))
				})
				.collect();
			let mut ending = update.map_or_default(|update| held.apply(update));
			// Each session once, even when an edit and its expiry both name it.
			let mut announced = HashSet::new();
			changed.retain(|intent| announced.insert(intent.clone()));
			for intent in changed {
				// A session this commit compacted as it ended goes out in full
				// once more.
				let session =
					held.sessions.get(&intent).cloned().or_else(|| ending.remove(&intent));
				if let Some(session) = session {
					self.fan_out(&mut held, &session);
				} else if let Some(packed) = held.pack.get(&intent) {
					self.tell_host_packed(packed);
				}
			}
			let taking_longer = now_taking_longer(&mut held, now_ms);
			for session in &taking_longer {
				if !announced.contains(&session.intent) {
					self.tell_host(&held, session);
				}
			}
			(taking_longer, transitions)
		};
		drop(writes);
		self.report_changes(transitions, taking_longer, now_ms);
		for (provider, call) in lapsed {
			self.call(&provider, vec![call]);
		}
		self.announce();
		self.wake();
		Ok(result)
	}

	/// Wake the reconciler, which brings background work in line with the
	/// sessions, and start it on first use. A registry built on its own has
	/// none, and one without a database holds no session to work on.
	pub fn wake(&self) {
		let Some(services) = self.services.upgrade().filter(|_| self.db.get().is_some()) else {
			return;
		};
		let mut reconciler = self.lock_reconciler();
		if reconciler.wake.as_ref().is_some_and(|wake| wake.unbounded_send(()).is_ok()) {
			return;
		}
		let (wake, woken) = mpsc::unbounded();
		reconciler.wake = Some(wake);
		drop(reconciler);
		services.spawner.spawn(reconcile(Arc::downgrade(&services), woken));
	}

	/// Ask the reconciler to run again by `at_ms`, in Unix milliseconds.
	fn retry_by(&self, at_ms: u64) {
		{
			let mut reconciler = self.lock_reconciler();
			reconciler.retry_at = Some(reconciler.retry_at.map_or(at_ms, |held| held.min(at_ms)));
		}
		self.wake();
	}

	/// One reconciling pass: load the sessions if they are not loaded, expire
	/// the overdue ones, then hold workers, follow settlements, place
	/// recorded funds and hand workers their sessions, in that order. Returns
	/// how long until the next pass is due on its own, `None` when only a
	/// wake brings one.
	async fn reconcile_once(&self, services: &Arc<RuntimeServices>) -> Option<u64> {
		let now_ms = current_unix_millis();
		let overdue = self.next_deadline().is_some_and(|deadline_ms| deadline_ms <= now_ms);
		if !self.loaded.load(Ordering::Acquire) || overdue {
			match self.sweep(now_ms).await {
				Ok(()) => {},
				// Left for the newer app that wrote them; nothing runs on them.
				Err(FundingSessionError::NewerFormat { .. }) => return None,
				Err(error) => {
					tracing::warn!(%error, "funding sweep failed");
					if self.loaded.load(Ordering::Acquire) {
						self.reconcile_work(services, now_ms);
					}
					return Some(SWEEP_RETRY_MS);
				},
			}
		}
		self.reconcile_work(services, now_ms);
		self.next_wake(now_ms)
	}

	fn reconcile_work(&self, services: &Arc<RuntimeServices>, now_ms: u64) {
		self.hold_workers(services);
		self.follow_settlements(services);
		self.resolve_starts(services, now_ms);
		self.catch_up_links(services, now_ms);
	}

	/// Every assigned open session holds its provider's worker, unless the
	/// stack does not serve the provider, whose worker can never open. The
	/// reconciler keeps the holds current, and an overlay closing brings them
	/// in line before it lets its own go. Holds are taken outside every lock
	/// and kept only if the session still wants them once the lock is back,
	/// so a pass that read the sessions before a newer one released a hold
	/// cannot take it again. A worker that starts and calls back changes the
	/// sessions, which the next pass picks up.
	fn hold_workers(&self, services: &Arc<RuntimeServices>) {
		let (released, missing) = {
			let held = self.lock_held();
			let sessions = &held.sessions;
			let mut holding = self.lock_holding();
			let stale: Vec<String> = holding
				.iter()
				.filter(|(intent, hold)| held_for(sessions, intent) != Some(hold.product()))
				.map(|(intent, _)| intent.clone())
				.collect();
			let released: Vec<WorkerHold> =
				stale.iter().filter_map(|intent| holding.remove(intent)).collect();
			let missing: Vec<(String, ProductId)> = sessions
				.keys()
				.filter(|intent| !holding.contains_key(*intent))
				.filter_map(|intent| Some((intent.clone(), held_for(sessions, intent)?.clone())))
				.collect();
			(released, missing)
		};
		let taken: Vec<(String, WorkerHold)> = missing
			.into_iter()
			.filter_map(|(intent, provider)| match WorkerHold::acquire(services, &provider) {
				Ok(hold) => Some((intent, hold)),
				Err(error) => {
					tracing::warn!(%intent, %error, "no worker for a funding session's provider");
					None
				},
			})
			.collect();
		let unwanted: Vec<WorkerHold> = {
			let held = self.lock_held();
			let sessions = &held.sessions;
			let mut holding = self.lock_holding();
			taken
				.into_iter()
				.filter_map(|(intent, hold)| {
					if holding.contains_key(&intent) ||
						held_for(sessions, &intent) != Some(hold.product())
					{
						return Some(hold);
					}
					holding.insert(intent, hold);
					None
				})
				.collect()
		};
		// Taken before let go, so a provider moving from an ended session to
		// a new one keeps its worker running.
		drop(unwanted);
		drop(released);
	}

	/// Follow every session whose outcome is due, once the engine its funds
	/// went through is installed.
	fn follow_settlements(&self, services: &Arc<RuntimeServices>) {
		let due: Vec<(String, ProductId, Settlement)> = self
			.lock_held()
			.sessions
			.values()
			.filter_map(|session| {
				let settlement = session.settlement_due()?;
				Some((session.intent.clone(), session.provider_id.clone()?, settlement))
			})
			.collect();
		for (intent, provider, settlement) in due {
			let engine = match settlement {
				Settlement::TopUps(_) | Settlement::Refund(_) => {
					services.top_up_platform().is_some()
				},
				Settlement::Payment(_) => services.payment_platform().is_some(),
			};
			if engine &&
				let Some(following) =
					services.funding().claim(|registry| &registry.following, intent)
			{
				services.clone().follow_settlement(following, provider, settlement);
			}
		}
	}

	/// Ask the engine about recorded funds the host has not taken and no
	/// call is starting: taken once it holds them, dropped once it still does
	/// not [`UNKNOWN_FUNDS_GRACE_MS`] after they were recorded.
	fn resolve_starts(&self, services: &Arc<RuntimeServices>, now_ms: u64) {
		let pending: Vec<(String, ProductId, StartedFunds)> = self
			.lock_held()
			.sessions
			.values()
			.filter(|session| session.serves_provider())
			.flat_map(|session| {
				session.pending_starts().filter_map(|funds| {
					Some((session.intent.clone(), session.provider_id.clone()?, funds.clone()))
				})
			})
			.collect();
		let mut resolving = self.lock_resolving();
		resolving.retain(|host_id, _| pending.iter().any(|(.., funds)| funds.host_id == *host_id));
		let starting = self.lock_starting();
		for (intent, provider, funds) in pending {
			let engine = match funds.direction {
				FundingDirection::In => services.top_up_platform().is_some(),
				FundingDirection::Out => services.payment_platform().is_some(),
			};
			if !engine ||
				starting.contains(&funds.host_id) ||
				resolving.get(&funds.host_id).is_some_and(|after_ms| *after_ms > now_ms)
			{
				continue;
			}
			resolving.insert(funds.host_id, u64::MAX);
			let asking = Resolving {
				registry: services.funding().clone(),
				host_id: funds.host_id,
				next_ms: None,
			};
			services
				.spawner
				.spawn(services.clone().resolve_start(asking, intent, provider, funds));
		}
	}

	/// Hand each ready worker every session it serves, one call at a time.
	fn catch_up_links(&self, services: &Arc<RuntimeServices>, now_ms: u64) {
		let due: Vec<(ProductId, u64, Arc<dyn FundingProviderLink>)> = self
			.lock_links()
			.by_provider
			.iter_mut()
			.filter_map(|(provider, held)| match held.catch_up {
				CatchUp::Due { not_before_ms } if not_before_ms <= now_ms => {
					held.catch_up = CatchUp::Running;
					Some((provider.clone(), held.generation, held.link.clone()))
				},
				_ => None,
			})
			.collect();
		for (provider, generation, link) in due {
			let catching = CatchingUp {
				registry: services.funding().clone(),
				provider,
				generation,
				answered: false,
			};
			services.spawner.spawn(async move {
				let mut catching = catching;
				let registry = catching.registry.clone();
				let mut answered = true;
				for call in registry.pending_calls(&catching.provider) {
					answered &= registry.put(link.as_ref(), call).await;
				}
				catching.answered = answered;
			});
		}
	}

	/// Record how handing link `generation` of `provider_id` its sessions
	/// went: done when every call was answered, due again shortly otherwise.
	/// A link replaced meanwhile is left as it is.
	fn caught_up(&self, provider_id: &ProductId, generation: u64, answered: bool) {
		let retry_ms = current_unix_millis().saturating_add(CATCH_UP_RETRY_MS);
		let due = {
			let mut links = self.lock_links();
			let held = links.current(provider_id, generation);
			let due = !answered ||
				held.as_ref().is_some_and(|held| held.catch_up == CatchUp::RunningThenDue);
			if let Some(held) = held {
				held.catch_up =
					if due { CatchUp::Due { not_before_ms: retry_ms } } else { CatchUp::Done };
			}
			due
		};
		if due {
			self.retry_by(retry_ms);
		}
	}

	/// A call outside a catch-up went unanswered on link `generation` of
	/// `provider_id`: hand the link its sessions again, which repeats the
	/// call. A link still connecting or already due is caught up anyway, and
	/// one being caught up is due again once that ends.
	fn call_unanswered(&self, provider_id: &ProductId, generation: u64) {
		let retry_ms = current_unix_millis().saturating_add(CATCH_UP_RETRY_MS);
		let mut links = self.lock_links();
		let Some(held) = links.current(provider_id, generation) else {
			return;
		};
		match held.catch_up {
			CatchUp::Done => held.catch_up = CatchUp::Due { not_before_ms: retry_ms },
			CatchUp::Running => held.catch_up = CatchUp::RunningThenDue,
			CatchUp::Connecting | CatchUp::Due { .. } | CatchUp::RunningThenDue => return,
		}
		drop(links);
		self.retry_by(retry_ms);
	}

	/// Milliseconds until the next pass is due on its own: a session expires
	/// or its offer lapses, a step asked to be retried, a link is due to be
	/// handed its sessions again, or recorded funds are due to be read again
	/// or dropped.
	fn next_wake(&self, now_ms: u64) -> Option<u64> {
		let retry = {
			let mut reconciler = self.lock_reconciler();
			let held = reconciler.retry_at;
			if held.is_some_and(|at_ms| at_ms <= now_ms) {
				reconciler.retry_at = None;
			}
			held
		};
		let link = self
			.lock_links()
			.by_provider
			.values()
			.filter_map(|held| match held.catch_up {
				CatchUp::Due { not_before_ms } => Some(not_before_ms),
				_ => None,
			})
			.min();
		// Only deadlines still ahead: one already past waits on a call in
		// flight under its id, which wakes the reconciler when it ends.
		let resolving = self
			.lock_resolving()
			.values()
			.copied()
			.filter(|at_ms| *at_ms > now_ms && *at_ms != u64::MAX)
			.min();
		[self.next_deadline(), retry, link, resolving]
			.into_iter()
			.flatten()
			.min()
			.map(|at_ms| at_ms.saturating_sub(now_ms))
	}

	/// Put `calls` to `provider_id`'s worker one after another, on a task of
	/// their own, and store its answers. Without a link they wait for the
	/// worker to connect, which repeats whatever is still pending. A call
	/// that goes unanswered leaves the link due to be handed its sessions
	/// again, which repeats it.
	fn call(&self, provider_id: &ProductId, calls: Vec<ProviderCall>) {
		let Some(services) = self.services.upgrade() else {
			return;
		};
		let Some((link, generation)) = self
			.lock_links()
			.by_provider
			.get(provider_id)
			.map(|held| (held.link.clone(), held.generation))
		else {
			return;
		};
		let provider_id = provider_id.clone();
		let spawner = services.spawner.clone();
		spawner.spawn(async move {
			let registry = services.funding().clone();
			let mut answered = true;
			for call in calls {
				answered &= registry.put(link.as_ref(), call).await;
			}
			if !answered {
				registry.call_unanswered(&provider_id, generation);
			}
		});
	}

	/// Put one call to a provider's worker and store its answer. Returns
	/// whether the worker answered within [`CALL_TIMEOUT`] and the answer was
	/// stored.
	async fn put(&self, link: &dyn FundingProviderLink, call: ProviderCall) -> bool {
		let answered = match call {
			ProviderCall::Assign(session) => {
				let intent = session.intent.clone();
				let taken = within(CALL_TIMEOUT, link.assign(*session)).await.unwrap_or(false);
				if !taken {
					tracing::debug!(%intent, "a provider's worker did not take its session");
				}
				if let Some(session) = self.get(&intent) {
					let took =
						self.telemetry().provider_took(&session, taken, current_unix_millis());
					self.report_facts(&intent, Some(&session), None, Vec::from_iter(took));
				}
				return taken;
			},
			ProviderCall::Cancel(intent, CancelCall::Cancel) => {
				let Some(answer) =
					within(CALL_TIMEOUT, link.cancel(intent.clone())).await.flatten()
				else {
					tracing::debug!(%intent, "a provider's worker did not answer a cancel");
					let unanswered =
						self.telemetry().cancel_unanswered(&intent, current_unix_millis());
					self.report_facts(&intent, None, None, Vec::from_iter(unanswered));
					return false;
				};
				let target = intent.clone();
				self
					.commit(current_unix_millis(), move |draft| {
						let now_ms = current_unix_millis();
						let changed = draft
							.sessions
							.get_mut(&target)
							.is_some_and(|session| session.answer_cancel(answer, now_ms));
						((), if changed { vec![target] } else { Vec::new() })
					})
					.await
			},
			ProviderCall::Cancel(intent, CancelCall::Settle(decision)) => {
				let heard =
					within(CALL_TIMEOUT, link.settle_cancel(intent.clone(), decision.clone()))
						.await
						.unwrap_or(false);
				if !heard {
					tracing::debug!(%intent, "a provider's worker did not hear a cancel decision");
					return false;
				}
				let target = intent.clone();
				self
					.commit(current_unix_millis(), move |draft| {
						if let Some(session) = draft.sessions.get_mut(&target) {
							session.cancel_settled(&decision);
						}
						((), Vec::new())
					})
					.await
			},
		};
		match answered {
			Ok(()) => true,
			Err(error) => {
				tracing::warn!(%error, "storing a provider's cancel answer failed");
				false
			},
		}
	}

	/// Load persisted sessions if they are not loaded yet and expire the
	/// overdue ones; the reconciler then keeps expiring the rest on time.
	pub async fn load(&self) -> Result<(), FundingSessionError> {
		self.sweep(current_unix_millis()).await
	}

	/// Commit no edit, which loads persisted sessions on first use and
	/// expires the overdue ones.
	async fn sweep(&self, now_ms: u64) -> Result<(), FundingSessionError> {
		self.commit(now_ms, |_| ((), Vec::new())).await
	}

	fn next_deadline(&self) -> Option<u64> {
		let held = self.lock_held();
		held.sessions
			.values()
			.flat_map(|session| {
				let longer =
					session.longer_at_ms().filter(|_| !held.told_longer.contains(&session.intent));
				[session.next_alarm_ms(), longer]
			})
			.flatten()
			.min()
	}

	/// Tell subscribers about a session's current stage and queue it for the
	/// host. A terminal stage ends the subscriber streams.
	fn fan_out(&self, held: &mut Held, session: &FundingSession) {
		let item = session.wire_item();
		if let Some(senders) = held.subscribers.get_mut(&session.intent) {
			senders.retain(|sender| sender.unbounded_send(item.clone()).is_ok());
		}
		if session.is_terminal() {
			held.subscribers.remove(&session.intent);
		}
		self.tell_host(held, session);
	}

	/// Queue the ending of compacted session `packed` for the host again, as
	/// it has not told the user how it went.
	fn tell_host_packed(&self, packed: &PackedSession) {
		if self.platform.get().is_some() {
			self.lock_announcements()
				.pending
				.push_back((packed.summary.intent.clone(), packed.summary.wire_item()));
		}
	}

	/// Queue `session`'s current stage for the host, which hears of a session
	/// once it started: the user started it, or a provider took it while its
	/// overlay is still up, as the core's start on the best quote does.
	fn tell_host(&self, held: &Held, session: &FundingSession) {
		let started =
			!held.presenting.contains_key(&session.intent) || session.provider_id.is_some();
		if self.platform.get().is_some() && started {
			self.lock_announcements()
				.pending
				.push_back((session.intent.clone(), session.wire_item()));
		}
	}

	/// Hand queued changes to the host in commit order, outside the write
	/// lock so the host may call back into the registry, then whether a
	/// provider still works on any session, when that changed. Each session
	/// goes with the record and progress it has when delivered, which are at
	/// least as new as its status, or once it is compacted with the record it
	/// was queued with. One caller delivers at a time, and a
	/// change committed from inside the callback is delivered by that caller
	/// once the callback returns.
	fn announce(&self) {
		let Some(platform) = self.platform() else {
			return;
		};
		if core::mem::replace(&mut self.lock_announcements().delivering, true) {
			return;
		}
		loop {
			let in_progress = self.is_in_progress();
			let next = {
				let mut announcements = self.lock_announcements();
				let next = match announcements.pending.pop_front() {
					Some((intent, item)) => Some(Announcement::Session(intent, item)),
					None if announcements.in_progress != Some(in_progress) => {
						announcements.in_progress = Some(in_progress);
						Some(Announcement::InProgress(in_progress))
					},
					None => None,
				};
				announcements.delivering = next.is_some();
				next
			};
			let feed = self.feed();
			match next {
				Some(Announcement::Session(intent, item)) => {
					self.close_moved_frame(platform.as_ref(), &intent);
					platform.funding_session_changed(intent.clone(), item);
					if let Some(feed) = feed {
						feed.funding_session_changed(intent);
					}
				},
				Some(Announcement::InProgress(in_progress)) => {
					if let Some(feed) = feed {
						feed.funding_in_progress_changed(in_progress);
					}
				},
				None => return,
			}
		}
	}

	fn lock_announcements(&self) -> MutexGuard<'_, Announcements> {
		lock(&self.announcements)
	}

	fn lock_reconciler(&self) -> MutexGuard<'_, Reconciler> {
		lock(&self.reconciler)
	}

	fn lock_starting(&self) -> MutexGuard<'_, HashSet<[u8; 32]>> {
		lock(&self.starting)
	}

	fn lock_resolving(&self) -> MutexGuard<'_, HashMap<[u8; 32], u64>> {
		lock(&self.resolving)
	}

	fn lock_frames(&self) -> MutexGuard<'_, HashMap<String, SessionFrames>> {
		lock(&self.frames)
	}

	fn lock_held(&self) -> MutexGuard<'_, Held> {
		lock(&self.held)
	}

	fn lock_links(&self) -> MutexGuard<'_, Links> {
		lock(&self.links)
	}

	fn lock_holding(&self) -> MutexGuard<'_, HashMap<String, WorkerHold>> {
		lock(&self.holding)
	}

	/// What funding telemetry keeps, for the facts the registry's callers
	/// report.
	pub(crate) fn telemetry(&self) -> MutexGuard<'_, Telemetry> {
		lock(&self.telemetry)
	}

	/// Every funding fact this registry emitted, in order.
	#[cfg(test)]
	pub(crate) fn emitted_facts(&self) -> Vec<CoreEvent> {
		lock(&self.emitted).clone()
	}

	/// Emit `facts` about session `intent`, labelled from `session`, or from
	/// the session the registry holds when `None`, with the route `route`
	/// asks when given. Called with no lock held, as the host's sink may call
	/// back in.
	pub(crate) fn report_facts(
		&self,
		intent: &str,
		session: Option<&FundingSession>,
		route: Option<&FundingQuoteAsk>,
		facts: Vec<CoreEvent>,
	) {
		if facts.is_empty() {
			return;
		}
		// A session whose telemetry went emits nothing more.
		let Some(session_ref) = self.telemetry().session_ref(intent) else {
			return;
		};
		let held = match session {
			Some(_) => None,
			None => self.get(intent),
		};
		let services = self.services.upgrade();
		let common = Common::of(
			session.or(held.as_ref()),
			route,
			|provider| {
				services
					.as_ref()
					.is_some_and(|services| services.funding_providers().is_quote_target(provider))
			},
			services.as_ref().map(|services| services.stack()),
			current_unix_millis(),
		);
		for fact in facts {
			let event = common.attach(fact, &session_ref);
			#[cfg(test)]
			lock(&self.emitted).push(event.clone());
			event.emit();
		}
	}

	/// Report what each stored change in `changed` shows, and the sessions
	/// now `taking_longer`, then forget the sessions whose provider is done.
	fn report_changes(
		&self,
		changed: Vec<(Option<FundingSession>, FundingSession)>,
		taking_longer: Vec<FundingSession>,
		now_ms: u64,
	) {
		for session in taking_longer {
			let flag = super::funding_telemetry::Flag::TakingLonger;
			let fact = self.telemetry().flagged(&session, flag);
			self.report_facts(&session.intent, Some(&session), None, Vec::from_iter(fact));
		}
		for (before, after) in changed {
			let facts = self.telemetry().changed(before.as_ref(), &after, now_ms);
			let ended = facts.iter().any(|fact| {
				[markers::FUNDING_ENDED, markers::FUNDING_ENDED_UNEXPECTEDLY]
					.contains(&fact.marker())
			});
			self.report_facts(&after.intent, Some(&after), None, facts);
			if ended {
				self.telemetry().forget(&after.intent);
			}
		}
	}
}

/// A provider frame the registry tracks from the worker's request until
/// it drops: held, then on screen once the host opens it.
pub struct FrameTicket<'a> {
	registry: &'a FundingRegistry,
	intent: String,
	frame: u64,
	receiver: Option<oneshot::Receiver<FrameGate>>,
	/// What the frame shows, for telemetry.
	target: FrameTarget,
	/// When the provider asked for it, in Unix milliseconds.
	requested_ms: u64,
	/// When it went on screen, in Unix milliseconds.
	opened_ms: Option<u64>,
	/// Whether the host opened it but it was withdrawn before it showed.
	withdrawn: bool,
	/// How it closed once shown.
	shown: Option<FrameClose>,
}

impl FrameTicket<'_> {
	/// The frame was shown and closed as `shown` says.
	pub fn closed(&mut self, shown: FrameClose) {
		self.shown = Some(shown);
	}

	/// Wait for the host to open the frame. `None` means present it now;
	/// otherwise the provider gets the outcome and nothing goes on screen.
	pub async fn opened(&mut self) -> Option<FundingFrameOutcome> {
		let receiver = self.receiver.take()?;
		match receiver.await {
			// The payment may have moved, or the worker closed the frame,
			// between the host opening it and the worker running again.
			Ok(FrameGate::Present)
				if self.registry.frame_done(&self.intent) ||
					!self.registry.holds_open(&self.intent, self.frame) =>
			{
				self.withdrawn = true;
				Some(FundingFrameOutcome::Closed)
			},
			Ok(FrameGate::Present) => {
				let now_ms = current_unix_millis();
				self.opened_ms = Some(now_ms);
				let opened = CoreEvent::new(markers::FUNDING_FRAME_OPENED)
					.label("target", self.target)
					.count("wait_ms", now_ms.saturating_sub(self.requested_ms));
				self.registry.report_facts(&self.intent, None, None, vec![opened]);
				None
			},
			Ok(FrameGate::Answer(outcome)) => Some(outcome),
			// The registry went away: nothing to show.
			Err(_) => Some(FundingFrameOutcome::Closed),
		}
	}
}

impl Drop for FrameTicket<'_> {
	fn drop(&mut self) {
		let outcome = match (self.opened_ms, self.shown) {
			_ if self.withdrawn => FrameClose::ClosedByCore,
			(None, _) => FrameClose::DroppedUnopened,
			(Some(_), Some(shown)) => shown,
			(Some(_), None) => FrameClose::ClosedByCore,
		};
		let open_ms = self.opened_ms.map(|opened| current_unix_millis().saturating_sub(opened));
		let closed = CoreEvent::new(markers::FUNDING_FRAME_CLOSED)
			.label("target", self.target)
			.label("outcome", outcome)
			.count_if_known("open_ms", open_ms);
		self.registry.report_facts(&self.intent, None, None, vec![closed]);
		let dropped_waiting = {
			let mut frames = self.registry.lock_frames();
			let Some(session) = frames.get_mut(&self.intent) else {
				return;
			};
			if session.open.as_ref().is_some_and(|(frame, _)| *frame == self.frame) {
				session.open = None;
			}
			let dropped_waiting =
				session.waiting.take_if(|(frame, _, _)| *frame == self.frame).is_some();
			if session.is_empty() {
				frames.remove(&self.intent);
			}
			dropped_waiting
		};
		// A worker that stopped waiting leaves no notice behind.
		if dropped_waiting {
			self.registry.retell(&self.intent);
		}
	}
}

/// Lock `mutex`, recovering its value if a holder panicked: every value the
/// funding modules guard stays valid between statements.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Funds a provider's worker asks the host to move for a session.
#[derive(Clone)]
pub struct FundsAsked {
	/// Which way they move.
	pub direction: FundingDirection,
	/// The id the host receives them under.
	pub host_id: [u8; 32],
	/// How much they move.
	pub amount: u128,
	/// Digest of the rest of the request.
	pub terms: [u8; 32],
}

/// A key taken in one of the registry's sets of work in flight: an id whose
/// host call is in flight, from [`FundingRegistry::begin_start`], or a
/// session whose settlement is being followed, from
/// [`FundingRegistry::follow_settlements`]. Dropping it, as the work ends or
/// its task is dropped, frees the key; the reconciler leaves taken work alone,
/// so it looks again then.
pub struct Claim<K: Eq + Hash> {
	registry: Arc<FundingRegistry>,
	set: fn(&FundingRegistry) -> &Mutex<HashSet<K>>,
	key: K,
}

impl<K: Eq + Hash> Drop for Claim<K> {
	fn drop(&mut self) {
		lock((self.set)(&self.registry)).remove(&self.key);
		self.registry.wake();
	}
}

/// Recorded funds the engine is being asked about, from
/// [`FundingRegistry::resolve_starts`]. Dropping it leaves them due again at
/// `next_ms`, or at once when that is `None`, so a task dropped while it asks
/// does not keep them from being placed.
struct Resolving {
	registry: Arc<FundingRegistry>,
	host_id: [u8; 32],
	/// When the engine is asked again, in Unix milliseconds.
	next_ms: Option<u64>,
}

impl Drop for Resolving {
	fn drop(&mut self) {
		match self.next_ms {
			Some(next_ms) => {
				self.registry.lock_resolving().insert(self.host_id, next_ms);
				self.registry.retry_by(next_ms);
			},
			None => {
				self.registry.lock_resolving().remove(&self.host_id);
			},
		}
	}
}

/// A worker being handed its sessions, from
/// [`FundingRegistry::catch_up_links`]. Dropping it records how the hand-over
/// went, so one whose task is dropped is due again.
struct CatchingUp {
	registry: Arc<FundingRegistry>,
	provider: ProductId,
	generation: u64,
	/// Whether every call was answered; `false` until the hand-over ends.
	answered: bool,
}

impl Drop for CatchingUp {
	fn drop(&mut self) {
		self.registry.caught_up(&self.provider, self.generation, self.answered);
	}
}

/// Run reconciling passes, each after a wake or once the last one's wait is
/// up. Wakes that come during a pass bring one more. The task ends once a pass
/// leaves nothing timed and no wake is queued, so an idle host keeps no task
/// alive; the next wake starts another.
async fn reconcile(services: Weak<RuntimeServices>, mut woken: mpsc::UnboundedReceiver<()>) {
	loop {
		// Wakes queued so far are covered by the pass about to run.
		while woken.try_recv().is_ok() {}
		let wait_ms = {
			let Some(services) = services.upgrade() else {
				return;
			};
			let registry = services.funding().clone();
			registry.reconcile_once(&services).await
		};
		let woke = match wait_ms {
			Some(wait_ms) => {
				let delay = futures_timer::Delay::new(Duration::from_millis(wait_ms));
				match futures::future::select(delay, woken.next()).await {
					Either::Left(_) => true,
					Either::Right((woke, _)) => woke.is_some(),
				}
			},
			None => {
				let Some(services) = services.upgrade() else {
					return;
				};
				// Under the lock a wake sends through, so none is lost between
				// this check and the handle going.
				let mut reconciler = services.funding().lock_reconciler();
				let queued = woken.try_recv().is_ok();
				if !queued {
					reconciler.wake = None;
				}
				queued
			},
		};
		if !woke {
			return;
		}
	}
}

/// Whether the host's engine holds funds under `host_id` that `provider`
/// started in `direction`, from the first status it gives. `Err` when it
/// could not say: no engine, a failed read or no answer in time.
pub(crate) async fn engine_holds(
	services: &RuntimeServices,
	provider: &ProductContext,
	direction: FundingDirection,
	host_id: [u8; 32],
) -> Result<bool, String> {
	match direction {
		FundingDirection::In => {
			let platform = services.top_up_platform().ok_or("no top-up engine")?;
			let mut statuses = platform.subscribe_top_up_status(provider, host_id);
			match within(ENGINE_READ_TIMEOUT, statuses.next()).await {
				None => Err("the top-up engine did not answer".to_string()),
				Some(Some(Ok(_))) => Ok(true),
				Some(None | Some(Err(HostPaymentTopUpStatusSubscribeError::TopUpNotFound))) => {
					Ok(false)
				},
				Some(Some(Err(HostPaymentTopUpStatusSubscribeError::Unknown { reason }))) => {
					Err(reason)
				},
			}
		},
		FundingDirection::Out => {
			let platform = services.payment_platform().ok_or("no payment engine")?;
			let mut statuses = platform.subscribe_payment_status(provider, host_id);
			match within(ENGINE_READ_TIMEOUT, statuses.next()).await {
				None => Err("the payment engine did not answer".to_string()),
				Some(Some(Ok(_))) => Ok(true),
				Some(None | Some(Err(HostPaymentStatusSubscribeError::PaymentNotFound))) => {
					Ok(false)
				},
				Some(Some(Err(HostPaymentStatusSubscribeError::Unknown { reason }))) => Err(reason),
			}
		},
	}
}

/// Why a session could not be opened.
#[derive(Debug, derive_more::Display, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum OpenFundingError {
	/// The host has no funding surface.
	#[display("host has no funding surface")]
	Unsupported,
	/// The user closed the overlay before starting.
	#[display("funding dismissed")]
	Dismissed,
	/// The amount sought is zero.
	#[display("funding amount must be positive")]
	InvalidAmount,
	/// A session with this intent is already held.
	#[display("a funding session with this id already exists")]
	AlreadyExists,
	/// The task showing the overlay was dropped before it finished, as when
	/// the runtime shuts down.
	#[display("funding overlay stopped")]
	Stopped,
	/// The session could not be stored.
	#[display("{_0}")]
	Session(FundingSessionError),
	/// The host failed to show the overlay.
	#[display("{}", _0.reason)]
	Present(GenericError),
}

/// A fresh session id.
pub fn new_funding_intent() -> String {
	format!("fs_{}", nanoid::nanoid!(10))
}

// Pauses between retries when loading the sessions fails on resume.
#[cfg(not(test))]
const RESUME_RETRY_PAUSES: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_mins(1));
#[cfg(test)]
const RESUME_RETRY_PAUSES: Backoff =
	Backoff::new(Duration::from_millis(1), Duration::from_millis(4));

impl RuntimeServices {
	/// Install the host's funding surface and resume the sessions stored
	/// before a restart. Set-once; returns whether this call installed it.
	pub fn install_funding_platform(self: &Arc<Self>, platform: Arc<dyn FundingPlatform>) -> bool {
		let installed = self.funding().install_platform(platform);
		if installed {
			self.resume_funding();
		}
		installed
	}

	/// Open a session on the host's own behalf and show the overlay. Returns
	/// the session id, or `None` when the user closed the overlay without
	/// starting.
	pub async fn open_host_funding(
		self: &Arc<Self>,
		direction: FundingDirection,
		amount: Option<u128>,
	) -> Result<Option<String>, GenericError> {
		match self.open_funding(None, new_funding_intent(), direction, amount).await {
			Ok(session) => Ok(Some(session.intent)),
			Err(OpenFundingError::Dismissed) => Ok(None),
			Err(error) => Err(GenericError { reason: error.to_string() }),
		}
	}

	/// Load persisted sessions, which starts the reconciler on them, so
	/// sessions from before a restart end on time and the host hears of them.
	pub fn resume_funding(self: &Arc<Self>) {
		let services = self.clone();
		self.spawner.spawn(async move {
			let registry = services.funding();
			// The host's session views are fed from what the core has
			// loaded, so a failed load is retried until the sessions are in.
			let mut pauses = RESUME_RETRY_PAUSES;
			retry(
				|| async {
					let loaded = registry
						.commit(current_unix_millis(), |draft| {
							// Ended draft.sessions the host has not acknowledged are
							// handed over again, so the user hears every
							// outcome: those held in full, then the newest
							// compacted ones.
							let mut pending: Vec<String> = draft
								.sessions
								.values()
								.filter(|session| session.needs_handoff())
								.map(|session| session.intent.clone())
								.collect();
							let mut unseen: Vec<PackedSession> = draft
								.pack
								.values()
								.filter(|packed| {
									!packed.acknowledged &&
										!draft.sessions.contains_key(&packed.summary.intent)
								})
								.cloned()
								.collect();
							unseen.sort_by_key(|packed| {
								core::cmp::Reverse(packed.summary.settled_at_ms())
							});
							pending.extend(
								unseen
									.into_iter()
									.take(UNACKNOWLEDGED_LIMIT)
									.map(|packed| packed.summary.intent),
							);
							((), pending)
						})
						.await;
					match loaded {
						Ok(()) => ControlFlow::Break(()),
						// Left for the newer app that wrote them; retrying cannot
						// read them.
						Err(error @ FundingSessionError::NewerFormat { .. }) => {
							tracing::warn!(%error, "funding stays unavailable");
							ControlFlow::Break(())
						},
						Err(error) => ControlFlow::Continue(error),
					}
				},
				|error| {
					let retry_in = pauses.next_pause();
					tracing::warn!(%error, ?retry_in, "loading funding sessions failed");
					retry_in
				},
			)
			.await;
		});
	}

	/// End session `intent` with `stage` as though its funds had moved.
	/// Returns whether it was still in flight.
	#[cfg(any(test, feature = "test-host"))]
	pub async fn settle_funding_for_test(
		&self,
		intent: &str,
		stage: crate::host_logic::funding::FundingStage,
	) -> Result<bool, FundingSessionError> {
		let intent = intent.to_string();
		self.funding()
			.commit(current_unix_millis(), move |draft| {
				let settled = draft
					.sessions
					.get_mut(&intent)
					.filter(|session| !session.is_terminal())
					.map(|session| session.stage = stage)
					.is_some();
				(settled, Vec::from_iter(settled.then_some(intent)))
			})
			.await
	}

	/// Record that the host wrote ended session `intent` into its own
	/// history. Returns whether it was ended and not yet acknowledged.
	pub async fn acknowledge_funding_session(
		&self,
		intent: &str,
	) -> Result<bool, FundingSessionError> {
		self.funding().acknowledge(current_unix_millis(), intent).await
	}

	/// Cancel session `intent` at the user's request, and say what that did;
	/// see [`FundingRegistry::cancel`]. A session not yet started is no
	/// longer started on its best quote.
	pub async fn cancel_funding(&self, intent: &str) -> Result<CancelOutcome, FundingSessionError> {
		self.cancel_funding_auto_start(intent);
		self.funding().cancel(current_unix_millis(), intent).await
	}

	/// Answer the provider's cancel offer on session `intent`: accept it on
	/// `terms`, the terms the host showed, or decline it with `None`.
	pub async fn confirm_funding_cancel(
		&self,
		intent: &str,
		terms: Option<CancelTerms>,
	) -> Result<CancelConfirmation, FundingSessionError> {
		self.funding().confirm_cancel(current_unix_millis(), intent, terms).await
	}

	/// Take over funding `provider_id` began outside the core, as sessions it
	/// serves; see [`FundingRegistry::adopt`]. The provider need not be one
	/// the host offers, as it is given nothing new. Returns the intents
	/// adopted.
	pub async fn adopt_funding_sessions(
		&self,
		provider_id: &ProductId,
		funding: Vec<AdoptedFunding>,
	) -> Result<Vec<String>, FundingSessionError> {
		self.funding().adopt(current_unix_millis(), provider_id, funding).await
	}

	/// Take over the funding getcash's stored jobs still owe the user, as
	/// sessions `provider_id` serves: `top_ups` and `withdrawals` are the
	/// values its product storage held under
	/// [`getcash_jobs::TOP_UPS_KEY`] and [`getcash_jobs::WITHDRAWALS_KEY`],
	/// read as [`getcash_jobs::pending`] describes. Nothing is adopted when
	/// either value is not a map of jobs. Returns the intents adopted.
	pub async fn adopt_getcash_funding(
		&self,
		provider_id: &ProductId,
		top_ups: Option<&[u8]>,
		withdrawals: Option<&[u8]>,
	) -> Result<Vec<String>, GenericError> {
		let funding = getcash_jobs::pending(top_ups, withdrawals)
			.map_err(|error| GenericError { reason: error.to_string() })?;
		Ok(self.adopt_funding_sessions(provider_id, funding).await?)
	}

	/// Take what the host recorded for getcash as `provider_id`'s history:
	/// the top-ups it settled and the payments it made, read as
	/// [`getcash_jobs::history`] describes. `top_up_jobs` and
	/// `withdrawal_jobs` are the values getcash's product storage holds under
	/// [`getcash_jobs::TOP_UPS_KEY`] and [`getcash_jobs::WITHDRAWALS_KEY`]; a
	/// record of a job the core holds, as a session or in history, is left
	/// out. Nothing is taken when either value is not a map of jobs.
	///
	/// A record of a job getcash still stores carries what that job ran on,
	/// read from the job and from the request getcash keeps for it in
	/// `scope` of its product storage. A request that cannot be read leaves
	/// the record without it.
	pub async fn adopt_getcash_history(
		&self,
		provider_id: &ProductId,
		scope: ProductStorageScope,
		top_up_jobs: Option<&[u8]>,
		withdrawal_jobs: Option<&[u8]>,
		top_ups: Vec<getcash_jobs::SettledTopUp>,
		payments: Vec<getcash_jobs::SettledPayment>,
	) -> Result<(), GenericError> {
		let registry = self.funding();
		let held = |intent: &str| registry.get(intent).is_some() || registry.summary(intent).is_some();
		let rows = getcash_jobs::history(top_up_jobs, withdrawal_jobs, top_ups, payments, held)
			.map_err(|error| GenericError { reason: error.to_string() })?;
		let mut funding = Vec::with_capacity(rows.len());
		for row in rows {
			let mut request = None;
			for key in row.request_keys() {
				request = self.read_product_storage(provider_id, scope, &key).await.ok().flatten();
				if request.is_some() {
					break;
				}
			}
			funding.push(row.funding(request.as_deref()));
		}
		self.adopt_funding_sessions(provider_id, funding).await?;
		Ok(())
	}

	/// Hand open session `intent` to the provider the user chose, on the
	/// quote they chose it by. The quote must be one the core offered for
	/// this session, not yet expired and, when the session has an amount,
	/// pricing that amount; the core asked it in the session's direction, so
	/// the provider serves it. Once assigned, the quotes still asked of other
	/// providers end. Returns whether it was open and not yet
	/// assigned.
	pub async fn select_funding_provider(
		self: &Arc<Self>,
		intent: &str,
		provider_id: &ProductId,
		quote_id: &str,
	) -> Result<bool, FundingSessionError> {
		let registry = self.funding();
		let Some(session) = registry.get(intent) else {
			return Ok(false);
		};
		if !self.funding_providers().is_quote_target(provider_id) {
			return Err(FundingSessionError::InvalidProvider {
				reason: format!("{provider_id} is not a funding provider"),
			});
		}
		let choice = self
			.funding_quotes()
			.offered(intent, provider_id, quote_id, current_unix_millis())
			.ok_or_else(|| FundingSessionError::UnknownQuote { quote_id: quote_id.to_string() })?;
		if let Some(amount) = session.amount {
			let priced = choice.balance_amount(session.direction);
			if priced != amount {
				return Err(FundingSessionError::QuoteAmountMismatch {
					quote_id: choice.quote.quote_id.clone(),
					priced,
					amount,
				});
			}
		}
		let shown = self.funding_quotes().list(intent);
		let chosen = super::funding_quotes::chosen_fact(
			session.direction,
			shown.as_ref(),
			provider_id,
			&choice,
		);
		let assigned = registry
			.select_provider(current_unix_millis(), intent, provider_id, choice)
			.await?;
		if assigned {
			registry.report_facts(intent, None, None, vec![chosen]);
			// The others' answers can no longer be used, so the quotes still
			// asked of them stop and let their workers go.
			self.funding_quotes().end(intent);
		}
		Ok(assigned)
	}

	/// Follow a session's top-ups, payment or refund to the end, then settle
	/// it with what moved, from the amounts the provider started them with. A
	/// failed write of the outcome is retried until it is stored or the
	/// session ended some other way; the reconciler follows the session again
	/// if this stops with it still due.
	fn follow_settlement(
		self: Arc<Self>,
		following: Claim<String>,
		provider_id: ProductId,
		settlement: Settlement,
	) {
		let spawner = self.spawner.clone();
		spawner.spawn(async move {
			let registry = following.registry.clone();
			let intent = following.key.clone();
			let provider = ProductContext::new_with_execution(provider_id, ExecutableKind::Worker);
			let refund = matches!(settlement, Settlement::Refund(_));
			let moved = match settlement {
				Settlement::TopUps(top_ups) => {
					let mut credited: Option<u128> = Some(0);
					for funds in &top_ups {
						let Some(claimed) = self
							.follow_funds(&provider, &intent, FundingDirection::In, funds)
							.await
						else {
							credited = None;
							break;
						};
						credited = credited.map(|credited| credited.saturating_add(claimed));
					}
					credited
				},
				Settlement::Payment(funds) => {
					self.follow_funds(&provider, &intent, FundingDirection::Out, &funds).await
				},
				Settlement::Refund(funds) => {
					self.follow_funds(&provider, &intent, FundingDirection::In, &funds).await
				},
			};
			if let Some(moved) = moved {
				let mut pauses = Backoff::new(FOLLOW_RETRY_FIRST, FOLLOW_RETRY_LONGEST);
				loop {
					let settling = intent.clone();
					let settled = registry
						.commit(current_unix_millis(), move |draft| {
							let now_ms = current_unix_millis();
							let settled =
								draft.sessions.get_mut(&settling).is_some_and(|session| {
									if refund {
										session.settle_refund(moved)
									} else {
										session.settle(moved, now_ms)
									}
								});
							((), if settled { vec![settling] } else { Vec::new() })
						})
						.await;
					let Err(error) = settled else {
						break;
					};
					let retry_in = pauses.next_pause();
					tracing::warn!(%error, ?retry_in, "settling a funding session failed");
					futures_timer::Delay::new(retry_in).await;
				}
			}
			drop(following);
		});
	}

	/// Place funds recorded for session `intent` that the host has not
	/// taken: kept as taken once the engine holds them, dropped once it still
	/// does not [`UNKNOWN_FUNDS_GRACE_MS`] after they were recorded, and asked
	/// about again later otherwise. A call under their id that started
	/// meanwhile settles the record itself.
	async fn resolve_start(
		self: Arc<Self>,
		mut asking: Resolving,
		intent: String,
		provider_id: ProductId,
		funds: StartedFunds,
	) {
		let registry = self.funding().clone();
		let provider = ProductContext::new_with_execution(provider_id, ExecutableKind::Worker);
		let held = engine_holds(&self, &provider, funds.direction, funds.host_id).await;
		let now_ms = current_unix_millis();
		let lapse_ms = funds.recorded_at_ms.saturating_add(UNKNOWN_FUNDS_GRACE_MS);
		let retry_ms = now_ms.saturating_add(RESOLVE_RETRY_MS);
		let (taken, next_ms) = match held {
			Ok(true) => (Some(true), None),
			Ok(false) if now_ms >= lapse_ms => (Some(false), None),
			Ok(false) => (None, Some(lapse_ms)),
			Err(reason) => {
				tracing::warn!(
					reason = %crate::logging::HostText::new(&reason),
					"reading recorded funds from the host failed"
				);
				(None, Some(retry_ms))
			},
		};
		let next_ms = match taken {
			None => next_ms,
			Some(taken) => {
				let host_id = funds.host_id;
				let target = intent.clone();
				let written = registry
					.commit(now_ms, |draft| {
						let starting = registry.lock_starting().contains(&host_id);
						let changed = !starting &&
							draft.sessions.get_mut(&target).is_some_and(|session| {
								if taken {
									session.accept_start(&host_id)
								} else {
									session.forget_start(&host_id)
								}
							});
						((), Vec::from_iter(changed.then_some(target)))
					})
					.await;
				written
					.inspect_err(|error| {
						tracing::warn!(%error, "storing where recorded funds stand failed");
					})
					.err()
					.map(|_| retry_ms)
			},
		};
		asking.next_ms = next_ms;
	}

	/// What `funds` moved, read again after a growing wait until the host
	/// reports an outcome. `None` once session `intent` has nothing left to
	/// settle or the host has no engine to ask.
	async fn follow_funds(
		&self,
		provider: &ProductContext,
		intent: &str,
		direction: FundingDirection,
		funds: &StartedFunds,
	) -> Option<u128> {
		let mut pauses = Backoff::new(FOLLOW_RETRY_FIRST, FOLLOW_RETRY_LONGEST);
		loop {
			let read = match direction {
				FundingDirection::In => {
					let Some(platform) = self.top_up_platform() else {
						tracing::warn!("no top-up platform to follow a funding session's claims");
						return None;
					};
					let statuses = platform.subscribe_top_up_status(provider, funds.host_id);
					top_up_moved(statuses, funds, current_unix_millis()).await
				},
				FundingDirection::Out => {
					let Some(platform) = self.payment_platform() else {
						tracing::warn!("no payment platform to follow a funding session's payment");
						return None;
					};
					let statuses = platform.subscribe_payment_status(provider, funds.host_id);
					payment_moved(statuses, funds, current_unix_millis()).await
				},
			};
			if read.is_some() {
				return read;
			}
			futures_timer::Delay::new(pauses.next_pause()).await;
			if self
				.funding()
				.get(intent)
				.is_none_or(|session| session.settlement_due().is_none())
			{
				return None;
			}
		}
	}

	/// Open a session and show the host's funding overlay for it, then wait
	/// for the user to start it or close the overlay. The host's own Balance
	/// card takes this path; a product's `request` stops at
	/// [`Self::show_funding`].
	pub async fn open_funding(
		self: &Arc<Self>,
		product: Option<&ProductContext>,
		intent: String,
		direction: FundingDirection,
		amount: Option<u128>,
	) -> Result<FundingSession, OpenFundingError> {
		let finished = self.show_funding(product, intent, direction, amount).await?;
		finished.await.unwrap_or(Err(OpenFundingError::Stopped))
	}

	/// Open a session and show the host's funding overlay for it. Returns once
	/// the session is held, so it can be watched at once, with the overlay's
	/// outcome to wait for.
	///
	/// A session the user never starts, or that the host fails to show, is
	/// discarded rather than left open. `intent` must be new:
	/// [`OpenFundingError::AlreadyExists`] otherwise.
	pub async fn show_funding(
		self: &Arc<Self>,
		product: Option<&ProductContext>,
		intent: String,
		direction: FundingDirection,
		amount: Option<u128>,
	) -> Result<oneshot::Receiver<Result<FundingSession, OpenFundingError>>, OpenFundingError> {
		let registry = self.funding();
		let platform = registry.platform().ok_or(OpenFundingError::Unsupported)?;
		if amount == Some(0) {
			return Err(OpenFundingError::InvalidAmount);
		}
		let now_ms = current_unix_millis();
		let session = FundingSession::new(
			intent,
			product.map(|product| product.product_id.clone()),
			direction,
			amount,
			now_ms,
		);
		// Up before the session is held, so a cancel from the moment the
		// caller can name the session closes the overlay rather than finding
		// a session it cannot cancel.
		let closing =
			registry.show_overlay(&session.intent).ok_or(OpenFundingError::AlreadyExists)?;
		// Live while the overlay is up, so the overlay can quote and pick a
		// provider, but stored only once the user starts it: an overlay the
		// app is killed under leaves no session behind.
		let presented = match registry.present(now_ms, session.clone()).await {
			Ok(true) => Ok(()),
			Ok(false) => Err(OpenFundingError::AlreadyExists),
			Err(error) => Err(OpenFundingError::Session(error)),
		};
		if let Err(error) = presented {
			registry.settle_overlay(&session.intent, &closing);
			return Err(error);
		}
		let opened = CoreEvent::new(markers::FUNDING_OVERLAY_OPENED)
			.flag("amount_preset", amount.is_some());
		registry.report_facts(&session.intent, Some(&session), None, vec![opened]);
		// The overlay runs on its own task, so nobody has to wait on it: the
		// task starts or discards the session, and watchers hear the outcome.
		let (finished, outcome) = oneshot::channel();
		let services = self.clone();
		let product = product.cloned();
		self.spawner.spawn(async move {
			let result = services.finish_presenting(platform, product, session, closing).await;
			if let Err(error @ (OpenFundingError::Present(_) | OpenFundingError::Session(_))) =
				&result
			{
				tracing::warn!(error = <&str>::from(error), "the funding overlay failed");
			}
			// A caller that does not wait for the result has nothing to hear.
			let _ = finished.send(result);
		});
		Ok(outcome)
	}

	/// Report how session `intent`'s overlay closed, `presented` being the
	/// host's answer, and how far the user got in it.
	fn report_overlay_closed(
		&self,
		intent: &str,
		presented: &Result<FundingPresentOutcome, GenericError>,
	) {
		use super::funding_telemetry::{Furthest, OverlayOutcome};
		let registry = self.funding();
		let furthest = if registry.get(intent).is_some_and(|session| session.provider_id.is_some())
		{
			Furthest::Provider
		} else if registry.telemetry().quoted(intent) {
			Furthest::Quotes
		} else if registry.selection(intent).is_some() {
			Furthest::Rail
		} else {
			Furthest::Amount
		};
		let outcome = match presented {
			Ok(FundingPresentOutcome::Started) => OverlayOutcome::Started,
			Ok(FundingPresentOutcome::Dismissed) => OverlayOutcome::Dismissed,
			Err(_) => OverlayOutcome::Failed,
		};
		let closed = CoreEvent::new(markers::FUNDING_OVERLAY_CLOSED)
			.label("outcome", outcome)
			.label("furthest", furthest);
		registry.report_facts(intent, None, None, vec![closed]);
	}

	/// Show the overlay for presented `session`, then start or discard it by
	/// what the user did, or by a cancel closing the overlay through
	/// `closing`.
	async fn finish_presenting(
		self: Arc<Self>,
		platform: Arc<dyn FundingPlatform>,
		product: Option<ProductContext>,
		session: FundingSession,
		mut closing: oneshot::Receiver<oneshot::Sender<()>>,
	) -> Result<FundingSession, OpenFundingError> {
		let registry = self.funding();
		let presentation = FundingPresentation {
			intent: session.intent.clone(),
			direction: session.direction,
			amount: session.amount,
		};
		self.refresh_funding_providers();
		self.send_funding_options(&session.intent);
		// Every provider's worker starts as the overlay opens, so it is up by
		// the time the first quote is asked of it. A provider the stack does
		// not serve has no worker to start.
		let warm: Vec<_> = self
			.funding_providers()
			.quote_targets()
			.iter()
			.filter_map(|provider_id| WorkerHold::acquire(&self, provider_id).ok())
			.collect();
		let present = platform.present_funding(product.as_ref(), presentation);
		// The cancel is polled first, so one that came before the overlay
		// showed never calls the host. It closes the overlay as though the
		// user dismissed it, and dropping the host's call tells the host to
		// take it down.
		let (presented, settled) = match future::select(&mut closing, present).await {
			Either::Left((settled, _)) => (Ok(FundingPresentOutcome::Dismissed), settled.ok()),
			Either::Right((presented, _)) => (presented, None),
		};
		// Whether a cancel closed the overlay, or came as the host answered:
		// whichever removed the overlay first decides. A cancel that did
		// waits until this returns, holding `_settled`, then asks the
		// provider itself if the session started. A cancel after this finds
		// no overlay and asks again, as a cancel of a session the user left.
		self.report_overlay_closed(&session.intent, &presented);
		let cancelled = registry.settle_overlay(&session.intent, &closing);
		let _settled = settled.or_else(|| closing.try_recv().ok().flatten());
		self.funding_quotes().end(&session.intent);
		// A provider handed the session while the overlay was up keeps its
		// worker: its hold for the session is taken before the overlay's go.
		registry.hold_workers(&self);
		drop(warm);
		match presented {
			Ok(FundingPresentOutcome::Started) => {
				registry
					.start(current_unix_millis(), &session.intent)
					.await
					.map_err(OpenFundingError::Session)?;
				Ok(registry.get(&session.intent).unwrap_or(session))
			},
			outcome => {
				if registry.discard(&session.intent).await {
					registry.telemetry().forget(&session.intent);
					return Err(match outcome {
						Ok(_) => OpenFundingError::Dismissed,
						Err(error) => OpenFundingError::Present(error),
					});
				}
				// A provider took the session while the overlay was up, so it
				// runs as started; unless money already moved, the provider is
				// asked to stop, as the user left without starting. A cancel
				// that closed the overlay asks it once the session started.
				let now_ms = current_unix_millis();
				registry
					.start(now_ms, &session.intent)
					.await
					.map_err(OpenFundingError::Session)?;
				if !cancelled &&
					registry.get(&session.intent).is_some_and(|kept| !kept.money_moved())
				{
					registry
						.cancel_started(now_ms, &session.intent)
						.await
						.map_err(OpenFundingError::Session)?;
				}
				Ok(registry.get(&session.intent).unwrap_or(session))
			},
		}
	}
}

/// What a top-up moved, from its statuses: its recorded amount once a claim
/// is final, what a partial claim reports, nothing once it was not claimed or
/// the host still does not know it [`UNKNOWN_FUNDS_GRACE_MS`] after a report
/// named it. `None` while undecided: an unfinalized claim, a read that failed,
/// or a stream that ended first.
async fn top_up_moved(
	mut statuses: BoxStream<
		'static,
		Result<HostPaymentTopUpStatusSubscribeItem, HostPaymentTopUpStatusSubscribeError>,
	>,
	funds: &StartedFunds,
	now_ms: u64,
) -> Option<u128> {
	while let Some(status) = statuses.next().await {
		match status {
			Ok(HostPaymentTopUpStatusSubscribeItem::Claimed { finalized: true }) => {
				return Some(funds.amount);
			},
			Ok(HostPaymentTopUpStatusSubscribeItem::ClaimedPartially { actual_claimed }) => {
				return Some(actual_claimed);
			},
			Ok(HostPaymentTopUpStatusSubscribeItem::NotClaimed) => return Some(0),
			Err(HostPaymentTopUpStatusSubscribeError::TopUpNotFound) => {
				return unknown_for_good(funds, now_ms).then_some(0);
			},
			Err(HostPaymentTopUpStatusSubscribeError::Unknown { reason }) => {
				tracing::warn!(
					reason = %crate::logging::HostText::new(&reason),
					"reading a top-up's status failed"
				);
				return None;
			},
			Ok(_) => {},
		}
	}
	None
}

/// What a payment moved, from its statuses: its recorded amount once
/// completed, what a partial claim reports, nothing once it failed or the
/// host still does not know it [`UNKNOWN_FUNDS_GRACE_MS`] after a report named
/// it. `None` while undecided.
async fn payment_moved(
	mut statuses: BoxStream<
		'static,
		Result<HostPaymentStatusSubscribeItem, HostPaymentStatusSubscribeError>,
	>,
	funds: &StartedFunds,
	now_ms: u64,
) -> Option<u128> {
	while let Some(status) = statuses.next().await {
		match status {
			Ok(HostPaymentStatusSubscribeItem::Completed) => return Some(funds.amount),
			Ok(HostPaymentStatusSubscribeItem::ClaimedPartially { actual_claimed }) => {
				return Some(actual_claimed);
			},
			Ok(HostPaymentStatusSubscribeItem::Failed { .. }) => return Some(0),
			Err(HostPaymentStatusSubscribeError::PaymentNotFound) => {
				return unknown_for_good(funds, now_ms).then_some(0);
			},
			Err(HostPaymentStatusSubscribeError::Unknown { reason }) => {
				tracing::warn!(
					reason = %crate::logging::HostText::new(&reason),
					"reading a payment's status failed"
				);
				return None;
			},
			Ok(HostPaymentStatusSubscribeItem::Processing) => {},
		}
	}
	None
}

/// Whether funds the host does not know have been unknown long enough after
/// a report named them to count as never started.
fn unknown_for_good(funds: &StartedFunds, now_ms: u64) -> bool {
	now_ms.saturating_sub(funds.named_at_ms.unwrap_or_default()) >= UNKNOWN_FUNDS_GRACE_MS
}

/// The sessions in `held` that reached the moment they count as taking
/// longer by `now_ms` since the host last heard of them. A later report
/// moves that moment, so the host hears of it again.
fn now_taking_longer(held: &mut Held, now_ms: u64) -> Vec<FundingSession> {
	let Held { sessions, told_longer, .. } = held;
	told_longer.retain(|intent| {
		sessions
			.get(intent)
			.and_then(FundingSession::longer_at_ms)
			.is_some_and(|at_ms| at_ms <= now_ms)
	});
	sessions
		.values()
		.filter(|session| {
			session.longer_at_ms().is_some_and(|at_ms| at_ms <= now_ms) &&
				told_longer.insert(session.intent.clone())
		})
		.cloned()
		.collect()
}

/// The provider whose worker session `intent` holds: its assigned provider
/// while it still has work for it.
fn held_for<'a>(
	sessions: &'a HashMap<String, FundingSession>,
	intent: &str,
) -> Option<&'a ProductId> {
	sessions
		.get(intent)
		.filter(|session| session.serves_provider())
		.and_then(|session| session.provider_id.as_ref())
}

#[cfg(test)]
mod tests;
