//! Private V1 group control. The owner serializes this state machine and performs
//! its returned actions; neither transport nor capture is accessible here.

use crate::platform::{MediaDescription, MediaDescriptionKind, MediaIceCandidate};
use parity_scale_codec::{Decode, Encode};
use std::collections::VecDeque;
use truapi::latest::{
	HostMediaError, MediaAccount, MediaCallOutcome, MediaIncomingId, MediaIncomingResolution,
	MediaLocalTracks, MediaNetwork, MediaParticipantId, MediaPeer, MediaRemoteState, MediaResource,
	MediaSessionId, MediaTrackState,
};
use zeroize::{Zeroize, Zeroizing};

use super::state::{
	INCOMING_BUDGET, INCOMING_LIFETIME, INCOMING_LIMIT, MAX_BYTES, MAX_CANDIDATE, MAX_DESCRIPTION,
	MAX_MID, MAX_PEER_BYTES, MEDIA_MESSAGE_LIMIT, MEDIA_PEER_MESSAGE_LIMIT, PARTICIPANT_BUDGET,
	SESSION_BUDGET, off_remote,
};
use crate::{
	host_logic::media_protocol::{
		AuthenticatedMediaMessage, CLOCK_SKEW, MAX_ADVERTISEMENT_BYTES, MAX_PACKET_LIFETIME,
		MAX_PLAINTEXT_BYTES, MAX_PRODUCT_ID_BYTES, MediaIdentity, VerifiedAdvertisement,
		decode_advertisement, decode_bounded_bytes, random_id,
	},
	runtime::media_signaling::MediaSignalingError,
};

const VERSION: u16 = 1;
const INVITATION_SECONDS: u64 = INCOMING_LIFETIME.as_secs();
const ACCEPTANCE_SECONDS: u64 = 30;
const MAX_ENDPOINTS: usize = 32;
const MAX_PROPOSALS: usize = 32;
// Half-trickle embeds the initial burst in SDP. Six late candidates per link
// per MAX_PACKET_LIFETIME leave room in the shared 50-live-statement allowance:
// normal two-party setup/teardown uses at most ten statements per side, excluding
// advertisements, renewal, retries and multi-endpoint invites. Reserve two slots
// for relay candidates so a slow TURN allocation cannot lose to host/srflx.
const MAX_TRICKLED_CANDIDATES: usize = 6;
const RESERVED_RELAY_CANDIDATES: usize = 2;
/// Failed sends of one description before it is dropped. The pauses between
/// them outlast [`MAX_PACKET_LIFETIME`], when a full allowance has room again.
const DESCRIPTION_ATTEMPTS: u32 = 7;
/// Seconds before a description tries again for a renewed certificate.
const CERTIFICATE_PAUSE: u64 = 30;
/// Descriptions of one peer remembered to ignore a second copy.
const REMEMBERED_DESCRIPTIONS: usize = 4;

/// The call a session belongs to, the same for all its participants.
#[derive(Clone, Copy, PartialEq, Eq, Encode, Decode)]
struct GroupId([u8; 32]);

/// One invitation or introduction between two endpoints of a group.
#[derive(Clone, Copy, PartialEq, Eq, Encode, Decode)]
struct LinkId([u8; 32]);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct EndpointKey {
	account: [u8; 32],
	/// `None` until one endpoint of an invited account answers.
	endpoint_id: Option<[u8; 32]>,
}

pub struct GroupIncoming {
	pub incoming_id: MediaIncomingId,
	pub peer: MediaPeer,
	pub requested: MediaRemoteState,
	pub expires_at: u64,
	pub existing_session: Option<MediaSessionId>,
}

#[derive(Clone, Copy)]
pub enum GroupDecline {
	Refused,
	Busy,
	Cancelled,
	Expired,
}

impl GroupDecline {
	/// What the product is told became of the offer.
	pub fn resolution(self) -> MediaIncomingResolution {
		match self {
			Self::Refused | Self::Busy => MediaIncomingResolution::Refused,
			Self::Cancelled => MediaIncomingResolution::Cancelled,
			Self::Expired => MediaIncomingResolution::Expired,
		}
	}
}

/// What the owner has to do next.
///
/// Not `Debug`, since actions carry private descriptions, candidates and
/// plaintext that must never enter diagnostics or public product events.
pub enum GroupAction {
	Send {
		recipient: VerifiedAdvertisement,
		payload: Zeroizing<Vec<u8>>,
	},
	Incoming(GroupIncoming),
	Resolved {
		incoming_id: MediaIncomingId,
		resolution: MediaIncomingResolution,
	},
	StartPeer {
		session_id: MediaSessionId,
		participant_id: MediaParticipantId,
		offerer: bool,
	},
	EndPeer {
		session_id: MediaSessionId,
		participant_id: MediaParticipantId,
		outcome: MediaCallOutcome,
	},
	EndUnusedAcceptedSession {
		session_id: MediaSessionId,
	},
	Description {
		session_id: MediaSessionId,
		participant_id: MediaParticipantId,
		description: MediaDescription,
	},
	IceCandidate {
		session_id: MediaSessionId,
		participant_id: MediaParticipantId,
		candidate: MediaIceCandidate,
	},
}

struct Session {
	id: MediaSessionId,
	group: GroupId,
	ended: bool,
	intent: MediaRemoteState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkKind {
	Outgoing,
	Incoming,
	Introduced,
}

struct Endpoint {
	advertisement: VerifiedAdvertisement,
	rejected: Option<Reason>,
}

struct Incoming {
	id: MediaIncomingId,
	published: bool,
	resolved: bool,
	new_session: bool,
}

struct Link {
	group: GroupId,
	id: LinkId,
	kind: LinkKind,
	session: Option<MediaSessionId>,
	participant: Option<MediaParticipantId>,
	// Retained even when advertisements and queued media are released. A wire
	// link ID is not reused while its invitation could still be accepted, even
	// with a newly encrypted packet or certificate.
	peer: EndpointKey,
	remote: Option<VerifiedAdvertisement>,
	endpoints: Vec<Endpoint>,
	expires_at: u64,
	incoming: Option<Incoming>,
	proposed: bool,
	local_accepted: bool,
	remote_accepted: bool,
	commit_seen: bool,
	started: bool,
	ended: bool,
	trickle_expiries: [u64; MAX_TRICKLED_CANDIDATES],
	buffered: Vec<Buffered>,
	buffered_bytes: usize,
	/// Descriptions the peer may not have, oldest first and one sent at a time:
	/// it needs an answer before the offer that follows. Counted in
	/// `buffered_bytes`, as the link holds no peer media once it started.
	unsent: VecDeque<Zeroizing<Vec<u8>>>,
	failed_sends: u32,
	/// When the oldest unsent description goes out. `None` while it is being
	/// sent.
	send_at: Option<u64>,
	/// Hashes of the last descriptions the peer sent.
	heard: VecDeque<blake2b_simd::Hash>,
}

impl Link {
	fn new(group: GroupId, id: LinkId, kind: LinkKind, peer: EndpointKey, expires_at: u64) -> Self {
		Self {
			group,
			id,
			kind,
			session: None,
			participant: None,
			peer,
			remote: None,
			endpoints: Vec::new(),
			expires_at,
			incoming: None,
			proposed: false,
			local_accepted: false,
			remote_accepted: false,
			commit_seen: false,
			started: false,
			ended: false,
			trickle_expiries: [0; MAX_TRICKLED_CANDIDATES],
			buffered: Vec::new(),
			buffered_bytes: 0,
			unsent: VecDeque::new(),
			failed_sends: 0,
			send_at: None,
			heard: VecDeque::new(),
		}
	}

	/// Whether `payload` is not a copy of a description heard before. A send
	/// that timed out may have arrived, and a peer connection that is handed the
	/// same answer twice fails.
	fn first_heard(&mut self, payload: &[u8]) -> bool {
		let hash = blake2b_simd::blake2b(payload);
		if self.heard.contains(&hash) {
			return false;
		}
		if self.heard.len() == REMEMBERED_DESCRIPTIONS {
			self.heard.pop_front();
		}
		self.heard.push_back(hash);
		true
	}

