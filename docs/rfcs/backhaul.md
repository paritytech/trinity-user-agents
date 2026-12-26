---
title: "Backhaul: signaling protocol"
owner: "@ERussel"
status: draft
---

# RFC: Backhaul signaling protocol

## Summary

Backhaul is the transport a product uses to reach another user agent. A product sends a datagram
into the channel with a contact, follows the datagram until it is delivered, and receives the
datagrams addressed to it. The user agent owns channel setup, encryption, devices and ordering.
The product sees a contact handle, the datagram content, a datagram id and a status. The
product and the rendering API it uses, such as chat, define what a datagram means.

## Motivation

- A product that wants to hand something to a contact, whether to another user or to the same
  product on that user's device, has no way to reach them.
- The UA runs the chat between two people, and the chat has no API for products to render their
  content in it.
- When the other user is not a contact yet, nothing can be sent before a channel request is
  accepted. A product has no access to the channel lifecycle, so it has no way to hold a message
  until the request is accepted.

## Vocabulary

- **User agent (UA).** The host application of one user across their devices. It holds the
  user's keys and contacts, and runs the core.
- **Product.** A dotNS-published application that runs inside the UA under its own id, as an
  app, a widget or a worker.
- **Datagram.** One unit the backhaul carries from one UA to the other. It holds a product's
  payload, which only the same product on the other UA reads.
- **Channel.** The connection between two UAs over which they exchange datagrams, one per
  contact.
- **Contact handle.** The opaque value a product holds for a contact. It is not a global
  identifier and the product cannot turn it into one, so no two products can match a contact by
  handle.

## Requirements

- **Hidden datagrams.** An outside observer cannot read the content of a datagram.
- **Channels exposed to products.** A product sends a datagram into a channel and follows its
  status.
- **Setup abstracted.** A product that sends into a channel is never involved in the setup of
  the channel.
- **Hidden identity.** A product never learns a name, an account or a statement store topic; it
  holds the contact handle and nothing else. Different products receive different handles for
  the same contact.
- **Anonymity.** Third parties cannot tell that two UAs share a channel.
- **Transport only.** Other specifications, such as the chat extension, define what a datagram
  means and the interfaces built on channels.
- **Deferred delivery.** A datagram sent into a channel that is not established yet waits, and
  goes as soon as the channel is established. The exception is the first datagram, which may
  travel inside the request that establishes the channel.
- **Push notifications.** The UA may show a datagram in a push notification.
- **Multidevice abstraction.** The user's devices are not exposed to products. A product sends
  into a channel and the protocol delivers to every device of both participants.
- **Ordering.** Datagrams of one product reach the other UA in the order the product sent them.

## Approach

The design has four parts:

- How a product obtains a contact handle, and the consent that comes with it.
- How a channel is established and how a datagram travels in it.
- How the receiving product reads its datagrams in order.
- The TrUAPI methods for products.

### Obtaining a contact handle and consent

A product receives a contact handle from the contact picker of the [contacts RFC](contacts-api.md).
The contacts RFC SHOULD extend `contacts.pick` with a purpose:

- `Reference`. The UA only sends the contact handle back to the product.
- `Datagrams`. Besides minting the contact handle, the picker tells the user that the product
  asks to exchange datagrams with the contact. When the user selects a contact, they also grant
  the product the use of the backhaul with that contact.

When a datagram arrives, the UA checks for a grant for this product and sender. If there is
none, the consent is part of the datagram's message in the channel:

- A datagram with a preview shows as a message with the preview and an Allow button. The UA
  neither downloads nor runs the product before the user allows.
- When the user allows, the UA records a grant for the product and contact. It then runs the
  product's worker and serves it the waiting datagrams, and every later datagram of that product
  from that contact is allowed too.
- A datagram without a preview is not displayed to the user, so it cannot carry the consent. It
  waits until the user allows the product and contact through a datagram with a preview.
- A built-in product, one the UA ships with and trusts, skips the consent.
- Settings can revoke a grant.

The UA serves a product only the datagrams of contacts it holds a grant for. A product can send
datagrams only to the contacts it holds a grant for.

The contacts RFC defines how the UA mints and manages a contact handle.

### Establishing a channel and carrying a datagram

A product can only reach the same product on the other UA.

The UA routes each send depending on the state of the channel with the contact:

| Channel                        | The datagram                                               |
| ------------------------------ | ---------------------------------------------------------- |
| Established                    | goes into the channel.                                     |
| No channel and no request      | goes inside the channel request the UA sends.              |
| A request pending either way   | waits in the UA until the channel is established.          |
| Refused or blocked             | is refused with `ChannelRefused`.                          |
| Not a contact                  | is refused with `UnknownChannel`.                          |

A request carries one datagram and its preview. Until the user accepts the request, the
receiving UA neither shows the consent on that datagram nor delivers it to the product. Once the
user accepts, the UA handles the datagram as any other.

