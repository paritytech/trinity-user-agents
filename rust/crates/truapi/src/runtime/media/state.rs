//! Runtime-owned capabilities, bounded listeners, and retained operation decisions.

use super::{
	super::{authority::AuthoritySession, media_signaling::MediaSignaling},
	Instant,
	backend::PendingSignal,
	group::GroupEngine,
};
use crate::{
	host_logic::media_protocol::MediaIdentity,
	platform::{MediaDescription, MediaIceCandidate, MediaRevokedPermission},
	terminating_queue::{QueueStream, TerminatingQueue},
};
use core::time::Duration;
use futures::{
	FutureExt,
	channel::oneshot,
	future::{BoxFuture, Shared},
};
use parity_scale_codec::Encode;
use rand_core::{OsRng, RngCore};
use std::{
	collections::{BTreeMap, BTreeSet, VecDeque},
	sync::{Arc, Weak},
};
use truapi::{
	CallError, CancellationToken,
	latest::{
		HostMediaAddParticipantRequest, HostMediaCreateSessionRequest, HostMediaError,
		HostMediaSetLocalTracksRequest, HostMediaSetSurfacesRequest, HostMediaSetSurfacesResponse,
		MediaCallOutcome, MediaCapabilities, MediaEvent, MediaIncomingId, MediaIncomingOffer,
		MediaIncomingResolution, MediaIncomingResponse, MediaLocalState, MediaLocalTracks,
		MediaOperationFailure, MediaOperationId, MediaOperationKind, MediaOperationResult,
		MediaOperationSnapshot, MediaOperationState, MediaParticipantId, MediaParticipantSnapshot,
		MediaParticipantState, MediaPeer, MediaRemoteState, MediaResource, MediaSessionId,
		MediaSessionSnapshot, MediaSessionState, MediaTrackState, MediaViewport,
	},
};

pub type Error = CallError<HostMediaError>;
pub type Result<T, E = Error> = std::result::Result<T, E>;
/// Most sessions one runtime remembers, ended ones included.
pub const SESSION_BUDGET: u16 = 256;
/// Most participants one runtime remembers, those who left included.
pub const PARTICIPANT_BUDGET: u16 = 2048;
/// Most incoming offers one runtime remembers, finished ones included.
pub const INCOMING_BUDGET: u16 = 4096;
/// Most operations one runtime remembers, finished ones included.
pub const OPERATION_BUDGET: u16 = 8192;
/// Most offers that can ring at once.
pub const INCOMING_LIMIT: u16 = 32;
/// Most event subscriptions a product can hold at once.
pub const LISTENER_LIMIT: u16 = 8;
/// Most events that can wait for one subscription.
pub const EVENT_LIMIT: u16 = 128;
/// Bytes of descriptions and candidates that can wait for one peer.
pub const MAX_PEER_BYTES: usize = 256 * 1024;
/// Bytes of descriptions and candidates that can wait across all peers.
pub const MAX_BYTES: usize = 1024 * 1024;
/// Bytes of one session description.
pub const MAX_DESCRIPTION: usize = 64 * 1024;
/// Bytes of one ICE candidate.
pub const MAX_CANDIDATE: usize = 4096;
/// Bytes of the media line ID of a candidate.
pub const MAX_MID: usize = 256;
/// How long an offer rings.
pub const INCOMING_LIFETIME: Duration = Duration::from_secs(60);
pub const OPERATION_TIMEOUT: Duration = Duration::from_secs(5);
pub const CONSENT_TIMEOUT: Duration = Duration::from_secs(60);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Most messages that can wait for one peer: 64 ICE candidates, about twice a
/// measured burst, and two description or control messages. Draining makes
/// room again, so this is not a lifetime quota.
///
/// A peer over the limit fails. Dropping a candidate instead could discard its
/// only working route.
pub const MEDIA_PEER_MESSAGE_LIMIT: usize = 64 + 2;
/// Most messages that can wait in one runtime queue, for all peers together.
pub const MEDIA_MESSAGE_LIMIT: usize = 4 * MEDIA_PEER_MESSAGE_LIMIT;

/// `duration` as the milliseconds a product reads.
pub fn millis(duration: Duration) -> u32 {
	u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}
