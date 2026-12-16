//! Ordered state transitions and bounded host-private media IO.

use core::{future::Future, time::Duration};
use std::{collections::VecDeque, sync::Arc};

use crate::platform::{
	MediaBackendCommand, MediaBackendEvent, MediaBackendPeerState, MediaBackendResponse,
	MediaRevocationSource, MediaRevokedPermission, PermissionAuthorizationRequest,
	PermissionAuthorizationStatus,
};
use futures::{
	FutureExt,
	future::{BoxFuture, join_all},
	pin_mut, select_biased,
};
use truapi::{
	CallContext, CallError, CancellationToken,
	latest::{
		HostDevicePermissionRequest, HostMediaError, MediaCallOutcome, MediaEvent, MediaIncomingId,
		MediaIncomingOffer, MediaLocalTracks, MediaOperationId, MediaParticipantId,
		MediaParticipantState, MediaSessionId, MediaTrackState,
	},
};
use zeroize::{Zeroize, Zeroizing};

use super::{
	Instant, JobGuard, MediaService,
	group::{GroupAction, GroupDecline, GroupEngine, is_description, started_link_survives_losing},
	operations::{abort_operation_locked, clamp_actual, operation_reply},
	state::{
		CONNECT_TIMEOUT, Error, INCOMING_LIFETIME, INCOMING_LIMIT, Incoming, IncomingPhase,
		MAX_BYTES, MAX_CANDIDATE, MAX_DESCRIPTION, MAX_MID, MAX_PEER_BYTES, MEDIA_MESSAGE_LIMIT,
		MEDIA_PEER_MESSAGE_LIMIT, OPERATION_TIMEOUT, Operation, Participant, PeerInput, State,
		domain, host_failure, millis,
	},
};
use crate::{
	host_logic::media_protocol::VerifiedAdvertisement,
	runtime::media_signaling::{MediaSignaling, MediaSignalingError, MediaSignalingEvent},
};

const MAX_ACTIONS: usize = 32_768;
/// Total attempts for one handshake message before its link is failed.
const SIGNAL_ATTEMPTS: u8 = 4;
const SIGNAL_RETRY_DELAY: Duration = Duration::from_secs(1);

pub enum Effect {
	Command(MediaBackendCommand),
	StartPeer {
		session_id: MediaSessionId,
		participant_id: MediaParticipantId,
		offerer: bool,
		epoch: u64,
	},
	DrainPeer {
		session_id: MediaSessionId,
		participant_id: MediaParticipantId,
		epoch: u64,
	},
	DrainSignals,
}

pub struct PendingSignal {
	signaling: Arc<MediaSignaling>,
	epoch: u64,
	deadline: Instant,
	recipient: VerifiedAdvertisement,
	payload: Zeroizing<Vec<u8>>,
	attempts: u8,
	not_before: Instant,
}

fn terminal_error(outcome: MediaCallOutcome) -> Error {
	match outcome {
		MediaCallOutcome::PermissionRevoked => CallError::Denied,
		MediaCallOutcome::IdentityLost => domain(HostMediaError::NotConnected),
		MediaCallOutcome::HostFailed | MediaCallOutcome::RuntimeClosed => host_failure(),
		_ => domain(HostMediaError::SessionEnded),
	}
}

/// Lets the calls of the bound authority `act`, then does what they ask for.
fn with_group_locked(
	state: &mut State,
	act: impl FnOnce(&mut GroupEngine) -> Vec<GroupAction>,
) -> Vec<Effect> {
	let actions = state.group.as_mut().map(act).unwrap_or_default();
	apply_actions_locked(state, actions)
}

pub fn decline_incoming_locked(
	state: &mut State,
	id: MediaIncomingId,
	reason: GroupDecline,
) -> Vec<Effect> {
	let effects = with_group_locked(state, |group| group.decline(id, reason));
	state.resolve_incoming(id, reason.resolution());
	effects
}

/// Tells the calls the time, and the certificate once it was renewed.
fn tick_group_locked(state: &mut State) -> Vec<Effect> {
	if let (Some(group), Some(signaling)) = (&mut state.group, &state.signaling) &&
		let Ok(advertisement) = signaling.advertisement()
	{
		group.update_advertisement(advertisement);
	}
	let Some(now) = state.signaling_now() else {
		return Vec::new();
	};
	with_group_locked(state, |group| group.tick(now))
}

pub fn finish_committing(state: &mut State, id: MediaOperationId) {
	let Some(result) = state.operations.get(&id).and_then(|operation| operation.committing.clone())
	else {
		return;
	};
	let reply = operation_reply(state, &result);
	if let Some(operation) = state.operations.get_mut(&id) {
		operation.finish(reply);
	}
}