If a channel request is pending when a product sends another datagram, the UA buffers that
datagram and delivers it later. The UA keeps at most 64 pending datagrams per contact. The UA
also bounds the payload of each datagram. The suggested bound is 8 KiB.

A product passes an idempotency key with each send, and the UA derives the datagram id from it:

```
datagram_id = base64url(blake2_256(("truapi:backhaul:datagram", destination, product_id, key).encode())[..16])
```

`destination` is the contact handle the product sends to, `product_id` is the sending product's
id, which the UA stamps, and `key` is the product's bytes. The tuple is SCALE-encoded, the first
16 bytes of the hash are kept, and `base64url` is the URL-safe alphabet without padding, which
gives 22 characters. With 128 bits, the chance of any collision among a billion ids in one
store is about 10^-21. Every UA derives the id the same way, because both UAs and all devices of
the sender store the datagram under it.

The sending product never sees the id. It identifies its datagram by destination and key, both
when it sends the datagram and when it follows its status. The UA derives the id from the calling
product's own id, so a product can only follow its own datagrams. The rules are:

- The key identifies one datagram of the product to one contact.
- A send repeats an earlier one when the destination and key are the same. If the payload and
  preview are the same too, the UA accepts it and sends nothing again. Otherwise it refuses the
  send with `IdempotencyConflict`.
- If a product crashes after a send, it rebuilds the key from its own state, then sends again
  or follows the datagram by the key. The contact still receives the datagram once.
- The key is 1 to 64 bytes long.

The derivation assumes that a product's contact handle for a contact stays the same, as the
contacts RFC defines.

To use the backhaul, a product declares `includes.messageRendering` in its worker manifest. The
UA answers every backhaul call with `Unsupported` when the manifest does not declare it.

### Reading datagrams in order

The receiving backhaul delivers datagrams to a product in the order they were sent. To do that,
it keeps a cursor per product and contact over that order. The product reads the datagrams after
the cursor and acknowledges them one by one, oldest first. Acknowledging a datagram moves the cursor
past it. A product cannot acknowledge a datagram while an earlier datagram from the same contact
is still unacknowledged.

When datagrams arrive for a product, the UA holds its worker until the product acknowledges
them. The UA bounds how long it holds the worker for this. The suggested bound is 30 seconds.

The backhaul tracks which datagrams are unacknowledged, so the UA knows when to run a product's
worker for them and how long to keep it running.

### API

```rust
/// Datagrams a product exchanges with the same product of a contact,
/// carried by the channel with the contact. A UA without the backhaul returns
/// the `Unsupported` error.
#[wire_trait(id = 28)]
#[async_trait::async_trait]
pub trait Backhaul: Send + Sync {
    /// Send a datagram to a contact under an idempotency key. Repeating a
    /// send with the same destination, key, payload and preview succeeds
    /// without sending again.
    #[wire(id = 0)]
    async fn send(&self, cx: &CallContext, request: HostBackhaulSendRequest)
        -> Result<HostBackhaulSendResponse, CallError<HostBackhaulSendError>>;

    /// Sends each datagram's current status, then each change, until each is
    /// `Delivered` or `Failed`. A datagram is identified by destination and
    /// key, so only the product's own datagrams can be followed.
    #[wire(id = 1)]
    async fn subscribe_outgoing(&self, cx: &CallContext, request: HostBackhaulSubscribeOutgoingRequest)
        -> Subscription<HostBackhaulSubscribeOutgoingItem, CallError<HostBackhaulSubscribeOutgoingError>>;

    /// The datagrams the product received and has not acknowledged, then
    /// each new one, oldest first from each sender.
    #[wire(id = 2)]
    async fn subscribe_unacknowledged(&self, cx: &CallContext, request: HostBackhaulSubscribeUnacknowledgedRequest)
        -> Subscription<HostBackhaulSubscribeUnacknowledgedItem, CallError<HostBackhaulSubscribeUnacknowledgedError>>;

    /// Acknowledge the oldest unacknowledged datagram from its sender.
    #[wire(id = 3)]
    async fn acknowledge(&self, cx: &CallContext, request: HostBackhaulAcknowledgeRequest)
        -> Result<HostBackhaulAcknowledgeResponse, CallError<HostBackhaulAcknowledgeError>>;
}
```