	/// Queues `wire` for every endpoint that may still answer this link.
	fn send(&self, wire: &Wire<'_>, actions: &mut Vec<GroupAction>) {
		if let Some(remote) = &self.remote {
			send(actions, remote, wire);
		}
		for endpoint in &self.endpoints {
			if endpoint.rejected.is_none() {
				send(actions, &endpoint.advertisement, wire);
			}
		}
	}
}

struct Proposal {
	group: GroupId,
	introduction: LinkId,
	sender: VerifiedAdvertisement,
	expires_at: u64,
	tracks: MediaRemoteState,
}

struct PendingIntroduction {
	group: GroupId,
	id: LinkId,
	source: VerifiedAdvertisement,
	expires_at: u64,
	advertisement: Zeroizing<Vec<u8>>,
}

struct Buffered {
	sender: EndpointKey,
	value: BufferedValue,
}

enum BufferedValue {
	Description(MediaDescription),
	Candidate(MediaIceCandidate),
}

impl BufferedValue {
	fn bytes(&self) -> usize {
		match self {
			Self::Description(value) => value.sdp.len(),
			Self::Candidate(value) => {
				value.candidate.len() + value.mid.as_ref().map_or(0, String::len)
			},
		}
	}

	fn action(
		&mut self,
		session_id: MediaSessionId,
		participant_id: MediaParticipantId,
	) -> GroupAction {
		match self {
			Self::Description(value) => GroupAction::Description {
				session_id,
				participant_id,
				description: MediaDescription {
					kind: value.kind,
					sdp: core::mem::take(&mut value.sdp),
				},
			},
			Self::Candidate(value) => GroupAction::IceCandidate {
				session_id,
				participant_id,
				candidate: MediaIceCandidate {
					candidate: core::mem::take(&mut value.candidate),
					mid: value.mid.take(),
					mline_index: value.mline_index,
				},
			},
		}
	}
}

impl Drop for BufferedValue {
	fn drop(&mut self) {
		match self {
			Self::Description(value) => value.sdp.zeroize(),
			Self::Candidate(value) => {
				value.candidate.zeroize();
				if let Some(mid) = &mut value.mid {
					mid.zeroize();
				}
			},
		}
	}
}

pub struct GroupEngine {
	local: VerifiedAdvertisement,
	sessions: Vec<Session>,
	links: Vec<Link>,
	proposals: Vec<Proposal>,
	introductions: Vec<PendingIntroduction>,
	participants_issued: usize,
	buffered_bytes: usize,
	buffered_messages: usize,
	renewal_pending: bool,
	signaling_ready: bool,
	// The transport supplies an effective monotonic UTC clock. Retaining the
	// high-water mark also prevents a caller's backward tick extending offers.
	now: u64,
}

impl GroupEngine {
	pub fn new(local: VerifiedAdvertisement) -> Self {
		Self {
			local,
			sessions: Vec::new(),
			links: Vec::new(),
			proposals: Vec::new(),
			introductions: Vec::new(),
			participants_issued: 0,
			buffered_bytes: 0,
			buffered_messages: 0,
			renewal_pending: false,
			signaling_ready: true,
			now: 0,
		}
	}

	pub fn update_advertisement(&mut self, local: VerifiedAdvertisement) {
		if self.local.same_endpoint(&local) &&
			local.advertisement().fields.issued_at > self.local.advertisement().fields.issued_at
		{
			self.local = local;
			self.renewal_pending = true;
		}
	}

	/// Notes whether messages can be sent now. Descriptions wait while not.
	pub fn set_signaling_ready(&mut self, ready: bool) {
		self.signaling_ready = ready;
	}

	pub fn create_session(&mut self, session: MediaSessionId) -> Result<(), HostMediaError> {
		if self.sessions.iter().any(|value| value.id == session) {
			return Err(HostMediaError::InvalidState);
		}
		if self.sessions.len() >= usize::from(SESSION_BUDGET) {
			return Err(exhausted(MediaResource::Sessions));
		}
		let group = GroupId(random_id().map_err(|_| HostMediaError::NotConnected)?);
		if self.sessions.iter().any(|value| value.group == group) ||
			self.links.iter().any(|value| value.group == group)
		{
			return Err(HostMediaError::NotConnected);
		}
		self.sessions
			.push(Session { id: session, group, ended: false, intent: off_remote() });
		Ok(())
	}

	pub fn invite(
		&mut self,
		session: MediaSessionId,
		participant: MediaParticipantId,
		peer: MediaPeer,
		endpoints: Vec<VerifiedAdvertisement>,
		tracks: &MediaLocalTracks,
		now: u64,
	) -> Result<Vec<GroupAction>, HostMediaError> {
		let now = now.max(self.now);
		let session_index = self.session_index(session)?;
		self.check_participant(participant)?;
		let local = &self.local.advertisement().fields;
		if peer.network.genesis_hash != local.network {
			return Err(HostMediaError::NetworkMismatch);
		}
		if peer.product_id != local.product_id {
			return Err(HostMediaError::ProductMismatch);
		}
		let MediaAccount::Sr25519(account) = peer.account;
		if endpoints.is_empty() {
			return Err(HostMediaError::NotConnected);
		}
		if endpoints.len() > MAX_ENDPOINTS {
			return Err(HostMediaError::InvalidPeer);
		}
		for (index, endpoint) in endpoints.iter().enumerate() {
			let fields = &endpoint.advertisement().fields;
			if !self.same_route(endpoint) ||
				fields.account != account ||
				key(endpoint) == key(&self.local) ||
				fields.expires_at <= now ||
				endpoints[..index].iter().any(|previous| key(previous) == key(endpoint))
			{
				return Err(HostMediaError::InvalidPeer);
			}
		}
		if self.links.iter().any(|link| {
			!link.ended &&
				link.session == Some(session) &&
				(link.peer.account == account ||
					link.endpoints
						.iter()
						.any(|endpoint| key(&endpoint.advertisement).account == account))
		}) {
			// The parent returns the existing participant before invoking us.
			return Err(HostMediaError::InvalidState);
		}
		let crossing: Vec<usize> = self
			.links
			.iter()
			.enumerate()
			.filter_map(|(index, link)| {
				(!link.ended &&
					link.kind == LinkKind::Incoming &&
					endpoints.iter().any(|endpoint| key(endpoint) == link.peer))
				.then_some(index)
			})
			.collect();
		if crossing.iter().any(|index| {
			self.links[*index].local_accepted || key(&self.local) > self.links[*index].peer
		}) {
			return Err(HostMediaError::InvalidState);
		}
		let id = LinkId(random_id().map_err(|_| HostMediaError::NotConnected)?);
		if self.links.iter().any(|link| link.id == id) {
			return Err(HostMediaError::NotConnected);
		}
		let expires_at = now.checked_add(INVITATION_SECONDS).ok_or(HostMediaError::InvalidState)?;
		let group = self.sessions[session_index].group;
		let intent = intent(tracks);
		let mut actions = Vec::new();
		// No mutation occurs before every fallible admission check has passed.
		self.now = now;
		for index in crossing {
			self.finish(
				index,
				MediaCallOutcome::Busy,
				MediaIncomingResolution::Refused,
				Some(Reason::Busy),
				&mut actions,
			);
		}
		for endpoint in &endpoints {
			send(
				&mut actions,
				endpoint,
				&Wire::Invite { group_id: group, link_id: id, expires_at, tracks: intent.clone() },
			);
		}
		self.sessions[session_index].intent = intent;
		self.participants_issued += 1;
		let peer = EndpointKey { account, endpoint_id: None };
		self.links.push(Link {
			session: Some(session),
			participant: Some(participant),
			endpoints: endpoints
				.into_iter()
				.map(|advertisement| Endpoint { advertisement, rejected: None })
				.collect(),
			proposed: true,
			local_accepted: true,
			..Link::new(group, id, LinkKind::Outgoing, peer, expires_at)
		});
		Ok(actions)
	}