/// Ends an operation that went wrong. A decision already made stands, and its
/// session ends instead.
pub fn fail_operation_locked(state: &mut State, id: MediaOperationId, error: Error) -> Vec<Effect> {
	let Some(operation) =
		state.operations.get(&id).filter(|operation| operation.committing.is_some())
	else {
		return abort_operation_locked(state, id, error);
	};
	let effects = operation
		.session
		.map(|session| end_session_locked(state, session, MediaCallOutcome::HostFailed))
		.unwrap_or_default();
	finish_committing(state, id);
	effects
}

/// Ends the pending operations that `matches` picks, because what they work on
/// ended as `outcome`.
fn end_operations_locked(
	state: &mut State,
	outcome: MediaCallOutcome,
	matches: impl Fn(&Operation) -> bool,
) -> Vec<Effect> {
	let mut effects = Vec::new();
	for id in state.pending_operations(matches) {
		effects.extend(abort_operation_locked(state, id, terminal_error(outcome)));
		finish_committing(state, id);
	}
	effects
}

pub fn end_session_locked(
	state: &mut State,
	id: MediaSessionId,
	outcome: MediaCallOutcome,
) -> Vec<Effect> {
	let Some(session) = state.sessions.get_mut(&id).filter(|session| session.live()) else {
		return Vec::new();
	};
	// Fence first: every callback and in-flight command observes this tombstone.
	session.end(outcome);
	state.changed(id);
	let mut effects = vec![Effect::Command(MediaBackendCommand::CloseSession { session_id: id })];
	effects
		.extend(end_operations_locked(state, outcome, |operation| operation.session == Some(id)));
	effects.extend(with_group_locked(state, |group| group.end_session(id)));
	effects
}

pub fn end_peer_locked(
	state: &mut State,
	sid: MediaSessionId,
	pid: MediaParticipantId,
	outcome: MediaCallOutcome,
) -> Vec<Effect> {
	let Some(participant) = state
		.sessions
		.get_mut(&sid)
		.and_then(|session| session.participants.get_mut(&pid))
		.filter(|participant| participant.live())
	else {
		return Vec::new();
	};
	participant.end(outcome);
	state.changed(sid);
	let mut effects = vec![Effect::Command(MediaBackendCommand::RemovePeer {
		session_id: sid,
		participant_id: pid,
	})];
	effects.extend(end_operations_locked(state, outcome, |operation| {
		operation.session == Some(sid) && operation.participant == Some(pid)
	}));
	effects.extend(with_group_locked(state, |group| group.remove(sid, pid)));
	effects
}

pub fn end_all_locked(state: &mut State, outcome: MediaCallOutcome) -> Vec<Effect> {
	// Pending data must not delay terminal control, or survive a new authority.
	state.pending_signals.clear();
	state.pending_signal_bytes = 0;
	let mut effects = Vec::new();
	let sessions: Vec<_> = state
		.sessions
		.iter()
		.filter_map(|(id, session)| session.live().then_some(*id))
		.collect();
	for id in sessions {
		effects.extend(end_session_locked(state, id, outcome));
	}
	effects.extend(end_operations_locked(state, outcome, |_| true));
	let incoming: Vec<_> = state
		.incoming
		.iter()
		.filter_map(|(id, incoming)| {
			(!matches!(incoming.phase, IncomingPhase::Resolved(_))).then_some(*id)
		})
		.collect();
	for id in incoming {
		effects.extend(decline_incoming_locked(state, id, GroupDecline::Cancelled));
	}
	effects
}

pub fn revoke_permission_locked(
	state: &mut State,
	permission: MediaRevokedPermission,
) -> Vec<Effect> {
	if permission == MediaRevokedPermission::Calling {
		return end_all_locked(state, MediaCallOutcome::PermissionRevoked);
	}
	let requires_capture = |tracks: &MediaLocalTracks| match permission {
		MediaRevokedPermission::Microphone => tracks.microphone,
		MediaRevokedPermission::Camera => tracks.camera,
		MediaRevokedPermission::Calling => true,
	};
	// Rejecting new capture is not withdrawal of the independent calling grant.
	// Only committed capture intent or still-owned actual capture ends a session.
	let sessions: Vec<_> = state
		.sessions
		.iter()
		.filter_map(|(id, session)| {
			let actual = match permission {
				MediaRevokedPermission::Microphone => session.snapshot.actual.microphone,
				MediaRevokedPermission::Camera => session.snapshot.actual.camera,
				MediaRevokedPermission::Calling => MediaTrackState::Off,
			};
			(session.live() &&
				(requires_capture(&session.snapshot.requested) ||
					actual != MediaTrackState::Off))
				.then_some(*id)
		})
		.collect();
	let mut effects = Vec::new();
	for id in sessions {
		effects.extend(end_session_locked(state, id, MediaCallOutcome::PermissionRevoked));
	}
	// Fence prepared/prompting capture as well, without tearing down its
	// previously committed receive-only session. Late results are canceled.
	for id in state
		.pending_operations(|operation| operation.requested.as_ref().is_some_and(&requires_capture))
	{
		effects.extend(abort_operation_locked(state, id, CallError::Denied));
	}
	effects
}