```rust
pub struct HostBackhaulSendRequest {
    /// 1 to 64 bytes that identify this datagram among the product's
    /// datagrams to `destination`.
    pub key: Vec<u8>,
    pub destination: ContactHandle,
    /// Opaque to every UA.
    pub payload: Vec<u8>,
    /// One line that lets the UA show the datagram in the channel, and the
    /// welcome text of a channel request that carries it. `None` keeps it hidden.
    pub preview: Option<String>,
}
pub struct HostBackhaulSendResponse {}
pub enum HostBackhaulSendError {
    NotConnected,
    /// The key is empty or longer than 64 bytes.
    InvalidKey,
    /// The product already sent a datagram with this key to the destination,
    /// with a different payload or preview.
    IdempotencyConflict,
    /// The handle names no contact the user allowed the product.
    UnknownChannel,
    /// The user declined the contact's request or blocked the contact.
    ChannelRefused,
    DatagramTooLarge,
    /// Too many datagrams already wait for the channel request.
    ChannelFull,
}

/// A datagram the product sent, named by its destination and idempotency key.
pub struct OutgoingDatagramRef {
    pub destination: ContactHandle,
    pub key: Vec<u8>,
}
pub struct HostBackhaulSubscribeOutgoingRequest { pub datagrams: Vec<OutgoingDatagramRef> }
pub struct HostBackhaulSubscribeOutgoingItem {
    pub datagram: OutgoingDatagramRef,
    pub status: OutgoingDatagramStatus,
}
pub enum HostBackhaulSubscribeOutgoingError { NotConnected }

pub struct HostBackhaulSubscribeUnacknowledgedRequest {}
pub struct HostBackhaulSubscribeUnacknowledgedItem {
    pub datagram_id: String,
    /// The sender, in this product's handle space.
    pub from: ContactHandle,
    pub payload: Vec<u8>,
    /// The line the UA shows the user, for example as a chat message.
    /// `None` means only the product receives the datagram.
    pub preview: Option<String>,
    /// Milliseconds since the Unix epoch, as the sender stamped it.
    pub timestamp: u64,
}
pub enum HostBackhaulSubscribeUnacknowledgedError { NotConnected }

pub struct HostBackhaulAcknowledgeRequest { pub datagram_id: String }
pub enum HostBackhaulAcknowledgeError { NotConnected, OutOfOrder }

/// Ranks are monotonic in declaration order; `Delivered` and `Failed` are final.
pub enum OutgoingDatagramStatus {
    /// Kept by the UA: waiting for the channel request to be accepted, or not
    /// submitted yet.
    New,
    /// Submitted to the transport, such as the statement store.
    Sent,
    /// A device of the contact acknowledged it. A datagram inside a channel
    /// request is delivered once the contact accepts the request.
    Delivered,
    Failed { failure: DatagramFailure },
}
pub enum DatagramFailure { ChannelRefused, Expired }
```

### Implementation idea

The implementation has four layers:

- Backhaul. It holds the grants, derives the datagram ids, detects repeated sends and asks for
  the consent. It resolves a contact handle to a contact, keeps the per-channel cursors and the
  acknowledgement order, buffers the datagrams waiting for a channel request, and holds the
  product's worker.
- Channel negotiation. It observes changes to the channel status and sends the channel request
  that carries the first datagram.
- Datagram exchange. It sends a datagram into an established channel, reports the status of a
  sent datagram, and observes the received datagrams of a product from a contact.
- Transport. It carries the channel requests and the datagrams between the devices of both
  users.

In the target design, the whole implementation lives in the core, with the statement store as
the transport:

```mermaid
flowchart TB
    product["Product (app or worker)"]

    subgraph core["Core"]
        backhaul["Backhaul"]
        negotiation["Channel negotiation"]
        exchange["Datagram exchange"]
    end

    transport["Statement Store"]

    product -- "TrUAPI Backhaul" --> backhaul
    backhaul --> negotiation
    backhaul --> exchange
    negotiation --> transport
    exchange --> transport
```

#### Short-term solution

The hosts already run the chat between two people, with chat requests, a message store,
multidevice sync and push notifications. In the short term, the backhaul still lives in the
core, and the host implements channel negotiation and datagram exchange as bridges to its native
chat. The core may later replace the bridges one by one.

With the bridges, a channel is the person chat with a contact, and a channel request is a chat
request. A datagram is one more content variant of a message in the
[base chat specification](https://github.com/paritytech/chat-spec/blob/main/base-spec.md). It carries the product id, which the sending
UA stamps, the payload and an optional preview.

The base specification's multidevice sync carries each datagram message to every device of both
users, so the bridges meet the multidevice requirement.

A datagram with a preview is a message of the person chat. The UA shows it as a card with the
sending product's name and the preview. For example, when Alice sends Bob an NFT through a
product, Bob sees "Alice sent you an NFT" in the chat and in a push notification before opening
the product.

A product can also send datagrams the user never sees. For example, a chat product negotiates a
double ratchet session with the contact's chat product. A datagram without a preview covers
this.

A datagram's id is the message id, or the request id for a datagram a request carries.

The product draws the card itself through the [unified renderer](unified-renderer.md). The UA
builds the render context from the message id it stores, as it does for a chat message. The
product looks the datagram up in what it sent or received, and keeps what it wants to draw. When
the product cannot find the datagram or its render fails, the UA keeps its own default card.