pub fn domain(error: HostMediaError) -> Error {
	CallError::Domain(error)
}
pub fn host_failure() -> Error {
	CallError::HostFailure { reason: "media host failure".into() }
}
pub fn exhausted(resource: MediaResource) -> Error {
	domain(HostMediaError::ResourceExhausted { resource })
}
pub fn failure(error: &Error) -> MediaOperationFailure {
	match error {
		CallError::Denied => MediaOperationFailure::Denied,
		CallError::Domain(error) => MediaOperationFailure::Domain { error: error.clone() },
		_ => MediaOperationFailure::HostFailure,
	}
}
pub fn from_failure(failure: MediaOperationFailure) -> Error {
	match failure {
		MediaOperationFailure::Denied => CallError::Denied,
		MediaOperationFailure::Domain { error } => domain(error),
		MediaOperationFailure::HostFailure => host_failure(),
	}
}
pub fn off_tracks() -> MediaLocalTracks {
	MediaLocalTracks {
		microphone: false,
		camera: false,
		screen: false,
		camera_preference: None,
		audio_preference: None,
	}
}
pub fn all_off(tracks: &MediaLocalTracks) -> bool {
	!tracks.microphone && !tracks.camera && !tracks.screen
}
pub fn off_local() -> MediaLocalState {
	MediaLocalState {
		microphone: MediaTrackState::Off,
		camera: MediaTrackState::Off,
		screen: MediaTrackState::Off,
		camera_kind: None,
		audio_route: None,
	}
}
pub fn off_remote() -> MediaRemoteState {
	MediaRemoteState {
		microphone: MediaTrackState::Off,
		camera: MediaTrackState::Off,
		screen: MediaTrackState::Off,
	}
}
pub fn starting(tracks: &MediaLocalTracks) -> MediaLocalState {
	let state = |enabled| if enabled { MediaTrackState::Starting } else { MediaTrackState::Off };
	MediaLocalState {
		microphone: state(tracks.microphone),
		camera: state(tracks.camera),
		screen: state(tracks.screen),
		camera_kind: None,
		audio_route: None,
	}
}
pub fn same_authority(a: &AuthoritySession, b: &AuthoritySession) -> bool {
	a.public_key == b.public_key && a.validation_id == b.validation_id
}

#[derive(Clone, Encode)]
pub enum Mutation {
	Create(HostMediaCreateSessionRequest),
	Add(HostMediaAddParticipantRequest),
	Accept {
		incoming_id: MediaIncomingId,
		operation_id: MediaOperationId,
		session_id: Option<MediaSessionId>,
		tracks: Option<MediaLocalTracks>,
	},
	Tracks(HostMediaSetLocalTracksRequest),
}
impl Mutation {
	pub fn id(&self) -> MediaOperationId {
		match self {
			Self::Create(request) => request.operation_id,
			Self::Add(request) => request.operation_id,
			Self::Accept { operation_id, .. } => *operation_id,
			Self::Tracks(request) => request.operation_id,
		}
	}
	pub fn kind(&self) -> MediaOperationKind {
		match self {
			Self::Create(_) => MediaOperationKind::CreateSession,
			Self::Add(_) => MediaOperationKind::AddParticipant,
			Self::Accept { .. } => MediaOperationKind::AcceptIncoming,
			Self::Tracks(_) => MediaOperationKind::SetLocalTracks,
		}
	}
	pub fn fingerprint(&self) -> [u8; 32] {
		let mut hash = blake2b_simd::Params::new().hash_length(32).to_state();
		hash.update(b"truapi-media-operation-v1");
		struct HashOutput<'a>(&'a mut blake2b_simd::State);
		impl parity_scale_codec::Output for HashOutput<'_> {
			fn write(&mut self, bytes: &[u8]) {
				self.0.update(bytes);
			}
		}
		self.encode_to(&mut HashOutput(&mut hash));
		let mut result = [0; 32];
		result.copy_from_slice(hash.finalize().as_bytes());
		result
	}
}

#[derive(Clone)]
pub enum MutationReply {
	Session(MediaSessionSnapshot),
	Participant(MediaParticipantSnapshot),
	Incoming(MediaIncomingResponse),
}
pub type Completion = Shared<BoxFuture<'static, Result<MutationReply>>>;