	pub fn accept(
		&mut self,
		incoming: MediaIncomingId,
		session: MediaSessionId,
		participant: MediaParticipantId,
		tracks: &MediaLocalTracks,
		now: u64,
	) -> Result<Vec<GroupAction>, HostMediaError> {
		let now = now.max(self.now);
		let index = self
			.links
			.iter()
			.position(|link| link.incoming.as_ref().is_some_and(|value| value.id == incoming))
			.ok_or(HostMediaError::InvalidHandle)?;
		let link = &self.links[index];
		if link.ended || now >= link.expires_at {
			return Err(HostMediaError::IncomingExpired);
		}
		if link.local_accepted ||
			link.incoming.as_ref().is_none_or(|value| value.resolved || !value.published)
		{
			return Err(HostMediaError::IncomingConsumed);
		}
		self.check_participant(participant)?;
		let new_session = link.kind == LinkKind::Incoming;
		if new_session {
			if self
				.sessions
				.iter()
				.any(|value| value.id == session || (!value.ended && value.group == link.group))
			{
				return Err(HostMediaError::InvalidState);
			}
			if self.sessions.len() >= usize::from(SESSION_BUDGET) {
				return Err(exhausted(MediaResource::Sessions));
			}
		} else {
			if link.session != Some(session) {
				return Err(HostMediaError::InvalidHandle);
			}
			self.session_index(session)?;
			if self.links.iter().enumerate().any(|(other_index, other)| {
				other_index != index &&
					!other.ended && other.session == Some(session) &&
					other.peer == link.peer
			}) {
				return Err(HostMediaError::InvalidState);
			}
		}
		let intent = intent(tracks);
		let group = link.group;
		let id = link.id;
		let deadline = now.checked_add(ACCEPTANCE_SECONDS).ok_or(HostMediaError::InvalidState)?;
		// Sending failure is handled by the owner, not turned into an uncommitted
		// operation after the following atomic logical acceptance.
		self.now = now;
		if new_session {
			self.sessions.push(Session {
				id: session,
				group,
				ended: false,
				intent: intent.clone(),
			});
		} else if let Some(value) = self.sessions.iter_mut().find(|value| value.id == session) {
			value.intent = intent.clone();
		}
		self.participants_issued += 1;
		let link = &mut self.links[index];
		link.session = Some(session);
		link.participant = Some(participant);
		link.local_accepted = true;
		link.expires_at = link.expires_at.min(deadline);
		if let Some(value) = &mut link.incoming {
			value.new_session = new_session;
		}
		let mut actions = Vec::new();
		if let Some(remote) = &link.remote {
			send(
				&mut actions,
				remote,
				&Wire::Accept { group_id: group, link_id: id, tracks: intent },
			);
		}
		self.maybe_start(index, &mut actions);
		Ok(actions)
	}

	pub fn decline(&mut self, incoming: MediaIncomingId, reason: GroupDecline) -> Vec<GroupAction> {
		let mut actions = Vec::new();
		if let Some(index) = self
			.links
			.iter()
			.position(|link| link.incoming.as_ref().is_some_and(|value| value.id == incoming)) &&
			!self.links[index].started
		{
			let (wire, outcome) = match reason {
				GroupDecline::Refused => (Reason::Refused, MediaCallOutcome::Refused),
				GroupDecline::Busy => (Reason::Busy, MediaCallOutcome::Busy),
				GroupDecline::Cancelled => (Reason::Cancelled, MediaCallOutcome::LocalEnded),
				GroupDecline::Expired => (Reason::Unanswered, MediaCallOutcome::Unanswered),
			};
			self.finish(index, outcome, reason.resolution(), Some(wire), &mut actions);
		}
		actions
	}

	pub fn remove(
		&mut self,
		session: MediaSessionId,
		participant: MediaParticipantId,
	) -> Vec<GroupAction> {
		let mut actions = Vec::new();
		if let Some(index) = self
			.links
			.iter()
			.position(|link| link.session == Some(session) && link.participant == Some(participant))
		{
			self.hang_up(index, MediaCallOutcome::LocalEnded, &mut actions);
		}
		actions
	}

	pub fn end_session(&mut self, session: MediaSessionId) -> Vec<GroupAction> {
		let mut actions = Vec::new();
		let Some(value) =
			self.sessions.iter_mut().find(|value| value.id == session && !value.ended)
		else {
			return actions;
		};
		value.ended = true;
		let group = value.group;
		self.proposals.retain(|proposal| proposal.group != group);
		self.introductions.retain(|pending| pending.group != group);
		for index in 0..self.links.len() {
			if self.links[index].session == Some(session) {
				self.hang_up(index, MediaCallOutcome::LocalEnded, &mut actions);
			}
		}
		actions
	}

	pub fn receive(&mut self, message: AuthenticatedMediaMessage, now: u64) -> Vec<GroupAction> {
		self.now = self.now.max(now);
		let now = self.now;
		let mut actions = self.tick(now);
		if message.expires_at <= now ||
			!self.same_route(&message.sender) ||
			key(&message.sender) == key(&self.local)
		{
			return actions;
		}
		let Some(wire) = decode_wire(&message.plaintext) else {
			return actions;
		};
		match wire {
			Wire::Invite { group_id, link_id, expires_at, tracks } => {
				self.receive_invite(
					message.sender,
					group_id,
					link_id,
					expires_at,
					tracks,
					&mut actions,
				);
			},
			Wire::Introduce { group_id, introduction_id, expires_at, peer_advertisement } => {
				self.receive_introduction(
					message.sender,
					group_id,
					introduction_id,
					expires_at,
					peer_advertisement,
					&mut actions,
				);
			},
			Wire::Propose { group_id, introduction_id, expires_at, tracks } => {
				self.receive_proposal(
					message.sender,
					group_id,
					introduction_id,
					expires_at,
					tracks,
					&mut actions,
				);
			},
			Wire::Accept { group_id, link_id, tracks: _ } => {
				if let Some(index) = self.route(&message.sender, group_id, link_id) {
					self.receive_accept(index, message.sender, &mut actions);
				}
			},
			Wire::Commit { group_id, link_id } => {
				if let Some(index) = self.route(&message.sender, group_id, link_id) {
					let link = &mut self.links[index];
					if link.local_accepted &&
						(link.kind == LinkKind::Incoming ||
							(link.kind == LinkKind::Introduced &&
								key(&self.local) > link.peer))
					{
						link.commit_seen = true;
						self.maybe_start(index, &mut actions);
					}
				}
			},
			Wire::Refresh { group_id, link_id } => {
				// Certificate-only refresh is not a handshake, a new consent,
				// or a timer extension. Unaccepted/terminal links ignore it.
				if self.links.iter().any(|link| {
					!link.ended &&
						link.started && link.group == group_id &&
						link.id == link_id && link.peer == key(&message.sender)
				}) {
					let _ = self.route(&message.sender, group_id, link_id);
				}
			},
			Wire::Resolve { group_id, link_id, reason } => {
				if let Some(index) = self.route(&message.sender, group_id, link_id) {
					self.receive_resolve(index, &message.sender, reason, &mut actions);
				} else {
					self.remember_early_end(&message.sender, group_id, link_id);
				}
			},
			Wire::Leave { group_id, link_id } => {
				if let Some(index) = self.route(&message.sender, group_id, link_id) {
					if self.links[index].kind == LinkKind::Outgoing && !self.links[index].started {
						self.receive_resolve(
							index,
							&message.sender,
							Reason::Cancelled,
							&mut actions,
						);
					} else {
						self.finish(
							index,
							MediaCallOutcome::RemoteEnded,
							MediaIncomingResolution::Cancelled,
							None,
							&mut actions,
						);
					}
				} else {
					self.remember_early_end(&message.sender, group_id, link_id);
				}
			},
			Wire::Description { group_id, link_id, description } => {
				if let Some(index) = self.route(&message.sender, group_id, link_id) &&
					self.links[index].local_accepted &&
					self.links[index].first_heard(&message.plaintext)
				{
					self.receive_media(
						index,
						key(&message.sender),
						BufferedValue::Description(MediaDescription {
							kind: description.kind,
							sdp: description.sdp.to_owned(),
						}),
						&mut actions,
					);
				}
			},
			Wire::IceCandidate { group_id, link_id, candidate } => {
				if let Some(index) = self.route(&message.sender, group_id, link_id) &&
					self.links[index].local_accepted
				{
					self.receive_media(
						index,
						key(&message.sender),
						BufferedValue::Candidate(MediaIceCandidate {
							candidate: candidate.candidate.to_owned(),
							mid: candidate.mid.map(str::to_owned),
							mline_index: candidate.mline_index,
						}),
						&mut actions,
					);
				}
			},
		}
		actions
	}

