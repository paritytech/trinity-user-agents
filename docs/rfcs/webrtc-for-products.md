---
title: "WebRTC for products"
owner: "@BigTava"
status: draft
---

# RFC — WebRTC for products

|                 |                                                                                              |
| --------------- | -------------------------------------------------------------------------------------------- |
| **Start Date**  | 2026-12-17                                                                                   |
| **Description** | A calling API where the host runs WebRTC and the product controls the call.                  |
| **Authors**     | Tiago Tavares                                                                                |

## Summary

This RFC defines a host API for audio, video and screen-sharing calls between users of the same product.

- The host owns the WebRTC connections, the signalling, the camera, the microphone and the pictures on screen.
- The product creates a call, invites accounts, answers invitations and places the pictures.
- Every call that starts something is registered under an id that the product picks, so the product can recover the
  outcome of a lost reply.
- Calling is a permission of its own, and the host always shows that a call is running.

The browser, iOS and Android hosts have a prototype in
[#2245](https://github.com/paritytech/trinity-user-agents/pull/2245).

## Motivation

A product that wants a call has to run WebRTC in its own web view. Jollity does this today with 43 source files, which
cover signalling, relay credentials, reconnection and network checks. The next product that needs a call has to build
the same again.

A product that runs WebRTC also receives the camera and microphone streams, and the IP address of every person in the
call.

The user has no single place to see that a call is running, or to end it. Each product draws its own controls, and the
host does not know that a call exists.

## Explanation

### Design decisions

- A product never receives a media stream, a frame, a session description, an ICE candidate or a device name.
- The host draws every picture. The product sends rectangles, because a frame that reaches the product can be copied.
- Signalling runs between hosts over the Statement Store. The product names an account and carries no messages.
- State arrives through one subscription that starts with a full snapshot, so a product that reconnects does not have to
  rebuild the state from events.
- Calls that start something take an `OperationId`. Repeating a request with the same id returns the same outcome and
  does not start a second one.
- Stopping always works. Ending a session, removing a person and refusing an invitation need no permission.
- A host carries at least five remote people in a session. A host that cannot provide the whole service answers
  `Unsupported`.

### API placement

The calls below form a new `Media` trait. The implementation prefixes its types with the trait name (`MediaSessionId`,
`MediaPeer`, ...), and this RFC leaves the prefix out for readability.

Every call can also fail with the `CallError` variants that all traits share: `Denied` when the user or the host refuses
it, `Unsupported` when the host has no calling service, and `HostFailure`. The error types below list only what is
specific to each call.

### Ids and peers

```rust
// Created by the host. Valid only for the product execution that received it.
type SessionId = [u8; 32];
type ParticipantId = [u8; 32];
type IncomingId = [u8; 32];

// Random, chosen by the product.
type OperationId = [u8; 32];

// Who to call. The host accepts only its own network and the calling product.
struct Peer {
    // Genesis hash of the People chain
    network: [u8; 32],
    product_id: ProductId,
    // Public key of the product account at derivation index 0
    account: [u8; 32],
}
```

An id that does not exist and an id that belongs to another execution both answer `InvalidHandle`, so a product learns
nothing about the calls of another product.

### Calling permission

```rust
enum RemotePermission {
    // existing variants...
    Calling,
}
```

A grant covers one product, one account and one network. It is separate from `WebRtc`, which lets a product open its own
connections. Products that a host trusts by default are asked for `Calling` too.

What each action needs:

| Action                                     | Needs                                                  |
| ------------------------------------------ | ------------------------------------------------------ |
| Create a session, invite, accept           | `Calling`, also when the user only listens             |
| Send the microphone or the camera          | `Calling` and the matching device permission           |
| Share the screen                           | `Calling` and a choice in the picker of the host or OS |
| Refuse, remove, end, turn every track off  | Nothing                                                |

Withdrawing `Calling` ends every session of the product. Withdrawing the microphone or the camera ends the sessions that
use it.

### Discovery

```rust
// Needs no permission and starts nothing.
fn get_capabilities() -> Result<Capabilities, CallError>;

struct Capabilities {
    // Network to use in `Peer`
    network: [u8; 32],
    // At least 5. Does not count the user.
    max_remote_participants: u16,
    // At least 1
    max_sessions: u16,
    // At least two for each person, counting the user
    max_surfaces_per_session: u16,
}
```

### Sessions

#### Create session

```rust
// Ask for consent and start the chosen local tracks. Connects to nobody.
fn create_session(id: OperationId, tracks: LocalTracks) -> Result<Session, CreateSessionError>;

// All false means that the user only listens and watches.
struct LocalTracks {
    microphone: bool,
    camera: bool,
    screen: bool,
    // Preferences. The host or the OS may choose another device.
    camera_preference: Option<CameraKind>,
    audio_preference: Option<AudioRoute>,
}

enum CameraKind { Front, Rear, Other }
enum AudioRoute { Earpiece, Speaker, Headset, Other }

enum CreateSessionError {
    // The camera or the microphone is not available
    DeviceUnavailable,
    // The user closed the screen picker
    CaptureCancelled,
    // The session ended while it was being created
    SessionEnded,
    Operation(OperationError),
}
```

#### Session state

```rust
struct Session {
    id: SessionId,
    // Increases with every change
    revision: u64,
    state: SessionState,
    // What the product asked for
    requested: LocalTracks,
    // What is live
    actual: LocalState,
    participants: Vec<Participant>,
    // Set once `state` is Ended
    outcome: Option<Outcome>,
}

enum SessionState {
    // Nobody is invited or connected
    Ready,
    Negotiating,
    Connecting,
    Connected,
    Reconnecting,
    // Terminal. Capture, connections and pictures are released.
    Ended,
}

struct LocalState {
    microphone: TrackState,
    camera: TrackState,
    screen: TrackState,
    camera_kind: Option<CameraKind>,
    audio_route: Option<AudioRoute>,
}

struct Participant {
    id: ParticipantId,
    peer: Peer,
    state: ParticipantState,
    microphone: TrackState,
    camera: TrackState,
    screen: TrackState,
    // Set once `state` is Left
    outcome: Option<Outcome>,
}

enum ParticipantState { Inviting, Connecting, Connected, Reconnecting, Left }

enum TrackState { Off, Starting, Live, Interrupted }

enum Outcome {
    LocalEnded,
    RemoteEnded,
    Refused,
    Busy,
    Unanswered,
    PermissionRevoked,
    // The user signed out or changed account
    IdentityLost,
    // The product was closed
    RuntimeClosed,
    // The connection did not come up, or did not come back, within 30 seconds
    ConnectivityLost,
    HostFailed,
}
```

A session stays open when the last remote person leaves. The product ends it.

#### Change local tracks

```rust
// Replace the local tracks of a session. A newer request replaces one that has not finished,
// and the older one fails with Superseded.
fn set_local_tracks(
    id: OperationId,
    session: SessionId,
    tracks: LocalTracks,
) -> Result<Session, SetLocalTracksError>;

enum SetLocalTracksError {
    InvalidHandle,
    SessionEnded,
    Superseded,
    DeviceUnavailable,
    CaptureCancelled,
    Operation(OperationError),
}
```

#### End session

```rust
// End the call for the user. Ending an ended session succeeds.
fn end_session(session: SessionId) -> Result<(), EndSessionError>;

enum EndSessionError {
    InvalidHandle,
}
```

### People in a call

#### Add and remove

```rust
// Invite `peer`. Returns once the invitation is registered, before the other person answers.
// Inviting someone who is already in the session returns the existing participant.
fn add_participant(
    id: OperationId,
    session: SessionId,
    peer: Peer,
) -> Result<Participant, AddParticipantError>;

enum AddParticipantError {
    InvalidHandle,
    SessionEnded,
    // `peer.account` is not a valid key
    InvalidPeer,
    NetworkMismatch,
    ProductMismatch,
    // The session already holds `limit` remote people
    CapacityExceeded { limit: u16 },
    Operation(OperationError),
}

// Drop one person. The session continues with the others. Removing someone who left succeeds.
fn remove_participant(
    session: SessionId,
    participant: ParticipantId,
) -> Result<(), RemoveParticipantError>;

enum RemoveParticipantError {
    InvalidHandle,
}
```

An invitation lasts 60 seconds. Repeating the request does not extend it.

#### Answer an invitation

```rust
struct IncomingOffer {
    id: IncomingId,
    // Authenticated by the host
    peer: Peer,
    // Tracks the caller says they will send
    microphone: bool,
    camera: bool,
    screen: bool,
    // Time left to answer
    remaining_ms: u32,
    // Set when the offer comes from a call the user is already in
    existing_session: Option<SessionId>,
}

enum IncomingDecision {
    Refuse,
    // Create a session and join with `tracks`
    AcceptNew { id: OperationId, tracks: LocalTracks },
    // Join the session named in `existing_session`
    AcceptExisting { id: OperationId, session: SessionId },
}

fn respond_incoming(
    incoming: IncomingId,
    decision: IncomingDecision,
) -> Result<IncomingResponse, RespondIncomingError>;

enum IncomingResponse {
    Refused,
    Accepted { session: Session, participant: Participant },
}

enum RespondIncomingError {
    // Also when `session` is not the one the offer names
    InvalidHandle,
    Expired,
    // Already answered
    Consumed,
    SessionEnded,
    // The caller is already in the session
    AlreadyJoined,
    CapacityExceeded { limit: u16 },
    DeviceUnavailable,
    CaptureCancelled,
    Operation(OperationError),
}
```

The host asks for no consent and starts no capture when an offer arrives. The product decides whether to ring. An offer
reaches only a product that is running and subscribed.

### Events

```rust
// Emits a Snapshot first, then every change.
// Required before any call that takes an OperationId, except turning all tracks off.
fn session_subscribe() -> Result<Subscription<Event>, SessionSubscribeError>;

enum Event {
    Snapshot {
        sequence: u64,
        sessions: Vec<Session>,
        incoming: Vec<IncomingOffer>,
        viewport: Option<Viewport>,
    },
    SessionChanged { sequence: u64, session: Session },
    IncomingOffered { sequence: u64, offer: IncomingOffer },
    IncomingResolved { sequence: u64, incoming: IncomingId, result: IncomingResolution },
    ViewportChanged { sequence: u64, viewport: Option<Viewport> },
}

enum IncomingResolution { Accepted, Refused, Expired, Cancelled, AnsweredElsewhere }

enum SessionSubscribeError {
    // Too many open subscriptions
    TooManySubscriptions,
    // The product did not read events fast enough. Subscribe again for a new snapshot.
    Overflow,
}
```

Closing the subscription does not end a call.

### Pictures

```rust
// The area the product draws in.
struct Viewport {
    // Increases when the area moves, changes size or is replaced
    revision: u64,
    // Logical units, which are CSS pixels on the web
    width: u32,
    height: u32,
}

// Replace every picture of a session in one step. An empty list removes them.
fn set_surfaces(
    session: SessionId,
    viewport_revision: u64,
    // Chosen by the product, and increases with every layout
    layout_revision: u64,
    surfaces: Vec<Surface>,
) -> Result<(), SetSurfacesError>;

struct Surface {
    // Unique in the list
    id: u32,
    source: PictureSource,
    rect: Rect,
    // The picture is cut to this area
    clip: Rect,
    corner_radius: u32,
    placement: Placement,
    // Order among the pictures. Lower is further back.
    depth: i32,
    fit: Fit,
    mirrored: bool,
    visible: bool,
}

enum PictureSource {
    Local(PictureKind),
    Remote(ParticipantId, PictureKind),
}

enum PictureKind { Camera, Screen }

struct Rect { x: i32, y: i32, width: u32, height: u32 }

// Relative to everything the product draws
enum Placement { BelowProduct, AboveProduct }

enum Fit { Contain, Cover }

enum SetSurfacesError {
    InvalidHandle,
    SessionEnded,
    // Too many surfaces, a repeated id, a bad rectangle or a reused layout revision
    InvalidSurface,
    StaleViewport { current_revision: u64 },
    StaleLayout { current_revision: u64 },
    // The product has nothing on screen, such as a Worker
    NoViewport,
    SubscriptionRequired,
    NotConnected,
    TimedOut,
}
```

- A picture takes no touches.
- A picture cannot be rotated, and it cannot sit between two elements of the product.
- The host may cut a picture further, and its own controls stay above every picture.
- Hiding a picture does not stop the audio or the capture.

### Operations

`create_session`, `add_participant`, `set_local_tracks` and accepting an invitation register an operation under the id
that the product picked.

```rust
// Read the outcome of an operation, for example after a lost reply.
fn get_operation(id: OperationId) -> Result<OperationState, GetOperationError>;

enum GetOperationError {
    // This execution has no operation under `id`
    OperationNotFound,
}

// Cancel an operation, and answer what happened to it.
// Cancelling an id that was never used reserves it, so a delayed request cannot act.
fn cancel_operation(id: OperationId) -> Result<OperationState, CancelOperationError>;

enum CancelOperationError {
    TooManyOperations,
}

enum OperationState {
    Pending,
    // Finished before any cancellation
    Committed(OperationResult),
    Failed(OperationFailure),
    Cancelled,
}

enum OperationResult {
    Session(SessionId),
    Participant(SessionId, ParticipantId),
    Incoming(IncomingId, SessionId, ParticipantId),
    Tracks(SessionId),
}

enum OperationFailure {
    Denied,
    // The error the original call returned
    Failed(OperationCallError),
    HostFailure,
}

enum OperationCallError {
    CreateSession(CreateSessionError),
    AddParticipant(AddParticipantError),
    RespondIncoming(RespondIncomingError),
    SetLocalTracks(SetLocalTracksError),
}

// Shared by every call that takes an OperationId.
enum OperationError {
    // `id` was used for a different request
    Conflict,
    Cancelled,
    TimedOut,
    // No subscription is open
    SubscriptionRequired,
    // The Statement Store or the signing host does not answer
    NotConnected,
    // A limit of the host on sessions, people, offers or operations was reached
    ResourceExhausted,
}
```

Operations, sessions and their ids last as long as the product execution. A call does not survive a restart of the
product or the host, so nothing is restored after one or after an account recovery.

### Signalling

Two hosts exchange the connection details as statements on the People chain Statement Store. The formats are private to
the hosts and no product call exposes them.

Each execution creates random X25519 and sr25519 keys and publishes them in an advertisement. The product account signs
the advertisement, which is valid for at most 10 minutes. Its topic is
`blake2_256("truapi/media/advertisements/v1" ‖ SCALE((network, product_id, account)))`.

Every message to a host goes to the inbox of one execution, at
`blake2_256("truapi/media/inbox/v1" ‖ SCALE((network, product_id, account, endpoint_id)))`, where `endpoint_id` is the
random id in the advertisement. A message is sealed with HPKE (X25519, HKDF-SHA256, ChaCha20-Poly1305) to the key in the
advertisement, signed by the sender, and valid for at most 60 seconds. The receiver checks that the product account
vouches for the sender, and drops a message it has already seen.

A running call keeps its audio and video while the Statement Store is unreachable. New calls fail with `NotConnected`
until it answers.

### Connection policy

The host chooses the path and holds the relay credentials. By default it tries a direct connection first and falls back
to a TURN relay. A product cannot ask for a path or learn which one is in use.

Everyone in a call connects to everyone else.

## Drawbacks

- The [API guidelines](../guides/api-design.md) ask for a small host part. Capture, connections and drawing need one
  implementation for each host.
- Effects on the video, recording and a choice of codec are not possible, because the product never holds a frame.
- A product that turns or layers its video tiles has to change its design.
- A product sends no messages of its own through a session.
- Each person uploads a stream to every other person, which limits the size of a group.
- Both ends need a host with this service, so a call cannot reach another app.
- A host that is paired with a wallet keeps one product at a time reachable for incoming calls, and needs the signing
  host to renew its advertisement.

## Testing, Security, and Privacy

- Products never receive media, session descriptions, candidates, IP addresses or device names through this service.
- On a direct connection, each person in a call can learn the IP address of the others from network traffic. Only a
  relay or a media server prevents that.
- A product that also holds the `WebRtc` permission can open its own connections, and learn IP addresses there.
- The topics of the Statement Store show that an account of a product is reachable for calls. The content of a message
  is sealed, and its header names the two accounts.
- The host shows that a call is running, and the user can end it there. A product cannot hide that control.
- Each host needs tests that a product cannot read a picture or a stream, next to the tests that a call connects.

## Alternatives

- **The product keeps WebRTC.** It keeps every feature of Jollity and needs the least work. The product and the other
  people in the call see the IP address of the user, and each product builds and maintains its own calls.
- **The product keeps WebRTC and the host forces a relay.** Only the relay sees the IP address. Every stream costs relay
  traffic, and each product still maintains its own calls.
- **A media server.** Each person uploads once, and only the server sees the IP address. It needs new infrastructure,
  and the server can see the media unless it is encrypted once more.
- **Another protocol, such as QUIC.** It needs an IP address too, and echo cancellation and rate control for media would
  have to be built.

## Unresolved Questions

- Is hiding the IP address from the product a hard requirement? If it is not, the host could run the connections and
  still hand the video stream to the product, which keeps effects and layout there.
- Should a host force a relay by default, so that people in a call cannot learn the IP address of each other?
- Should a session carry small messages? Jollity sends gestures and clock checks over its own WebRTC connection, and
  cannot move to this service without another way to send them. The suggestion is to add them, with a limit on size and
  rate.
- Which account does a call use? Derivation index 0 is fixed here, and Jollity plays with index 1. The suggestion is to
  let a product pick one of its own accounts.

## Prior Art and References

- [#2245](https://github.com/paritytech/trinity-user-agents/pull/2245), the prototype for the browser, iOS and Android.
- [#839](https://github.com/paritytech/trinity-user-agents/pull/839), an earlier RFC for the same service.
- [RFC 0002: Permission Model for Host API](0002-permission-model.md).
- [RFC 0008: Statement Store Host API](0008-statement-store.md).

## Future Directions

- Waking a product that is not running for an incoming call.
- Larger groups through a media server.
- A coarse signal of call quality, so that a product can tell the user about a poor connection.