fn peer_is_current(
	state: &State,
	sid: MediaSessionId,
	pid: MediaParticipantId,
	epoch: u64,
) -> bool {
	!state.closed &&
		!state.fatal &&
		state.epoch == epoch &&
		state.sessions.get(&sid).is_some_and(|session| {
			session.epoch == epoch &&
				session.visible &&
				session.live() &&
				session.participants.get(&pid).is_some_and(|participant| {
					participant.visible && participant.live() && participant.backend_started
				})
		})
}

/// The participant `pid`, while [`peer_is_current`].
fn current_peer(
	state: &mut State,
	sid: MediaSessionId,
	pid: MediaParticipantId,
	epoch: u64,
) -> Option<&mut Participant> {
	if !peer_is_current(state, sid, pid, epoch) {
		return None;
	}
	state.sessions.get_mut(&sid)?.participants.get_mut(&pid)
}

fn input_bytes(input: &PeerInput) -> usize {
	match input {
		PeerInput::Description(description) => description.sdp.len(),
		PeerInput::Candidate(candidate) => {
			candidate.candidate.len() + candidate.mid.as_ref().map_or(0, String::len)
		},
	}
}

fn discard_input(mut input: PeerInput) {
	match &mut input {
		PeerInput::Description(description) => description.sdp.zeroize(),
		PeerInput::Candidate(candidate) => {
			candidate.candidate.zeroize();
			if let Some(mid) = &mut candidate.mid {
				mid.zeroize();
			}
		},
	}
}

fn enqueue_input(
	state: &mut State,
	sid: MediaSessionId,
	pid: MediaParticipantId,
	input: PeerInput,
) -> Vec<Effect> {
	let valid = match &input {
		PeerInput::Description(description) => description.sdp.len() <= MAX_DESCRIPTION,
		PeerInput::Candidate(candidate) => {
			candidate.candidate.len() <= MAX_CANDIDATE &&
				candidate.mid.as_ref().is_none_or(|mid| mid.len() <= MAX_MID)
		},
	};
	let bytes = input_bytes(&input);
	let (messages, total_bytes) = state
		.sessions
		.values()
		.flat_map(|session| session.participants.values())
		.fold((0usize, 0usize), |(messages, bytes), participant| {
			(messages + participant.pending_input.len(), bytes + participant.pending_input_bytes)
		});
	let epoch = state.epoch;
	let Some(participant) = current_peer(state, sid, pid, epoch) else {
		discard_input(input);
		return Vec::new();
	};
	if !valid ||
		participant.pending_input.len() >= MEDIA_PEER_MESSAGE_LIMIT ||
		messages >= MEDIA_MESSAGE_LIMIT ||
		bytes > MAX_PEER_BYTES.saturating_sub(participant.pending_input_bytes) ||
		bytes > MAX_BYTES.saturating_sub(total_bytes)
	{
		discard_input(input);
		return end_peer_locked(state, sid, pid, MediaCallOutcome::HostFailed);
	}
	participant.pending_input_bytes += bytes;
	participant.pending_input.push_back(input);
	if participant.backend_ready && !participant.draining {
		participant.draining = true;
		vec![Effect::DrainPeer { session_id: sid, participant_id: pid, epoch }]
	} else {
		Vec::new()
	}
}

fn dequeue_input(participant: &mut Participant) -> Option<PeerInput> {
	let input = if participant.remote_description_ready {
		participant.pending_input.pop_front()
	} else {
		// Authenticated transport can deliver ICE before SDP. RTC cannot
		// consume it before a remote description is installed.
		participant
			.pending_input
			.iter()
			.position(|input| matches!(input, PeerInput::Description(_)))
			.and_then(|position| participant.pending_input.remove(position))
	}?;
	participant.pending_input_bytes -= input_bytes(&input);
	Some(input)
}