pub struct Operation {
	pub snapshot: MediaOperationSnapshot,
	pub fingerprint: Option<[u8; 32]>,
	pub completion: Option<Completion>,
	pub sender: Option<oneshot::Sender<Result<MutationReply>>>,
	pub cancel: CancellationToken,
	pub started: Instant,
	pub deadline: Instant,
	pub epoch: u64,
	pub session: Option<MediaSessionId>,
	pub participant: Option<MediaParticipantId>,
	pub incoming: Option<MediaIncomingId>,
	pub new_session: bool,
	pub intent_revision: u64,
	pub requested: Option<MediaLocalTracks>,
	pub owns_participant: bool,
	/// A logical decision cannot be changed into failure/cancellation by a lost
	/// backend reply. Its exact resource result survives subsequent teardown.
	pub committing: Option<MediaOperationResult>,
}
impl Operation {
	pub fn new(request: &Mutation, epoch: u64) -> Self {
		let (sender, receiver) = oneshot::channel();
		let completion = async move { receiver.await.unwrap_or_else(|_| Err(host_failure())) }
			.boxed()
			.shared();
		let started = Instant::now();
		Self {
			snapshot: MediaOperationSnapshot {
				operation_id: request.id(),
				kind: Some(request.kind()),
				state: MediaOperationState::Pending,
			},
			fingerprint: Some(request.fingerprint()),
			completion: Some(completion),
			sender: Some(sender),
			cancel: CancellationToken::default(),
			started,
			deadline: started + OPERATION_TIMEOUT,
			..Self::tombstone(request.id(), epoch)
		}
	}
	/// One that was cancelled before it was asked for.
	pub fn tombstone(id: MediaOperationId, epoch: u64) -> Self {
		let now = Instant::now();
		let cancel = CancellationToken::default();
		cancel.cancel();
		Self {
			snapshot: MediaOperationSnapshot {
				operation_id: id,
				kind: None,
				state: MediaOperationState::Cancelled,
			},
			fingerprint: None,
			completion: None,
			sender: None,
			cancel,
			started: now,
			deadline: now,
			epoch,
			session: None,
			participant: None,
			incoming: None,
			new_session: false,
			intent_revision: 0,
			committing: None,
			requested: None,
			owns_participant: false,
		}
	}
	pub fn pending(&self) -> bool {
		matches!(self.snapshot.state, MediaOperationState::Pending)
	}
	pub fn abort(&mut self, error: Error) -> bool {
		if !self.pending() || self.committing.is_some() {
			return false;
		}
		self.cancel.cancel();
		self.snapshot.state = if error == domain(HostMediaError::OperationCancelled) {
			MediaOperationState::Cancelled
		} else {
			MediaOperationState::Failed { failure: failure(&error) }
		};
		if let Some(sender) = self.sender.take() {
			let _ = sender.send(Err(error));
		}
		true
	}
	pub fn finish(&mut self, reply: Result<MutationReply>) {
		if !self.pending() {
			return;
		}
		if let Some(result) = self.committing.take() {
			self.snapshot.state = MediaOperationState::Committed { result };
		} else if let Err(error) = &reply {
			self.snapshot.state = MediaOperationState::Failed { failure: failure(error) };
		} else {
			// Successful mutations always establish their logical decision first.
			self.snapshot.state =
				MediaOperationState::Failed { failure: MediaOperationFailure::HostFailure };
			if let Some(sender) = self.sender.take() {
				let _ = sender.send(Err(host_failure()));
			}
			return;
		}
		if let Some(sender) = self.sender.take() {
			let _ = sender.send(reply);
		}
	}
}

pub enum PeerInput {
	Description(MediaDescription),
	Candidate(MediaIceCandidate),
}
pub struct Participant {
	pub snapshot: MediaParticipantSnapshot,
	pub visible: bool,
	pub backend_started: bool,
	pub backend_ready: bool,
	pub pending_input: VecDeque<PeerInput>,
	pub draining: bool,
	pub pending_input_bytes: usize,
	pub remote_description_ready: bool,
	pub deadline: Option<Instant>,
}
impl Participant {
	pub fn new(id: MediaParticipantId, peer: MediaPeer) -> Self {
		Self {
			snapshot: MediaParticipantSnapshot {
				participant_id: id,
				peer,
				state: MediaParticipantState::Inviting,
				media: off_remote(),
				outcome: None,
			},
			visible: false,
			backend_started: false,
			backend_ready: false,
			pending_input: VecDeque::new(),
			deadline: None,
			draining: false,
			pending_input_bytes: 0,
			remote_description_ready: false,
		}
	}
	pub fn live(&self) -> bool {
		self.snapshot.state != MediaParticipantState::Left
	}
	pub fn end(&mut self, outcome: MediaCallOutcome) {
		self.snapshot.state = MediaParticipantState::Left;
		self.snapshot.media = off_remote();
		self.snapshot.outcome = Some(outcome);
		self.pending_input.clear();
		self.pending_input_bytes = 0;
		self.draining = false;
		self.remote_description_ready = false;
		self.deadline = None;
		self.backend_ready = false;
	}
}