	pub fn local_description(
		&mut self,
		session: MediaSessionId,
		participant: MediaParticipantId,
		mut description: MediaDescription,
	) -> Vec<GroupAction> {
		let mut actions = Vec::new();
		if description.sdp.len() <= MAX_DESCRIPTION &&
			let Some(index) = self.started_link(session, participant)
		{
			let link = &self.links[index];
			let payload = encode_wire(&Wire::Description {
				group_id: link.group,
				link_id: link.id,
				description: DescriptionWire { kind: description.kind, sdp: &description.sdp },
			});
			if self.reserve_media(index, payload.len()) {
				let link = &mut self.links[index];
				link.unsent.push_back(payload);
				if link.unsent.len() == 1 {
					link.send_at = Some(self.now);
				}
				self.send_due_descriptions(&mut actions);
			} else {
				self.hang_up(index, MediaCallOutcome::HostFailed, &mut actions);
			}
		}
		description.sdp.zeroize();
		actions
	}

	fn send_due_descriptions(&mut self, actions: &mut Vec<GroupAction>) {
		if !self.signaling_ready {
			return;
		}
		for link in &mut self.links {
			if link.send_at.is_some_and(|send_at| send_at <= self.now) &&
				let (Some(remote), Some(payload)) = (&link.remote, link.unsent.front())
			{
				let (recipient, payload) = (remote.clone(), payload.clone());
				actions.push(GroupAction::Send { recipient, payload });
				link.send_at = None;
			}
		}
	}

	/// Takes in how sending the description `payload` went. One that failed goes
	/// out again later, and those behind it wait for it.
	pub fn description_sent(
		&mut self,
		payload: &[u8],
		sent: Result<(), MediaSignalingError>,
	) -> Vec<GroupAction> {
		let mut actions = Vec::new();
		let Some((group, id)) = decode_wire(payload).map(|wire| wire.ids()) else {
			return actions;
		};
		let Some(link) = self
			.links
			.iter_mut()
			.find(|link| !link.ended && link.group == group && link.id == id)
		else {
			return actions;
		};
		if let Err(error) = sent {
			// Neither an outage nor a wait for a certificate says that the store
			// refuses the description.
			let waits = error == MediaSignalingError::CertificateExpired;
			if self.signaling_ready && !waits {
				link.failed_sends += 1;
			}
			if link.failed_sends < DESCRIPTION_ATTEMPTS {
				let pause = if waits {
					CERTIFICATE_PAUSE
				} else {
					1 << link.failed_sends.saturating_sub(1)
				};
				link.send_at = Some(self.now.saturating_add(pause));
				return actions;
			}
		}
		if let Some(settled) = link.unsent.pop_front() {
			link.buffered_bytes -= settled.len();
			self.buffered_bytes -= settled.len();
			self.buffered_messages -= 1;
		}
		link.failed_sends = 0;
		link.send_at = Some(self.now);
		self.send_due_descriptions(&mut actions);
		actions
	}

	pub fn local_candidate(
		&mut self,
		session: MediaSessionId,
		participant: MediaParticipantId,
		mut candidate: MediaIceCandidate,
		now: u64,
	) -> Vec<GroupAction> {
		let mut actions = Vec::new();
		self.now = self.now.max(now);
		let now = self.now;
		// RFC 5245 candidate grammar fixes "typ" and its value after the first
		// six fields; do not mistake an extension value for the candidate type.
		let mut fields = candidate.candidate.split_ascii_whitespace().skip(6);
		let relay = fields.next() == Some("typ") && fields.next() == Some("relay");
		if candidate.candidate.len() <= MAX_CANDIDATE &&
			candidate.mid.as_ref().is_none_or(|mid| mid.len() <= MAX_MID) &&
			let Some(link) =
				self.started_link(session, participant).map(|index| &mut self.links[index]) &&
			let Some(slot) = link
				.trickle_expiries
				.iter_mut()
				.skip(if relay { 0 } else { RESERVED_RELAY_CANDIDATES })
				.find(|expires_at| **expires_at <= now) &&
			let Some(remote) = &link.remote
		{
			send(
				&mut actions,
				remote,
				&Wire::IceCandidate {
					group_id: link.group,
					link_id: link.id,
					candidate: CandidateWire {
						candidate: &candidate.candidate,
						mid: candidate.mid.as_deref(),
						mline_index: candidate.mline_index,
					},
				},
			);
			*slot = now.saturating_add(MAX_PACKET_LIFETIME);
		}
		candidate.candidate.zeroize();
		if let Some(mid) = &mut candidate.mid {
			mid.zeroize();
		}
		actions
	}

	/// Fence queued IO after removal, cancellation, or winner selection. Cleanup
	/// remains deliverable after the corresponding live link became a tombstone.
	pub fn send_current(&self, recipient: &VerifiedAdvertisement, payload: &[u8]) -> bool {
		if !self.same_route(recipient) {
			return false;
		}
		let Some(wire) = decode_wire(payload) else {
			return false;
		};
		match &wire {
			Wire::Leave { .. } | Wire::Resolve { .. } => return true,
			Wire::Introduce { group_id, expires_at, peer_advertisement, .. } => {
				if *expires_at <= self.now {
					return false;
				}
				let Some(introduced) =
					introduced_advertisement(peer_advertisement, &self.local, self.now)
				else {
					return false;
				};
				let member = |endpoint: &VerifiedAdvertisement| {
					self.links.iter().any(|link| {
						!link.ended &&
							link.started && link.group == *group_id &&
							link.remote
								.as_ref()
								.is_some_and(|remote| remote.same_endpoint(endpoint))
					})
				};
				return key(recipient) != key(&introduced) &&
					member(recipient) &&
					member(&introduced);
			},
			_ => {},
		}
		let (group, id) = wire.ids();
		let Some(link) = self
			.links
			.iter()
			.find(|link| !link.ended && link.group == group && link.id == id)
		else {
			return false;
		};
		if !link.started && link.expires_at <= self.now {
			return false;
		}
		let matches = if link.kind == LinkKind::Outgoing && link.remote.is_none() {
			link.endpoints.iter().any(|endpoint| {
				endpoint.rejected.is_none() && endpoint.advertisement.same_endpoint(recipient)
			})
		} else {
			link.remote.as_ref().is_some_and(|remote| remote.same_endpoint(recipient))
		};
		if !matches {
			return false;
		}
		match wire {
			Wire::Invite { .. } => {
				link.kind == LinkKind::Outgoing && !link.started && link.remote.is_none()
			},
			Wire::Propose { .. } => link.kind == LinkKind::Introduced,
			Wire::Accept { .. } => link.kind != LinkKind::Outgoing && link.local_accepted,
			Wire::Commit { .. } => {
				link.started &&
					(link.kind == LinkKind::Outgoing ||
						(link.kind == LinkKind::Introduced && key(&self.local) < link.peer))
			},
			Wire::Description { .. } | Wire::IceCandidate { .. } | Wire::Refresh { .. } => {
				link.started
			},
			Wire::Introduce { .. } | Wire::Leave { .. } | Wire::Resolve { .. } => false,
		}
	}

	/// Transport failure is scoped to the actual outbound link, not the peer's
	/// other sessions or an introduced edge owned by two different endpoints.
	pub fn send_failed(
		&mut self,
		recipient: &VerifiedAdvertisement,
		payload: &[u8],
	) -> Vec<GroupAction> {
		let mut actions = Vec::new();
		let Some(wire) = decode_wire(payload) else {
			return actions;
		};
		if matches!(
			wire,
			Wire::Introduce { .. } |
				Wire::Refresh { .. } |
				Wire::Leave { .. } |
				Wire::Resolve { .. }
		) || !self.send_current(recipient, payload)
		{
			return actions;
		}
		let (group, id) = wire.ids();
		let Some(index) = self
			.links
			.iter()
			.position(|link| !link.ended && link.group == group && link.id == id)
		else {
			return actions;
		};
		if matches!(wire, Wire::Invite { .. }) {
			let link = &mut self.links[index];
			if let Some(endpoint) = link
				.endpoints
				.iter_mut()
				.find(|endpoint| endpoint.advertisement.same_endpoint(recipient))
			{
				// Reuse terminal endpoint accounting without manufacturing a
				// wire response or consuming a new incoming/resource quota.
				endpoint.rejected = Some(Reason::Cancelled);
			}
			if link.endpoints.iter().any(|endpoint| endpoint.rejected.is_none()) {
				return actions;
			}
		} else {
			self.leave(index, &mut actions);
		}
		self.finish(
			index,
			MediaCallOutcome::ConnectivityLost,
			MediaIncomingResolution::Cancelled,
			None,
			&mut actions,
		);
		actions
	}