pub fn apply_actions_locked(state: &mut State, actions: Vec<GroupAction>) -> Vec<Effect> {
	let mut actions = VecDeque::from(actions);
	let mut effects = Vec::new();
	let mut applied = 0usize;
	while let Some(action) = actions.pop_front() {
		applied += 1;
		if applied > MAX_ACTIONS {
			state.fatal = true;
			effects.extend(end_all_locked(state, MediaCallOutcome::HostFailed));
			break;
		}
		match action {
			GroupAction::Send { recipient, payload } => {
				let Some(signaling) = state.signaling.clone() else {
					continue;
				};
				if !state.has_signal_room(payload.len()) {
					let failures = state
						.group
						.as_mut()
						.map(|group| group.send_failed(&recipient, &payload))
						.unwrap_or_default();
					actions.extend(failures);
					continue;
				}
				state.pending_signal_bytes += payload.len();
				state.pending_signals.push_back(PendingSignal {
					signaling,
					recipient,
					payload,
					epoch: state.epoch,
					deadline: Instant::now() + OPERATION_TIMEOUT,
					attempts: 1,
					not_before: Instant::now(),
				});
				if state.signal_workers < 8 {
					state.signal_workers += 1;
					effects.push(Effect::DrainSignals);
				}
			},
			GroupAction::Incoming(incoming) => {
				if state.incoming.contains_key(&incoming.incoming_id) {
					continue;
				}
				let rings_for = state
					.signaling_now()
					.and_then(|now| incoming.expires_at.checked_sub(now))
					.filter(|seconds| *seconds > 0)
					.map(|seconds| Duration::from_secs(seconds).min(INCOMING_LIFETIME));
				let live = state
					.incoming
					.values()
					.filter(|incoming| !matches!(incoming.phase, IncomingPhase::Resolved(_)))
					.count();
				let valid_session =
					incoming.existing_session.is_none_or(|id| state.live_session(&id).is_ok());
				let Some(remaining) = rings_for.filter(|_| {
					!state.closed &&
						!state.fatal && live < usize::from(INCOMING_LIMIT) &&
						valid_session && state.has_incoming_room()
				}) else {
					if let Some(group) = &mut state.group {
						actions.extend(group.decline(incoming.incoming_id, GroupDecline::Busy));
					}
					continue;
				};
				let offer = MediaIncomingOffer {
					incoming_id: incoming.incoming_id,
					peer: incoming.peer,
					requested_remote_tracks: incoming.requested,
					remaining_ms: millis(remaining),
					existing_session: incoming.existing_session,
				};
				state.incoming.insert(
					offer.incoming_id,
					Incoming {
						offer: offer.clone(),
						deadline: Instant::now() + remaining,
						epoch: state.epoch,
						phase: IncomingPhase::Open,
					},
				);
				state.emit(|sequence| MediaEvent::IncomingOffered { sequence, offer });
			},
			GroupAction::Resolved { incoming_id, resolution } => {
				// Resolve/cleanup never reserves a new incoming or operation key.
				if let Some(incoming) = state.incoming.get_mut(&incoming_id) &&
					let IncomingPhase::Claimed(id) = incoming.phase
				{
					// The group has already made the terminal decision. Detach
					// the claim before abort cleanup so it cannot replace that
					// reason with a local Cancelled resolution.
					incoming.phase = IncomingPhase::Awaiting;
					effects.extend(abort_operation_locked(
						state,
						id,
						domain(HostMediaError::IncomingExpired),
					));
				}
				state.resolve_incoming(incoming_id, resolution);
			},
			GroupAction::StartPeer { session_id, participant_id, offerer } => {
				let epoch = state.epoch;
				if state.closed || state.fatal {
					continue;
				}
				let Some(session) = state
					.sessions
					.get_mut(&session_id)
					.filter(|session| session.visible && session.live() && session.epoch == epoch)
				else {
					continue;
				};
				let Some(participant) =
					session.participants.get_mut(&participant_id).filter(|participant| {
						participant.visible && participant.live() && !participant.backend_started
					})
				else {
					continue;
				};
				participant.backend_started = true;
				participant.snapshot.state = MediaParticipantState::Connecting;
				participant.deadline = Some(Instant::now() + CONNECT_TIMEOUT);
				state.changed(session_id);
				effects.push(Effect::StartPeer { session_id, participant_id, offerer, epoch });
			},
			GroupAction::EndPeer { session_id, participant_id, outcome } => {
				effects.extend(end_peer_locked(state, session_id, participant_id, outcome));
			},
			GroupAction::EndUnusedAcceptedSession { session_id } => {
				if state.sessions.get(&session_id).is_some_and(|session| {
					session.live() &&
						session.participants.values().all(|participant| !participant.live())
				}) {
					effects.extend(end_session_locked(
						state,
						session_id,
						MediaCallOutcome::RemoteEnded,
					));
				}
			},
			GroupAction::Description { session_id, participant_id, description } => {
				effects.extend(enqueue_input(
					state,
					session_id,
					participant_id,
					PeerInput::Description(description),
				));
			},
			GroupAction::IceCandidate { session_id, participant_id, candidate } => {
				effects.extend(enqueue_input(
					state,
					session_id,
					participant_id,
					PeerInput::Candidate(candidate),
				));
			},
		}
	}
	effects
}

impl MediaService {
	pub fn dispatch_effects(&self, effects: Vec<Effect>) {
		for effect in effects {
			match effect {
				Effect::Command(command) => {
					let call = self.detached_command(command);
					let mut guard = JobGuard::new(self.weak.clone());
					self.spawn(
						async move {
							if call.await {
								guard.complete();
							}
						}
						.boxed(),
					);
				},
				Effect::StartPeer { session_id, participant_id, offerer, epoch } => {
					self.spawn_work(move |service| async move {
						service.start_peer(session_id, participant_id, offerer, epoch).await;
					});
				},
				Effect::DrainPeer { session_id, participant_id, epoch } => {
					self.spawn_work(move |service| async move {
						service.drain_peer(session_id, participant_id, epoch).await;
					});
				},
				Effect::DrainSignals => {
					self.spawn_work(|service| async move { service.drain_signals().await });
				},
			}
		}
	}