pub struct Session {
	/// Participants are materialized only at the public snapshot boundary.
	pub snapshot: MediaSessionSnapshot,
	pub participants: BTreeMap<MediaParticipantId, Participant>,
	pub visible: bool,
	pub epoch: u64,
	pub terminal_published: bool,
	pub intent_revision: u64,
	pub admitted_intent: u64,
	pub track_operation: Option<MediaOperationId>,
	/// Logical publication can precede the backend's session installation.
	pub backend_opening: Option<Completion>,
	pub layout: Option<HostMediaSetSurfacesRequest>,
	pub layout_completion: Option<Shared<BoxFuture<'static, Result<HostMediaSetSurfacesResponse>>>>,
}
impl Session {
	pub fn new(id: MediaSessionId, epoch: u64) -> Self {
		Self {
			snapshot: MediaSessionSnapshot {
				session_id: id,
				revision: 0,
				state: MediaSessionState::Ready,
				requested: off_tracks(),
				actual: off_local(),
				participants: Vec::new(),
				outcome: None,
			},
			participants: BTreeMap::new(),
			visible: false,
			epoch,
			terminal_published: false,
			intent_revision: 0,
			admitted_intent: 0,
			track_operation: None,
			backend_opening: None,
			layout: None,
			layout_completion: None,
		}
	}
	pub fn live(&self) -> bool {
		self.snapshot.state != MediaSessionState::Ended
	}
	pub fn current(&self) -> MediaSessionSnapshot {
		let mut snapshot = self.snapshot.clone();
		snapshot.participants = self
			.participants
			.values()
			.filter(|p| p.visible)
			.map(|p| p.snapshot.clone())
			.collect();
		snapshot
	}
	pub fn aggregate(&self) -> MediaSessionState {
		if !self.live() {
			return MediaSessionState::Ended;
		}
		let mut result = MediaSessionState::Ready;
		let rank = |state| match state {
			MediaSessionState::Ended => 0,
			MediaSessionState::Reconnecting => 1,
			MediaSessionState::Connecting => 2,
			MediaSessionState::Negotiating => 3,
			MediaSessionState::Connected => 4,
			MediaSessionState::Ready => 5,
		};
		for participant in self.participants.values().filter(|p| p.visible) {
			let state = match participant.snapshot.state {
				MediaParticipantState::Inviting => MediaSessionState::Negotiating,
				MediaParticipantState::Connecting => MediaSessionState::Connecting,
				MediaParticipantState::Connected => MediaSessionState::Connected,
				MediaParticipantState::Reconnecting => MediaSessionState::Reconnecting,
				MediaParticipantState::Left => continue,
			};
			if rank(state) < rank(result) {
				result = state;
			}
		}
		result
	}
	pub fn end(&mut self, outcome: MediaCallOutcome) {
		if !self.live() {
			return;
		}
		self.snapshot.state = MediaSessionState::Ended;
		self.snapshot.outcome = Some(outcome);
		self.snapshot.requested = off_tracks();
		self.snapshot.actual = off_local();
		self.track_operation = None;
		for participant in self.participants.values_mut().filter(|p| p.live()) {
			participant.end(outcome);
		}
	}
}

#[derive(Clone, Copy)]
pub enum IncomingPhase {
	Open,
	Claimed(MediaOperationId),
	Awaiting,
	Resolved(MediaIncomingResolution),
}
pub struct Incoming {
	pub offer: MediaIncomingOffer,
	pub deadline: Instant,
	pub epoch: u64,
	pub phase: IncomingPhase,
}
impl Incoming {
	pub fn current(&self, now: Instant) -> Option<MediaIncomingOffer> {
		if !matches!(self.phase, IncomingPhase::Open) || self.deadline <= now {
			return None;
		}
		let mut offer = self.offer.clone();
		offer.remaining_ms =
			millis(self.deadline.saturating_duration_since(now).min(INCOMING_LIFETIME));
		Some(offer)
	}
}

pub struct Binding {
	pub session: AuthoritySession,
	pub identity: MediaIdentity,
}
/// One subscription of the product to its media events.
pub type Listener = TerminatingQueue<MediaEvent, Error>;