	/// A failed handshake send is ambiguous: a submit that timed out or lost its
	/// transport may still have reached the store, and the peer may answer it.
	/// Invite, Accept and Commit are idempotent at the receiver (known-link,
	/// winner and started checks), so they are retried while this link would
	/// still send them instead of ending a link the peer may already be using.
	pub fn retries_send(&self, recipient: &VerifiedAdvertisement, payload: &[u8]) -> bool {
		matches!(
			decode_wire(payload),
			Some(Wire::Invite { .. } | Wire::Accept { .. } | Wire::Commit { .. })
		) && self.send_current(recipient, payload)
	}

	pub fn tick(&mut self, now: u64) -> Vec<GroupAction> {
		self.now = self.now.max(now);
		let mut actions = Vec::new();
		self.proposals.retain(|proposal| proposal.expires_at > self.now);
		self.introductions.retain(|pending| pending.expires_at > self.now);
		for index in 0..self.links.len() {
			let link = &self.links[index];
			if !link.ended && !link.started && link.expires_at <= self.now {
				self.finish(
					index,
					MediaCallOutcome::Unanswered,
					MediaIncomingResolution::Expired,
					Some(Reason::Unanswered),
					&mut actions,
				);
			}
		}
		self.send_due_descriptions(&mut actions);
		if self.renewal_pending {
			self.renewal_pending = false;
			for link in &self.links {
				if !link.ended &&
					link.started && let Some(remote) = &link.remote
				{
					send(
						&mut actions,
						remote,
						&Wire::Refresh { group_id: link.group, link_id: link.id },
					);
				}
			}
		}
		actions
	}

	fn session_index(&self, session: MediaSessionId) -> Result<usize, HostMediaError> {
		let index = self
			.sessions
			.iter()
			.position(|value| value.id == session)
			.ok_or(HostMediaError::InvalidHandle)?;
		if self.sessions[index].ended {
			return Err(HostMediaError::SessionEnded);
		}
		Ok(index)
	}

	fn check_participant(&self, participant: MediaParticipantId) -> Result<(), HostMediaError> {
		if self.links.iter().any(|link| link.participant == Some(participant)) {
			return Err(HostMediaError::InvalidState);
		}
		if self.participants_issued >= usize::from(PARTICIPANT_BUDGET) {
			return Err(exhausted(MediaResource::Participants));
		}
		Ok(())
	}

	fn same_route(&self, remote: &VerifiedAdvertisement) -> bool {
		let local = &self.local.advertisement().fields;
		let remote = &remote.advertisement().fields;
		local.network == remote.network && local.product_id == remote.product_id
	}

	fn pending(&self) -> usize {
		self.links
			.iter()
			.filter(|link| {
				!link.ended && link.incoming.as_ref().is_some_and(|incoming| !incoming.resolved)
			})
			.count()
	}

	fn incoming_id(&mut self) -> Option<MediaIncomingId> {
		if self.pending() >= usize::from(INCOMING_LIMIT) || !self.has_incoming_room() {
			return None;
		}
		let id = MediaIncomingId(random_id().ok()?);
		(!self
			.links
			.iter()
			.any(|link| link.incoming.as_ref().is_some_and(|incoming| incoming.id == id)))
		.then_some(id)
	}

	/// Whether one more offer can be remembered, forgetting the oldest finished
	/// one when full. One whose invitation could still be accepted stays, so a
	/// repeated invitation never rings twice.
	fn has_incoming_room(&mut self) -> bool {
		if self.links.iter().filter(|link| link.kind != LinkKind::Outgoing).count() <
			usize::from(INCOMING_BUDGET)
		{
			return true;
		}
		let Some(oldest) = self.links.iter().position(|link| {
			link.ended &&
				link.kind == LinkKind::Incoming &&
				link.session.is_none() &&
				link.expires_at.saturating_add(CLOCK_SKEW) <= self.now
		}) else {
			return false;
		};
		self.links.remove(oldest);
		true
	}

	fn route(
		&mut self,
		sender: &VerifiedAdvertisement,
		group: GroupId,
		id: LinkId,
	) -> Option<usize> {
		let sender_key = key(sender);
		let index = self.links.iter().position(|link| {
			!link.ended &&
				link.group == group &&
				link.id == id &&
				(if link.kind == LinkKind::Outgoing && link.remote.is_none() {
					link.endpoints.iter().any(|endpoint| {
						endpoint.rejected.is_none() && endpoint.advertisement.same_endpoint(sender)
					})
				} else {
					link.peer == sender_key &&
						link.remote.as_ref().is_some_and(|remote| remote.same_endpoint(sender))
				})
		})?;
		let link = &mut self.links[index];
		refresh(&mut link.remote, sender);
		for endpoint in &mut link.endpoints {
			if endpoint.advertisement.same_endpoint(sender) &&
				sender.advertisement().fields.issued_at >
					endpoint.advertisement.advertisement().fields.issued_at
			{
				endpoint.advertisement = sender.clone();
			}
		}
		Some(index)
	}

	fn started_link(
		&self,
		session: MediaSessionId,
		participant: MediaParticipantId,
	) -> Option<usize> {
		self.links.iter().position(|link| {
			!link.ended &&
				link.started && link.session == Some(session) &&
				link.participant == Some(participant)
		})
	}

	fn known_link(&self, group: GroupId, id: LinkId) -> bool {
		self.links.iter().any(|link| link.group == group && link.id == id)
	}

	fn receive_invite(
		&mut self,
		sender: VerifiedAdvertisement,
		group: GroupId,
		id: LinkId,
		expires_at: u64,
		tracks: MediaRemoteState,
		actions: &mut Vec<GroupAction>,
	) {
		let Some(expires_at) = accepted_expiry(expires_at, self.now) else {
			return;
		};
		if self.known_link(group, id) {
			return;
		}
		let Some(incoming_id) = self.incoming_id() else {
			return;
		};
		// Ordinary invitations never merge an existing local group/session.
		let duplicate_group =
			self.sessions.iter().any(|session| !session.ended && session.group == group);
		let crossing: Vec<usize> = self
			.links
			.iter()
			.enumerate()
			.filter_map(|(index, link)| {
				(!link.ended &&
					!link.started && link.kind == LinkKind::Outgoing &&
					link.endpoints
						.iter()
						.any(|endpoint| endpoint.advertisement.same_endpoint(&sender)))
				.then_some(index)
			})
			.collect();
		let keep_outgoing = !crossing.is_empty() && key(&self.local) < key(&sender);
		let duplicate_peer = self.links.iter().any(|link| {
			!link.ended &&
				link.group == group &&
				link.peer == key(&sender) &&
				link.kind == LinkKind::Incoming
		});
		let reject = duplicate_group || keep_outgoing || duplicate_peer;
		if !reject {
			for index in crossing {
				self.hang_up(index, MediaCallOutcome::Busy, actions);
			}
		}
		let peer = peer(&sender);
		let index = self.links.len();
		let link = Link::new(group, id, LinkKind::Incoming, key(&sender), expires_at);
		self.links.push(Link {
			remote: Some(sender),
			incoming: Some(Incoming {
				id: incoming_id,
				published: !reject,
				resolved: false,
				new_session: false,
			}),
			proposed: true,
			remote_accepted: true,
			..link
		});
		if reject {
			self.finish(
				index,
				MediaCallOutcome::Busy,
				MediaIncomingResolution::Refused,
				Some(Reason::Busy),
				actions,
			);
		} else {
			actions.push(GroupAction::Incoming(GroupIncoming {
				incoming_id,
				peer,
				requested: tracks,
				expires_at,
				existing_session: None,
			}));
		}
	}