	/// Runs `work` on the service if it is still there by then.
	fn spawn_work<F>(&self, work: impl FnOnce(Arc<Self>) -> F + Send + 'static)
	where
		F: Future<Output = ()> + Send + 'static,
	{
		let owner = self.weak.clone();
		let mut guard = JobGuard::new(owner.clone());
		self.spawn(
			async move {
				if let Some(service) = owner.upgrade() {
					work(service).await;
				}
				guard.complete();
			}
			.boxed(),
		);
	}

	/// Runs `command` and says whether the host did it. Holds the host and not
	/// the service, since a dropping service still has to release what it holds.
	pub fn detached_command(&self, command: MediaBackendCommand) -> BoxFuture<'static, bool> {
		let backend = self.backend.clone();
		let product = self.product.clone();
		let runtime_id = self.runtime_id;
		async move {
			let call = backend.media_backend_command(&product, runtime_id, command).fuse();
			let timeout = futures_timer::Delay::new(OPERATION_TIMEOUT).fuse();
			pin_mut!(call, timeout);
			select_biased! {
				_ = timeout => false,
				result = call => matches!(result, Ok(MediaBackendResponse::Done)),
			}
		}
		.boxed()
	}

	async fn start_peer(
		&self,
		sid: MediaSessionId,
		pid: MediaParticipantId,
		offerer: bool,
		epoch: u64,
	) {
		let pending_commit = {
			let state = self.lock();
			if !peer_is_current(&state, sid, pid, epoch) || !self.current_authority(&state) {
				return;
			}
			state
				.operations
				.values()
				.find(|operation| {
					operation.pending() &&
						operation.new_session &&
						operation.session == Some(sid) &&
						operation.committing.is_some()
				})
				.and_then(|operation| {
					operation.completion.clone().map(|completion| (completion, operation.deadline))
				})
		};
		if let Some((completion, deadline)) = pending_commit {
			let remaining = deadline.saturating_duration_since(Instant::now());
			if self
				.bounded(&CancellationToken::default(), remaining, completion)
				.await
				.is_err()
			{
				let effects =
					end_peer_locked(&mut self.lock(), sid, pid, MediaCallOutcome::HostFailed);
				self.dispatch_effects(effects);
				return;
			}
		}
		{
			let state = self.lock();
			if !peer_is_current(&state, sid, pid, epoch) || !self.current_authority(&state) {
				return;
			}
		}
		let result = self
			.command(
				MediaBackendCommand::CreatePeer { session_id: sid, participant_id: pid, offerer },
				CancellationToken::default(),
				OPERATION_TIMEOUT,
			)
			.await;
		let effects = {
			let mut state = self.lock();
			match current_peer(&mut state, sid, pid, epoch) {
				None => vec![Effect::Command(MediaBackendCommand::RemovePeer {
					session_id: sid,
					participant_id: pid,
				})],
				Some(_) if !matches!(result, Ok(MediaBackendResponse::Done)) => {
					end_peer_locked(&mut state, sid, pid, MediaCallOutcome::HostFailed)
				},
				Some(participant) => {
					participant.backend_ready = true;
					if !participant.pending_input.is_empty() && !participant.draining {
						participant.draining = true;
						vec![Effect::DrainPeer { session_id: sid, participant_id: pid, epoch }]
					} else {
						Vec::new()
					}
				},
			}
		};
		self.dispatch_effects(effects);
	}

	async fn drain_peer(&self, sid: MediaSessionId, pid: MediaParticipantId, epoch: u64) {
		loop {
			let input = {
				let mut state = self.lock();
				if !self.current_authority(&state) {
					return;
				}
				let Some(participant) = current_peer(&mut state, sid, pid, epoch) else {
					return;
				};
				let Some(input) = dequeue_input(participant) else {
					participant.draining = false;
					return;
				};
				input
			};
			let description = matches!(input, PeerInput::Description(_));
			let command = match input {
				PeerInput::Description(description) => MediaBackendCommand::ApplyDescription {
					session_id: sid,
					participant_id: pid,
					description,
				},
				PeerInput::Candidate(candidate) => MediaBackendCommand::AddIceCandidate {
					session_id: sid,
					participant_id: pid,
					candidate,
				},
			};
			if !matches!(
				self.command(command, CancellationToken::default(), OPERATION_TIMEOUT).await,
				Ok(MediaBackendResponse::Done)
			) {
				let effects =
					end_peer_locked(&mut self.lock(), sid, pid, MediaCallOutcome::ConnectivityLost);
				self.dispatch_effects(effects);
				return;
			}
			if description {
				let mut state = self.lock();
				let Some(participant) = current_peer(&mut state, sid, pid, epoch) else {
					return;
				};
				participant.remote_description_ready = true;
			}
		}
	}