pub struct State {
	pub capabilities: Option<MediaCapabilities>,
	pub backend_started: bool,
	pub fatal: bool,
	pub closed: bool,
	pub epoch: u64,
	/// Withdrawals the host reported that are not stored yet. Nothing new
	/// starts while one is pending.
	pub permission_writes: BTreeSet<MediaRevokedPermission>,
	pub binding: Option<Binding>,
	pub signaling: Option<Arc<MediaSignaling>>,
	/// The background connector owns every signaling start for this runtime.
	pub signaling_started: bool,
	/// Present while the connector waits between attempts; firing it retries now.
	pub signaling_wake: Option<oneshot::Sender<()>>,
	/// A waiter asked for a retry the connector has not yet taken. Sticky, so a
	/// request made during an attempt skips the backoff after that attempt.
	pub retry_requested: bool,
	/// Operations waiting, within their own deadline, for signaling to bind.
	pub ready_waiters: Vec<oneshot::Sender<()>>,
	pub group: Option<GroupEngine>,
	pub pending_signals: VecDeque<PendingSignal>,
	pub pending_signal_bytes: usize,
	pub signal_workers: usize,
	pub sessions: BTreeMap<MediaSessionId, Session>,
	pub issued_participants: usize,
	pub incoming: BTreeMap<MediaIncomingId, Incoming>,
	pub operations: BTreeMap<MediaOperationId, Operation>,
	pub listeners: Vec<Weak<Listener>>,
	pub sequence: u64,
	pub viewport: Option<MediaViewport>,
	pub viewport_revision: u64,
}
impl State {
	pub fn new() -> Self {
		Self {
			capabilities: None,
			backend_started: false,
			fatal: false,
			closed: false,
			epoch: 0,
			permission_writes: BTreeSet::new(),
			pending_signals: VecDeque::new(),
			pending_signal_bytes: 0,
			signal_workers: 0,
			binding: None,
			signaling: None,
			signaling_started: false,
			signaling_wake: None,
			retry_requested: false,
			ready_waiters: Vec::new(),
			group: None,
			sessions: BTreeMap::new(),
			issued_participants: 0,
			incoming: BTreeMap::new(),
			operations: BTreeMap::new(),
			listeners: Vec::new(),
			sequence: 0,
			viewport: None,
			viewport_revision: 0,
		}
	}
	pub fn ensure_open(&self) -> Result<()> {
		if self.closed || self.fatal { Err(host_failure()) } else { Ok(()) }
	}
	pub fn session(&self, id: &MediaSessionId) -> Result<&Session> {
		self.sessions
			.get(id)
			.filter(|session| session.visible)
			.ok_or_else(|| domain(HostMediaError::InvalidHandle))
	}
	pub fn live_session(&self, id: &MediaSessionId) -> Result<&Session> {
		let session = self.session(id)?;
		if session.epoch != self.epoch || !session.live() {
			Err(domain(HostMediaError::SessionEnded))
		} else {
			Ok(session)
		}
	}
	pub fn pending_operations(
		&self,
		matches: impl Fn(&Operation) -> bool,
	) -> Vec<MediaOperationId> {
		self.operations
			.iter()
			.filter(|(_, operation)| operation.pending() && matches(operation))
			.map(|(id, _)| *id)
			.collect()
	}
	/// The time of the bound signaling, in Unix seconds.
	pub fn signaling_now(&self) -> Option<u64> {
		self.signaling.as_ref()?.now().ok()
	}
	/// Whether one more message of `bytes` can wait to be sent.
	pub fn has_signal_room(&self, bytes: usize) -> bool {
		self.pending_signals.len() < MEDIA_MESSAGE_LIMIT &&
			bytes <= MAX_BYTES.saturating_sub(self.pending_signal_bytes)
	}
	pub fn prune_listeners(&mut self) {
		self.listeners
			.retain(|weak| weak.upgrade().is_some_and(|listener| !listener.is_closed()));
	}
	pub fn require_listener(&mut self) -> Result<()> {
		self.prune_listeners();
		if self.listeners.is_empty() {
			Err(domain(HostMediaError::SubscriptionRequired))
		} else {
			Ok(())
		}
	}
	pub fn subscribe(&mut self) -> Result<QueueStream<MediaEvent, Error>> {
		self.ensure_open()?;
		self.prune_listeners();
		if self.listeners.len() >= usize::from(LISTENER_LIMIT) {
			return Err(exhausted(MediaResource::Subscriptions));
		}
		let now = Instant::now();
		let snapshot = MediaEvent::Snapshot {
			sequence: self.sequence,
			sessions: self
				.sessions
				.values()
				.filter(|session| session.visible && session.epoch == self.epoch)
				.map(Session::current)
				.collect(),
			incoming: self
				.incoming
				.values()
				.filter(|incoming| incoming.epoch == self.epoch)
				.filter_map(|incoming| incoming.current(now))
				.collect(),
			viewport: self.viewport.clone(),
		};
		let listener = Arc::new(Listener::new(
			usize::from(EVENT_LIMIT),
			domain(HostMediaError::EventOverflow),
		));
		listener.push(snapshot).map_err(|_| host_failure())?;
		self.listeners.push(Arc::downgrade(&listener));
		Ok(listener.read(|| ()))
	}
	pub fn emit(&mut self, make: impl FnOnce(u64) -> MediaEvent) {
		let Some(sequence) = self.sequence.checked_add(1) else {
			self.fatal = true;
			self.close_listeners(host_failure());
			return;
		};
		self.sequence = sequence;
		let event = make(sequence);
		self.listeners.retain(|weak| match weak.upgrade() {
			Some(listener) => listener.push(event.clone()).is_ok(),
			None => false,
		});
	}
	pub fn changed(&mut self, id: MediaSessionId) {
		let Some(session) = self.sessions.get_mut(&id) else {
			return;
		};
		if !session.visible || session.terminal_published {
			return;
		}
		let Some(revision) = session.snapshot.revision.checked_add(1) else {
			self.fatal = true;
			self.close_listeners(host_failure());
			return;
		};
		session.snapshot.revision = revision;
		session.snapshot.state = session.aggregate();
		session.terminal_published = !session.live();
		let snapshot = session.current();
		self.emit(|sequence| MediaEvent::SessionChanged { sequence, session: snapshot });
	}
	pub fn close_listeners(&mut self, error: Error) {
		for listener in self.listeners.drain(..).filter_map(|weak| weak.upgrade()) {
			listener.fail(error.clone());
		}
	}
	pub fn finish_listeners(&mut self) {
		for listener in self.listeners.drain(..).filter_map(|weak| weak.upgrade()) {
			listener.finish();
		}
	}
	pub fn resolve_incoming(&mut self, id: MediaIncomingId, resolution: MediaIncomingResolution) {
		let Some(incoming) = self.incoming.get_mut(&id) else {
			return;
		};
		if matches!(incoming.phase, IncomingPhase::Resolved(_)) {
			return;
		}
		let claimed = match incoming.phase {
			IncomingPhase::Claimed(operation) => Some(operation),
			_ => None,
		};
		incoming.phase = IncomingPhase::Resolved(resolution);
		if let Some(operation) = claimed.and_then(|id| self.operations.get_mut(&id)) {
			operation.abort(domain(HostMediaError::IncomingExpired));
		}
		self.emit(|sequence| MediaEvent::IncomingResolved {
			sequence,
			incoming_id: id,
			result: resolution,
		});
	}
	/// Whether one more offer can be kept, forgetting the one that stopped
	/// ringing longest ago when full.
	pub fn has_incoming_room(&mut self) -> bool {
		if self.incoming.len() < usize::from(INCOMING_BUDGET) {
			return true;
		}
		let now = Instant::now();
		let oldest = self
			.incoming
			.iter()
			.filter(|(_, incoming)| {
				matches!(incoming.phase, IncomingPhase::Resolved(_)) && incoming.deadline <= now
			})
			.min_by_key(|(_, incoming)| incoming.deadline)
			.map(|(id, _)| *id);
		oldest.is_some_and(|id| self.incoming.remove(&id).is_some())
	}
	pub fn new_session_id(&self) -> Result<MediaSessionId> {
		if self.sessions.len() >= usize::from(SESSION_BUDGET) {
			return Err(exhausted(MediaResource::Sessions));
		}
		mint(MediaSessionId, |id| self.sessions.contains_key(id))
	}
	pub fn new_participant_id(&self) -> Result<MediaParticipantId> {
		if self.issued_participants >= usize::from(PARTICIPANT_BUDGET) {
			return Err(exhausted(MediaResource::Participants));
		}
		mint(MediaParticipantId, |id| {
			self.sessions.values().any(|session| session.participants.contains_key(id))
		})
	}
}
fn mint<Id>(make: fn([u8; 32]) -> Id, used: impl Fn(&Id) -> bool) -> Result<Id> {
	for _ in 0..8 {
		let mut bytes = [0; 32];
		OsRng.try_fill_bytes(&mut bytes).map_err(|_| host_failure())?;
		let id = make(bytes);
		if !used(&id) {
			return Ok(id);
		}
	}
	Err(host_failure())
}