	fn receive_introduction(
		&mut self,
		sender: VerifiedAdvertisement,
		group: GroupId,
		id: LinkId,
		expires_at: u64,
		advertisement: &[u8],
		actions: &mut Vec<GroupAction>,
	) {
		let Some(expires_at) = accepted_expiry(expires_at, self.now) else {
			return;
		};
		if self.known_link(group, id) {
			return;
		}
		let Some(source) = self.links.iter().find(|link| {
			!link.ended &&
				link.local_accepted &&
				link.group == group &&
				link.remote.as_ref().is_some_and(|remote| remote.same_endpoint(&sender))
		}) else {
			return;
		};
		if !source.started {
			// Commit and Introduce can cross in transport. Retain only bytes
			// from a locally accepted exact endpoint; the introduction is not
			// authorized or exposed until that source's winning handshake.
			if self.introductions.len() < usize::from(INCOMING_LIMIT) &&
				!self.introductions.iter().any(|pending| {
					pending.group == group &&
						pending.id == id && key(&pending.source) == key(&sender)
				}) {
				self.introductions.push(PendingIntroduction {
					group,
					id,
					source: sender,
					expires_at,
					advertisement: Zeroizing::new(advertisement.to_vec()),
				});
			}
			return;
		}
		let Some(session) = source.session else {
			return;
		};
		let Ok(session_index) = self.session_index(session) else {
			return;
		};
		let Some(remote) = introduced_advertisement(advertisement, &self.local, self.now) else {
			return;
		};
		if key(&remote) == key(&self.local) || key(&remote) == key(&sender) {
			return;
		}
		// Several accepted members can introduce the same edge concurrently.
		// The lower endpoint chooses its first certified introduction. The
		// higher endpoint retains bounded alternatives until the lower's
		// matching Propose selects one; independent arrival order cannot split
		// the endpoints between two different link IDs.
		if self.links.iter().any(|link| {
			!link.ended &&
				link.session == Some(session) &&
				link.peer == key(&remote) &&
				(key(&self.local) < key(&remote) ||
					link.kind != LinkKind::Introduced ||
					link.proposed || link.local_accepted ||
					link.started)
		}) {
			return;
		}
		let Some(incoming_id) = self.incoming_id() else {
			return;
		};
		let intent = self.sessions[session_index].intent.clone();
		let index = self.links.len();
		// Reserve the incoming tombstone on introduction admission, before an
		// out-of-order proposal can create effects. No public offer exists yet.
		let link = Link::new(group, id, LinkKind::Introduced, key(&remote), expires_at);
		self.links.push(Link {
			session: Some(session),
			remote: Some(remote),
			incoming: Some(Incoming {
				id: incoming_id,
				published: false,
				resolved: false,
				new_session: false,
			}),
			..link
		});
		if let Some(remote) = &self.links[index].remote {
			send(
				actions,
				remote,
				&Wire::Propose { group_id: group, introduction_id: id, expires_at, tracks: intent },
			);
		}
		if let Some(position) = self.proposals.iter().position(|proposal| {
			proposal.group == group &&
				proposal.introduction == id &&
				key(&proposal.sender) == self.links[index].peer
		}) {
			let proposal = self.proposals.swap_remove(position);
			self.publish_proposal(
				index,
				proposal.sender,
				proposal.expires_at,
				proposal.tracks,
				actions,
			);
		}
	}

	fn receive_proposal(
		&mut self,
		sender: VerifiedAdvertisement,
		group: GroupId,
		id: LinkId,
		expires_at: u64,
		tracks: MediaRemoteState,
		actions: &mut Vec<GroupAction>,
	) {
		let Some(expires_at) = accepted_expiry(expires_at, self.now) else {
			return;
		};
		if let Some(index) = self.route(&sender, group, id) {
			self.publish_proposal(index, sender, expires_at, tracks, actions);
			return;
		}
		if self.known_link(group, id) ||
			!self.sessions.iter().any(|session| !session.ended && session.group == group)
		{
			return;
		}
		// Knowing a group ID is not an introduction. This cache has no incoming
		// ID, peer authorization, backend work, or response carrying group data.
		if self.proposals.iter().any(|proposal| {
			proposal.group == group &&
				proposal.introduction == id &&
				key(&proposal.sender) == key(&sender)
		}) {
			return;
		}
		if self.proposals.len() >= MAX_PROPOSALS {
			return;
		}
		self.proposals
			.push(Proposal { group, introduction: id, sender, expires_at, tracks });
	}

	fn publish_proposal(
		&mut self,
		index: usize,
		sender: VerifiedAdvertisement,
		expires_at: u64,
		tracks: MediaRemoteState,
		actions: &mut Vec<GroupAction>,
	) {
		let link = &mut self.links[index];
		if link.ended ||
			link.kind != LinkKind::Introduced ||
			link.proposed ||
			!link.remote.as_ref().is_some_and(|remote| remote.same_endpoint(&sender))
		{
			return;
		}
		link.proposed = true;
		link.expires_at = link.expires_at.min(expires_at);
		refresh(&mut link.remote, &sender);
		let Some(incoming) = &mut link.incoming else {
			return;
		};
		incoming.published = true;
		if let Some(remote) = &link.remote {
			actions.push(GroupAction::Incoming(GroupIncoming {
				incoming_id: incoming.id,
				peer: peer(remote),
				requested: tracks,
				expires_at: link.expires_at,
				existing_session: link.session,
			}));
		}
		let group = link.group;
		let selected_peer = link.peer;
		for other in 0..self.links.len() {
			if other != index &&
				self.links[other].group == group &&
				self.links[other].peer == selected_peer &&
				self.links[other].kind == LinkKind::Introduced &&
				!self.links[other].proposed
			{
				self.finish(
					other,
					MediaCallOutcome::Busy,
					MediaIncomingResolution::Cancelled,
					None,
					actions,
				);
			}
		}
	}

	fn receive_accept(
		&mut self,
		index: usize,
		sender: VerifiedAdvertisement,
		actions: &mut Vec<GroupAction>,
	) {
		let link = &mut self.links[index];
		if link.started || link.remote_accepted && link.kind != LinkKind::Outgoing {
			return;
		}
		if link.kind == LinkKind::Outgoing {
			if link.remote.is_some() {
				return;
			}
			// This serialized assignment is the first-endpoint winning commit.
			link.peer = key(&sender);
			link.remote = Some(sender);
			link.remote_accepted = true;
			for endpoint in &link.endpoints {
				if key(&endpoint.advertisement) != link.peer {
					send(
						actions,
						&endpoint.advertisement,
						&Wire::Resolve {
							group_id: link.group,
							link_id: link.id,
							reason: Reason::Cancelled,
						},
					);
				}
			}
			link.endpoints.clear();
		} else if link.kind == LinkKind::Introduced {
			link.remote_accepted = true;
			refresh(&mut link.remote, &sender);
		} else {
			return;
		}
		self.maybe_start(index, actions);
	}

	fn maybe_start(&mut self, index: usize, actions: &mut Vec<GroupAction>) {
		let link = &self.links[index];
		if link.ended || link.started || !link.local_accepted || !link.remote_accepted {
			return;
		}
		let coordinator = link.kind == LinkKind::Outgoing ||
			(link.kind == LinkKind::Introduced && key(&self.local) < link.peer);
		if !coordinator && !link.commit_seen {
			return;
		}
		let (Some(session), Some(participant), Some(remote)) =
			(link.session, link.participant, link.remote.as_ref())
		else {
			return;
		};
		let group = link.group;
		// Generate all introductions before changing handshake state. Entropy
		// failure terminates the accepted identity rather than using predictable
		// IDs or claiming that a partial mesh was successfully established.
		let mut introductions = Vec::new();
		for other in &self.links {
			if other.ended ||
				!other.started ||
				other.session != Some(session) ||
				other.peer == link.peer
			{
				continue;
			}
			let Some(advertisement) = &other.remote else {
				continue;
			};
			let Ok(id) = random_id() else {
				self.hang_up(index, MediaCallOutcome::HostFailed, actions);
				return;
			};
			introductions.push((LinkId(id), advertisement.clone()));
		}
		let remote = remote.clone();
		let link = &mut self.links[index];
		if coordinator {
			send(actions, &remote, &Wire::Commit { group_id: group, link_id: link.id });
		}
		link.started = true;
		if let Some(incoming) = &mut link.incoming &&
			incoming.published &&
			!incoming.resolved
		{
			incoming.resolved = true;
			actions.push(GroupAction::Resolved {
				incoming_id: incoming.id,
				resolution: MediaIncomingResolution::Accepted,
			});
		}
		actions.push(GroupAction::StartPeer {
			session_id: session,
			participant_id: participant,
			offerer: coordinator,
		});
		self.buffered_bytes -= link.buffered_bytes;
		self.buffered_messages -= link.buffered.len();
		link.buffered_bytes = 0;
		for mut buffered in link.buffered.drain(..) {
			if buffered.sender == link.peer {
				actions.push(buffered.value.action(session, participant));
			}
		}
		let expires_at = self.now.saturating_add(INVITATION_SECONDS);
		let remote_bytes = Zeroizing::new(remote.advertisement().encode());
		for (id, other) in introductions {
			let other_bytes = Zeroizing::new(other.advertisement().encode());
			send(
				actions,
				&remote,
				&Wire::Introduce {
					group_id: group,
					introduction_id: id,
					expires_at,
					peer_advertisement: &other_bytes,
				},
			);
			send(
				actions,
				&other,
				&Wire::Introduce {
					group_id: group,
					introduction_id: id,
					expires_at,
					peer_advertisement: &remote_bytes,
				},
			);
		}
		while let Some(position) = self
			.introductions
			.iter()
			.position(|pending| pending.group == group && pending.source.same_endpoint(&remote))
		{
			let pending = self.introductions.swap_remove(position);
			self.receive_introduction(
				pending.source,
				pending.group,
				pending.id,
				pending.expires_at,
				&pending.advertisement,
				actions,
			);
		}
	}