	/// Whether the link of `signal` is still there and would still send it.
	fn still_sends(&self, state: &State, signal: &PendingSignal) -> bool {
		signal.epoch == state.epoch &&
			self.current_authority(state) &&
			state
				.group
				.as_ref()
				.is_some_and(|group| group.send_current(&signal.recipient, &signal.payload))
	}

	async fn drain_signals(&self) {
		loop {
			let pending = {
				let mut state = self.lock();
				let Some(pending) = state.pending_signals.pop_front() else {
					state.signal_workers -= 1;
					return;
				};
				state.pending_signal_bytes -= pending.payload.len();
				if !self.still_sends(&state, &pending) {
					continue;
				}
				pending
			};
			// A retried handshake waits for a retired transport to reconnect,
			// then is fenced again: the link may have ended meanwhile.
			let wait = pending.not_before.saturating_duration_since(Instant::now());
			if !wait.is_zero() {
				futures_timer::Delay::new(wait).await;
				if !self.still_sends(&self.lock(), &pending) {
					continue;
				}
			}
			let remaining = pending.deadline.saturating_duration_since(Instant::now());
			let mut cx = CallContext::default();
			cx.set_timeout(remaining);
			let sent = if remaining.is_zero() {
				Err(MediaSignalingError::TimedOut)
			} else {
				pending.signaling.send(&pending.recipient, &pending.payload, &cx).await
			};
			if is_description(&pending.payload) {
				if let Err(error) = sent {
					tracing::debug!(%error, "description not sent; the link goes on");
				}
				let effects = {
					let mut state = self.lock();
					if state.epoch != pending.epoch {
						continue;
					}
					with_group_locked(&mut state, |group| {
						group.description_sent(&pending.payload, sent)
					})
				};
				self.dispatch_effects(effects);
				continue;
			}
			if let Err(error) = sent {
				if started_link_survives_losing(&pending.payload) {
					tracing::debug!(%error, "candidate not sent; the link goes on");
					continue;
				}
				let effects = {
					let mut state = self.lock();
					if state.epoch != pending.epoch {
						continue;
					}
					if pending.attempts < SIGNAL_ATTEMPTS &&
						state.has_signal_room(pending.payload.len()) &&
						state.group.as_ref().is_some_and(|group| {
							group.retries_send(&pending.recipient, &pending.payload)
						}) {
						// Same plaintext, new packet: the receiver deduplicates the
						// handshake, so a copy that did land is harmless.
						state.pending_signal_bytes += pending.payload.len();
						let not_before = Instant::now() + SIGNAL_RETRY_DELAY;
						state.pending_signals.push_back(PendingSignal {
							not_before,
							deadline: not_before + OPERATION_TIMEOUT,
							attempts: pending.attempts + 1,
							..pending
						});
						Vec::new()
					} else {
						with_group_locked(&mut state, |group| {
							group.send_failed(&pending.recipient, &pending.payload)
						})
					}
				};
				self.dispatch_effects(effects);
			}
		}
	}

	/// Send the peers `farewells`, then close `signaling`. Holds no reference
	/// to the service, which may be dropping.
	pub fn close_signaling(
		&self,
		signaling: Arc<MediaSignaling>,
		farewells: VecDeque<PendingSignal>,
	) {
		self.spawn(
			async move {
				let mut cx = CallContext::default();
				cx.set_timeout(OPERATION_TIMEOUT);
				let sent = join_all(
					farewells
						.iter()
						.map(|message| signaling.send(&message.recipient, &message.payload, &cx)),
				)
				.await;
				for error in sent.into_iter().filter_map(Result::err) {
					tracing::debug!(%error, "a peer was not told that its call ended");
				}
				signaling.close();
			}
			.boxed(),
		);
	}