	fn receive_resolve(
		&mut self,
		index: usize,
		sender: &VerifiedAdvertisement,
		reason: Reason,
		actions: &mut Vec<GroupAction>,
	) {
		let link = &mut self.links[index];
		if link.started {
			return;
		}
		if link.kind == LinkKind::Outgoing {
			let Some(endpoint) = link
				.endpoints
				.iter_mut()
				.find(|endpoint| endpoint.advertisement.same_endpoint(sender))
			else {
				return;
			};
			endpoint.rejected = Some(reason);
			if link.endpoints.iter().any(|endpoint| endpoint.rejected.is_none()) {
				return;
			}
			let outcome = [Reason::Refused, Reason::Busy, Reason::Unanswered]
				.into_iter()
				.find(|reason| {
					link.endpoints.iter().any(|endpoint| endpoint.rejected == Some(*reason))
				})
				.unwrap_or(Reason::Cancelled)
				.outcome();
			self.finish(index, outcome, MediaIncomingResolution::Cancelled, None, actions);
		} else {
			let resolution = match reason {
				Reason::Cancelled if link.kind == LinkKind::Incoming => {
					MediaIncomingResolution::AnsweredElsewhere
				},
				Reason::Unanswered => MediaIncomingResolution::Expired,
				Reason::Refused | Reason::Busy => MediaIncomingResolution::Refused,
				Reason::Cancelled => MediaIncomingResolution::Cancelled,
			};
			self.finish(index, reason.outcome(), resolution, None, actions);
		}
	}

	fn receive_media(
		&mut self,
		index: usize,
		sender: EndpointKey,
		mut value: BufferedValue,
		actions: &mut Vec<GroupAction>,
	) {
		let link = &mut self.links[index];
		if link.started {
			if sender == link.peer &&
				let (Some(session), Some(participant)) = (link.session, link.participant)
			{
				actions.push(value.action(session, participant));
			}
			return;
		}
		if !self.reserve_media(index, value.bytes()) {
			self.hang_up(index, MediaCallOutcome::HostFailed, actions);
			return;
		}
		self.links[index].buffered.push(Buffered { sender, value });
	}

	/// Counts one more message of `bytes` that the link holds, if it may.
	fn reserve_media(&mut self, index: usize, bytes: usize) -> bool {
		let link = &mut self.links[index];
		if link.buffered.len() + link.unsent.len() >= MEDIA_PEER_MESSAGE_LIMIT ||
			self.buffered_messages >= MEDIA_MESSAGE_LIMIT ||
			link.buffered_bytes + bytes > MAX_PEER_BYTES ||
			self.buffered_bytes + bytes > MAX_BYTES
		{
			return false;
		}
		link.buffered_bytes += bytes;
		self.buffered_bytes += bytes;
		self.buffered_messages += 1;
		true
	}

	fn leave(&self, index: usize, actions: &mut Vec<GroupAction>) {
		let link = &self.links[index];
		if link.ended {
			return;
		}
		link.send(&Wire::Leave { group_id: link.group, link_id: link.id }, actions);
	}

	/// Tells the peer the link is over, then ends it here as `outcome`.
	fn hang_up(&mut self, index: usize, outcome: MediaCallOutcome, actions: &mut Vec<GroupAction>) {
		self.leave(index, actions);
		self.finish(index, outcome, MediaIncomingResolution::Cancelled, None, actions);
	}

	fn finish(
		&mut self,
		index: usize,
		outcome: MediaCallOutcome,
		resolution: MediaIncomingResolution,
		reason: Option<Reason>,
		actions: &mut Vec<GroupAction>,
	) {
		let link = &mut self.links[index];
		if link.ended {
			return;
		}
		if let Some(reason) = reason {
			link.send(&Wire::Resolve { group_id: link.group, link_id: link.id, reason }, actions);
		}
		link.ended = true;
		if let Some(incoming) = &mut link.incoming &&
			incoming.published &&
			!incoming.resolved
		{
			incoming.resolved = true;
			actions.push(GroupAction::Resolved { incoming_id: incoming.id, resolution });
		}
		if let (Some(session_id), Some(participant_id)) = (link.session, link.participant) {
			actions.push(GroupAction::EndPeer { session_id, participant_id, outcome });
			if !link.started &&
				resolution == MediaIncomingResolution::AnsweredElsewhere &&
				link.incoming.as_ref().is_some_and(|incoming| incoming.new_session)
			{
				actions.push(GroupAction::EndUnusedAcceptedSession { session_id });
			}
		}
		self.buffered_bytes -= link.buffered_bytes;
		self.buffered_messages -= link.buffered.len() + link.unsent.len();
		link.buffered_bytes = 0;
		link.buffered = Vec::new();
		link.unsent = VecDeque::new();
		link.remote = None;
		link.endpoints = Vec::new();
		self.proposals
			.retain(|proposal| proposal.group != link.group || proposal.introduction != link.id);
		self.introductions
			.retain(|pending| pending.group != link.group || key(&pending.source) != link.peer);
	}

	fn remember_early_end(&mut self, sender: &VerifiedAdvertisement, group: GroupId, id: LinkId) {
		// A cancellation can overtake its invitation/introduction. Reserve a
		// quota-counted tombstone, never a live peer or public offer.
		// Existing links (including other endpoints' links) cannot be overwritten.
		if self.known_link(group, id) || !self.has_incoming_room() {
			return;
		}
		let expires_at = self.now.saturating_add(INVITATION_SECONDS);
		self.links.push(Link {
			ended: true,
			..Link::new(group, id, LinkKind::Incoming, key(sender), expires_at)
		});
	}
}

fn key(advertisement: &VerifiedAdvertisement) -> EndpointKey {
	let fields = &advertisement.advertisement().fields;
	EndpointKey { account: fields.account, endpoint_id: Some(fields.endpoint_id) }
}

fn refresh(current: &mut Option<VerifiedAdvertisement>, next: &VerifiedAdvertisement) {
	if current.as_ref().is_some_and(|current| {
		current.same_endpoint(next) &&
			next.advertisement().fields.issued_at > current.advertisement().fields.issued_at
	}) {
		*current = Some(next.clone());
	}
}

fn peer(advertisement: &VerifiedAdvertisement) -> MediaPeer {
	let fields = &advertisement.advertisement().fields;
	MediaPeer {
		network: MediaNetwork { genesis_hash: fields.network },
		product_id: fields.product_id.clone(),
		account: MediaAccount::Sr25519(fields.account),
	}
}

fn exhausted(resource: MediaResource) -> HostMediaError {
	HostMediaError::ResourceExhausted { resource }
}

/// When an invitation stops ringing here, or `None` when it is over or runs
/// too long. Its expiry is on the sender's clock, which may be ahead of `now`
/// by [`CLOCK_SKEW`].
fn accepted_expiry(expires_at: u64, now: u64) -> Option<u64> {
	(expires_at > now && expires_at - now <= INVITATION_SECONDS + CLOCK_SKEW)
		.then(|| expires_at.min(now + INVITATION_SECONDS))
}

/// Whether `payload` is a description. Its link sends one again when it fails,
/// until the store has refused it `DESCRIPTION_ATTEMPTS` times.
pub fn is_description(payload: &[u8]) -> bool {
	matches!(decode_wire(payload), Some(Wire::Description { .. }))
}

/// Whether a started link goes on without this message. A link whose media runs
/// does not need a late candidate, and one whose media never connects ends at
/// its connect deadline.
pub fn started_link_survives_losing(payload: &[u8]) -> bool {
	matches!(decode_wire(payload), Some(Wire::IceCandidate { .. }))
}

fn intent(tracks: &MediaLocalTracks) -> MediaRemoteState {
	fn state(on: bool) -> MediaTrackState {
		if on { MediaTrackState::Starting } else { MediaTrackState::Off }
	}
	MediaRemoteState {
		microphone: state(tracks.microphone),
		camera: state(tracks.camera),
		screen: state(tracks.screen),
	}
}

#[derive(Clone, Copy, PartialEq, Eq, Encode, Decode)]
enum Reason {
	Refused,
	Busy,
	Cancelled,
	Unanswered,
}

impl Reason {
	fn outcome(self) -> MediaCallOutcome {
		match self {
			Self::Refused => MediaCallOutcome::Refused,
			Self::Busy => MediaCallOutcome::Busy,
			Self::Cancelled => MediaCallOutcome::RemoteEnded,
			Self::Unanswered => MediaCallOutcome::Unanswered,
		}
	}
}

#[derive(Encode)]
struct DescriptionWire<'a> {
	kind: MediaDescriptionKind,
	sdp: &'a str,
}