	pub fn backend_event(&self, event: MediaBackendEvent) {
		let effects = {
			let mut state = self.lock();
			if state.closed || state.fatal {
				return;
			}
			if !matches!(
				event,
				MediaBackendEvent::ViewportChanged { .. } |
					MediaBackendEvent::PermissionRevoked { .. }
			) && !self.current_authority(&state)
			{
				return;
			}
			match event {
				MediaBackendEvent::ViewportChanged { viewport } => {
					if viewport == state.viewport {
						return;
					}
					if let Some(viewport) = &viewport {
						if viewport.revision <= state.viewport_revision ||
							viewport.device_scale_numerator == 0 ||
							viewport.device_scale_denominator == 0
						{
							return;
						}
						state.viewport_revision = viewport.revision;
					}
					state.viewport = viewport.clone();
					// Retain requested layouts and completions: detach invalidates
					// their viewport, never their monotonically consumed revision.
					state.emit(|sequence| MediaEvent::ViewportChanged { sequence, viewport });
					Vec::new()
				},
				MediaBackendEvent::LocalStateChanged {
					session_id,
					intent_revision,
					state: mut observed,
				} => {
					let epoch = state.epoch;
					let Some(session) = state.sessions.get_mut(&session_id).filter(|session| {
						session.visible &&
							session.live() && session.epoch == epoch &&
							session.intent_revision == intent_revision
					}) else {
						return;
					};
					clamp_actual(&session.snapshot.requested, &mut observed);
					if session.snapshot.actual == observed {
						return;
					}
					session.snapshot.actual = observed;
					state.changed(session_id);
					Vec::new()
				},
				MediaBackendEvent::PeerStateChanged {
					session_id,
					participant_id,
					state: observed,
				} => {
					let epoch = state.epoch;
					let Some(participant) =
						current_peer(&mut state, session_id, participant_id, epoch)
					else {
						return;
					};
					let was_connected = matches!(
						participant.snapshot.state,
						MediaParticipantState::Connected | MediaParticipantState::Reconnecting
					);
					let next = match observed {
						MediaBackendPeerState::Connected => MediaParticipantState::Connected,
						MediaBackendPeerState::Reconnecting => MediaParticipantState::Reconnecting,
						MediaBackendPeerState::Connecting if was_connected => {
							MediaParticipantState::Reconnecting
						},
						MediaBackendPeerState::Connecting => MediaParticipantState::Connecting,
						MediaBackendPeerState::Failed | MediaBackendPeerState::Closed => {
							MediaParticipantState::Left
						},
					};
					if next == MediaParticipantState::Left {
						end_peer_locked(
							&mut state,
							session_id,
							participant_id,
							MediaCallOutcome::ConnectivityLost,
						)
					} else {
						if next == MediaParticipantState::Connected {
							participant.deadline = None;
						} else if participant.deadline.is_none() {
							participant.deadline = Some(Instant::now() + CONNECT_TIMEOUT);
						}
						if next == participant.snapshot.state {
							return;
						}
						participant.snapshot.state = next;
						state.changed(session_id);
						Vec::new()
					}
				},
				MediaBackendEvent::RemoteStateChanged {
					session_id,
					participant_id,
					state: observed,
				} => {
					let epoch = state.epoch;
					let Some(participant) =
						current_peer(&mut state, session_id, participant_id, epoch)
					else {
						return;
					};
					if participant.snapshot.media == observed {
						return;
					}
					participant.snapshot.media = observed;
					state.changed(session_id);
					Vec::new()
				},
				MediaBackendEvent::Description { session_id, participant_id, description } => {
					if !peer_is_current(&state, session_id, participant_id, state.epoch) {
						discard_input(PeerInput::Description(description));
						return;
					}
					if description.sdp.len() > MAX_DESCRIPTION {
						discard_input(PeerInput::Description(description));
						end_peer_locked(
							&mut state,
							session_id,
							participant_id,
							MediaCallOutcome::HostFailed,
						)
					} else {
						with_group_locked(&mut state, |group| {
							group.local_description(session_id, participant_id, description)
						})
					}
				},
				MediaBackendEvent::IceCandidate { session_id, participant_id, candidate } => {
					if !peer_is_current(&state, session_id, participant_id, state.epoch) {
						discard_input(PeerInput::Candidate(candidate));
						return;
					}
					if candidate.candidate.len() > MAX_CANDIDATE ||
						candidate.mid.as_ref().is_some_and(|mid| mid.len() > MAX_MID)
					{
						discard_input(PeerInput::Candidate(candidate));
						end_peer_locked(
							&mut state,
							session_id,
							participant_id,
							MediaCallOutcome::HostFailed,
						)
					} else {
						let Some(now) = state.signaling_now() else {
							discard_input(PeerInput::Candidate(candidate));
							return;
						};
						with_group_locked(&mut state, |group| {
							group.local_candidate(session_id, participant_id, candidate, now)
						})
					}
				},
				MediaBackendEvent::ScreenStopped { session_id } => {
					let epoch = state.epoch;
					let Some(session) = state
						.sessions
						.get_mut(&session_id)
						.filter(|session| session.live() && session.epoch == epoch)
					else {
						return;
					};
					let changed = session.snapshot.requested.screen ||
						session.snapshot.actual.screen != MediaTrackState::Off;
					session.snapshot.requested.screen = false;
					session.snapshot.actual.screen = MediaTrackState::Off;
					let mut effects = Vec::new();
					for id in state.pending_operations(|operation| {
						operation.session == Some(session_id) &&
							operation.requested.as_ref().is_some_and(|tracks| tracks.screen)
					}) {
						effects.extend(abort_operation_locked(
							&mut state,
							id,
							domain(HostMediaError::OperationCancelled),
						));
					}
					if changed {
						state.changed(session_id);
					}
					effects
				},
				MediaBackendEvent::HostEnded { session_id } => {
					if !state
						.sessions
						.get(&session_id)
						.is_some_and(|session| session.live() && session.epoch == state.epoch)
					{
						return;
					}
					end_session_locked(&mut state, session_id, MediaCallOutcome::LocalEnded)
				},
				MediaBackendEvent::PermissionRevoked { permission, source } => {
					drop(state);
					self.backend_permission_revoked(permission, source);
					return;
				},
			}
		};
		self.dispatch_effects(effects);
	}

	fn backend_permission_revoked(
		&self,
		permission: MediaRevokedPermission,
		source: MediaRevocationSource,
	) {
		let (effects, request) = {
			let mut state = self.lock();
			if state.closed || state.fatal {
				return;
			}
			let request = match permission {
				MediaRevokedPermission::Calling => {
					state.binding.as_ref().filter(|_| self.current_authority(&state)).map(
						|binding| PermissionAuthorizationRequest::Calling {
							network: binding.identity.network,
							account: binding.identity.account,
						},
					)
				},
				MediaRevokedPermission::Microphone => Some(PermissionAuthorizationRequest::Device(
					HostDevicePermissionRequest::Microphone,
				)),
				MediaRevokedPermission::Camera => Some(PermissionAuthorizationRequest::Device(
					HostDevicePermissionRequest::Camera,
				)),
			};
			let effects = revoke_permission_locked(&mut state, permission);
			let request = request.filter(|_| {
				source == MediaRevocationSource::Product &&
					!state.permission_writes.contains(&permission)
			});
			if request.is_some() {
				state.permission_writes.insert(permission);
			}
			(effects, request)
		};
		self.dispatch_effects(effects);
		let Some(request) = request else {
			return;
		};
		let owner = self.weak.clone();
		let mut guard = JobGuard::new(owner.clone());
		self.spawn(
			async move {
				let Some(service) = owner.upgrade() else {
					guard.complete();
					return;
				};
				let cancel = CancellationToken::default();
				let result = service
					.bounded(&cancel, OPERATION_TIMEOUT, async {
						let _gate = service.services.media_permission_gate.lock().await;
						service
							.services
							.advance_permission_revision(service.product_id(), &request);
						// Fence all matching runtimes before awaiting storage. OS events
						// never enter this branch or rewrite remembered product consent.
						service
							.services
							.notify_media_permission_revoked(service.product_id(), &request);
						service
							.permissions_service()
							.set_authorization_status(
								&request,
								PermissionAuthorizationStatus::Denied,
							)
							.await
							.map_err(|_| host_failure())
					})
					.await;
				if result.is_ok() {
					service.lock().permission_writes.remove(&permission);
					guard.complete();
				}
			}
			.boxed(),
		);
	}

	pub fn signaling_event(&self, epoch: u64, event: MediaSignalingEvent) {
		let effects = {
			let mut state = self.lock();
			if state.closed ||
				state.fatal || state.epoch != epoch ||
				!self.current_authority(&state)
			{
				return;
			}
			match event {
				MediaSignalingEvent::Message(message) => {
					let Some(now) = state.signaling_now() else {
						return;
					};
					with_group_locked(&mut state, |group| group.receive(*message, now))
				},
				// Signaling transport alone is not a media connectivity observation.
				MediaSignalingEvent::Reconnecting => {
					if let Some(group) = &mut state.group {
						group.set_signaling_ready(false);
					}
					return;
				},
				MediaSignalingEvent::Ready => {
					if let Some(group) = &mut state.group {
						group.set_signaling_ready(true);
					}
					tick_group_locked(&mut state)
				},
			}
		};
		self.dispatch_effects(effects);
	}

	pub fn maintenance(&self) {
		let effects = {
			let mut state = self.lock();
			if state.closed || state.fatal {
				return;
			}
			let now = Instant::now();
			let mut effects = Vec::new();
			for id in state.pending_operations(|operation| operation.deadline <= now) {
				effects.extend(fail_operation_locked(
					&mut state,
					id,
					domain(HostMediaError::TimedOut),
				));
			}
			let expired: Vec<_> = state
				.incoming
				.iter()
				.filter_map(|(id, incoming)| {
					(!matches!(incoming.phase, IncomingPhase::Resolved(_)) &&
						incoming.deadline <= now)
						.then_some(*id)
				})
				.collect();
			for id in expired {
				effects.extend(decline_incoming_locked(&mut state, id, GroupDecline::Expired));
			}
			let expired: Vec<_> = state
				.sessions
				.iter()
				.flat_map(|(sid, session)| {
					session.participants.iter().filter_map(move |(pid, participant)| {
						(session.live() &&
							participant.live() && participant
							.deadline
							.is_some_and(|deadline| deadline <= now))
						.then_some((*sid, *pid))
					})
				})
				.collect();
			for (sid, pid) in expired {
				effects.extend(end_peer_locked(
					&mut state,
					sid,
					pid,
					MediaCallOutcome::ConnectivityLost,
				));
			}
			effects.extend(tick_group_locked(&mut state));
			effects
		};
		self.dispatch_effects(effects);
	}
}

#[cfg(test)]
mod tests;