#[derive(Encode)]
struct CandidateWire<'a> {
	candidate: &'a str,
	mid: Option<&'a str>,
	mline_index: Option<u16>,
}

// Variant order and field order are the frozen private V1 SCALE profile.
// Borrowed length-bearing fields ensure routing rejects unknown peers without
// allocating descriptions, candidates, or embedded certificates.
#[derive(Encode)]
enum Wire<'a> {
	Invite {
		group_id: GroupId,
		link_id: LinkId,
		expires_at: u64,
		tracks: MediaRemoteState,
	},
	Accept {
		group_id: GroupId,
		link_id: LinkId,
		tracks: MediaRemoteState,
	},
	Commit {
		group_id: GroupId,
		link_id: LinkId,
	},
	Resolve {
		group_id: GroupId,
		link_id: LinkId,
		reason: Reason,
	},
	Introduce {
		group_id: GroupId,
		introduction_id: LinkId,
		expires_at: u64,
		peer_advertisement: &'a [u8],
	},
	Propose {
		group_id: GroupId,
		introduction_id: LinkId,
		expires_at: u64,
		tracks: MediaRemoteState,
	},
	Description {
		group_id: GroupId,
		link_id: LinkId,
		description: DescriptionWire<'a>,
	},
	IceCandidate {
		group_id: GroupId,
		link_id: LinkId,
		candidate: CandidateWire<'a>,
	},
	Leave {
		group_id: GroupId,
		link_id: LinkId,
	},
	Refresh {
		group_id: GroupId,
		link_id: LinkId,
	},
}

impl Wire<'_> {
	fn ids(&self) -> (GroupId, LinkId) {
		match self {
			Self::Invite { group_id, link_id, .. } |
			Self::Accept { group_id, link_id, .. } |
			Self::Commit { group_id, link_id } |
			Self::Resolve { group_id, link_id, .. } |
			Self::Description { group_id, link_id, .. } |
			Self::IceCandidate { group_id, link_id, .. } |
			Self::Leave { group_id, link_id } |
			Self::Refresh { group_id, link_id } => (*group_id, *link_id),
			Self::Introduce { group_id, introduction_id, .. } |
			Self::Propose { group_id, introduction_id, .. } => (*group_id, *introduction_id),
		}
	}
}

fn encode_wire(wire: &Wire<'_>) -> Zeroizing<Vec<u8>> {
	let mut payload = Zeroizing::new(Vec::with_capacity(2 + wire.encoded_size()));
	VERSION.encode_to(&mut *payload);
	wire.encode_to(&mut *payload);
	payload
}

fn send(actions: &mut Vec<GroupAction>, recipient: &VerifiedAdvertisement, wire: &Wire<'_>) {
	actions.push(GroupAction::Send { recipient: recipient.clone(), payload: encode_wire(wire) });
}

fn decode<T: Decode>(input: &mut &[u8]) -> Option<T> {
	T::decode(input).ok()
}

fn bounded_string<'a>(input: &mut &'a [u8], limit: usize) -> Option<&'a str> {
	std::str::from_utf8(decode_bounded_bytes(input, limit).ok()?).ok()
}

fn decode_intent(input: &mut &[u8]) -> Option<MediaRemoteState> {
	fn track(input: &mut &[u8]) -> Option<MediaTrackState> {
		match decode::<u8>(input)? {
			0 => Some(MediaTrackState::Off),
			1 => Some(MediaTrackState::Starting),
			_ => None,
		}
	}
	Some(MediaRemoteState {
		microphone: track(input)?,
		camera: track(input)?,
		screen: track(input)?,
	})
}

fn decode_wire(bytes: &[u8]) -> Option<Wire<'_>> {
	if bytes.len() > MAX_PLAINTEXT_BYTES {
		return None;
	}
	let mut input = bytes;
	if decode::<u16>(&mut input)? != VERSION {
		return None;
	}
	let ordinal = decode::<u8>(&mut input)?;
	let group_id: GroupId = decode(&mut input)?;
	let id: LinkId = decode(&mut input)?;
	if group_id.0 == [0; 32] || id.0 == [0; 32] {
		return None;
	}
	let wire = match ordinal {
		0 => Wire::Invite {
			group_id,
			link_id: id,
			expires_at: decode(&mut input)?,
			tracks: decode_intent(&mut input)?,
		},
		1 => Wire::Accept { group_id, link_id: id, tracks: decode_intent(&mut input)? },
		2 => Wire::Commit { group_id, link_id: id },
		3 => Wire::Resolve { group_id, link_id: id, reason: decode(&mut input)? },
		4 => Wire::Introduce {
			group_id,
			introduction_id: id,
			expires_at: decode(&mut input)?,
			peer_advertisement: decode_bounded_bytes(&mut input, MAX_ADVERTISEMENT_BYTES).ok()?,
		},
		5 => Wire::Propose {
			group_id,
			introduction_id: id,
			expires_at: decode(&mut input)?,
			tracks: decode_intent(&mut input)?,
		},
		6 => Wire::Description {
			group_id,
			link_id: id,
			description: DescriptionWire {
				kind: decode(&mut input)?,
				sdp: bounded_string(&mut input, MAX_DESCRIPTION)?,
			},
		},
		7 => {
			let candidate = bounded_string(&mut input, MAX_CANDIDATE)?;
			let mid = match decode::<u8>(&mut input)? {
				0 => None,
				1 => Some(bounded_string(&mut input, MAX_MID)?),
				_ => return None,
			};
			let mline_index = decode::<Option<u16>>(&mut input)?;
			Wire::IceCandidate {
				group_id,
				link_id: id,
				candidate: CandidateWire { candidate, mid, mline_index },
			}
		},
		8 => Wire::Leave { group_id, link_id: id },
		9 => Wire::Refresh { group_id, link_id: id },
		_ => return None,
	};
	input.is_empty().then_some(wire)
}

fn introduced_advertisement(
	bytes: &[u8],
	local: &VerifiedAdvertisement,
	now: u64,
) -> Option<VerifiedAdvertisement> {
	// Read only the bounded identity prefix to construct an exact verification
	// target. The normal certificate verifier then checks every field, canonical
	// product identity, account signature, key, time bound and trailing byte.
	if bytes.len() > MAX_ADVERTISEMENT_BYTES {
		return None;
	}
	let mut input = bytes;
	if decode::<u16>(&mut input)? != VERSION {
		return None;
	}
	let network: [u8; 32] = decode(&mut input)?;
	let product = bounded_string(&mut input, MAX_PRODUCT_ID_BYTES)?;
	let account: [u8; 32] = decode(&mut input)?;
	let fields = &local.advertisement().fields;
	if network != fields.network || product != fields.product_id {
		return None;
	}
	let expected = MediaIdentity { network, product_id: fields.product_id.clone(), account };
	decode_advertisement(bytes, &expected, now).ok()
}

#[cfg(test)]
mod tests;
