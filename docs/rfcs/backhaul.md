---
title: "Backhaul: signaling protocol"
owner: "@ERussel"
status: draft
---

# RFC — Backhaul: signaling protocol

## Summary

Backhaul is the transport a product uses to reach another user agent: a product sends a datagram
into the channel with a contact, follows the datagram until it is delivered, and receives the
datagrams addressed to it. The user agent owns channel setup, encryption, devices and ordering;
the product sees a contact handle, a datagram id and a status. What a datagram means is defined
by the product and the rendering API it uses, such as chat.

## Motivation

- A product that wants to hand something to a contact, whether to another user or to the same
  product on that user's device, has no way to reach them.
- The chat between two people is run by the host and has no API for products to render their
  content in it.
- When the other user is not a contact yet, nothing can be sent before a channel request is
  accepted. A product has no access to the channel lifecycle, so it has no way to hold a message
  until the request is accepted.

## Vocabulary

- **User agent (UA).** The host application of one user across their devices: it holds the
  user's keys and contacts, and runs the core.
- **Product.** A dotNS-published application that runs inside the UA under its own id, as an
  app, a widget or a worker.
- **Datagram.** One unit the backhaul carries from one UA to the other: a product's payload,
  which only the same product on the other UA reads.
- **Channel.** The connection between two UAs over which they exchange datagrams, one per
  contact.
- **Contact handle.** The opaque value a product holds for a contact. It is not a global
  identifier and the product cannot turn it into one, so a contact cannot be tracked across
  products.

## Requirements

- **Hidden datagrams.** An outside observer cannot read the content of a datagram.
- **Channels exposed to products.** A product sends a datagram into a channel and follows its
  status.
- **Setup abstracted.** A product that sends into a channel is never involved in the setup of
  the channel.
- **Hidden identity.** A product never learns a name, an account or a statement store topic; it
  holds the contact handle and nothing else. Different products receive different handles for
  the same contact.
- **Anonymity.** That two UAs share a channel is not exposed to third parties.
- **Transport only.** The semantics of a datagram, and the interfaces built on channels, are
  defined by other notions such as the chat extension.
- **Deferred delivery.** A datagram sent into a channel that is not established yet waits, and
  goes as soon as the channel is established. The exception is the first datagram, which may travel
  inside the request that establishes the channel.
- **Push notifications.** A datagram may be shown in a push notification.
- **Multidevice abstraction.** The user's devices are not exposed to products. A product sends
  into a channel and the protocol delivers to every device of both participants.
- **Ordering.** Datagrams of one product reach the other UA in the order the product sent them.

## Approach

The design has four parts:

- How a product obtains a contact handle, and the consent that comes with it.
- How a channel is established and how a datagram travels in it.
- How the receiving product reads its datagrams in order.
- The product-facing API.

### Obtaining a contact handle and consent

A product receives a contact handle from the contact picker of the [contacts RFC](contacts-api.md).
`contacts.pick` SHOULD be extended with a purpose:

- `Reference` names a contact the product only labels something with. It grants nothing.
- `Datagrams` asks to exchange datagrams with the contact. The user choosing the contact is the
  consent, and the UA records a grant for the pair of product and contact.

The other way a grant is recorded is when a datagram arrives. For a datagram whose product the
user has not decided on for its sender:

- The UA raises a permission prompt with Allow and Don't allow, before the product is downloaded
  or run.
- The UA asks once per product and contact, and about one pair at a time.
- Once the user allows, the UA runs the product's worker and serves it the waiting datagrams.
- A refusal is kept, so the contact's next datagrams do not ask again.
- Settings can change either decision.
- A privileged product is allowed without asking.

The UA serves a product only the datagrams of contacts it holds a grant for. Likewise, a product
can send datagrams only to the contacts it holds a grant for.

How a contact handle is minted and managed is defined by the contacts RFC.

### Establishing a channel and carrying a datagram

A product can only reach the same product on the other UA.

The UA routes each send by where the channel with the contact stands:

| Channel                        | The datagram                                               |
| ------------------------------ | ---------------------------------------------------------- |
| Established                    | goes into the channel.                                     |
| No channel and no request      | goes inside the channel request the UA sends.              |
| A request pending either way   | waits in the UA, and goes once the channel is established. |
| Refused or blocked             | is refused with `ChannelRefused`.                          |
| Not a contact                  | is refused with `UnknownChannel`.                          |

A request carries one datagram and its preview. The receiving UA delivers that datagram to the
product as it delivers any other. A product never accepts a channel request by sending: an incoming
request is the user's to accept, so a send while one is pending waits like any other.

The UA bounds what waits for a channel request to 64 datagrams per contact, over which a send fails
with `ChannelFull`. A payload is at most 8 KiB, a cap the host may lower or raise, over which a
send fails with `DatagramTooLarge`.

### Reading datagrams in order

The receiving backhaul delivers datagrams to a product in the order they were sent. To do that it
keeps a cursor per product and contact over that order. The product reads the datagrams after the
cursor and acknowledges them one by one, oldest first. Acknowledging a datagram moves the cursor
past it.

Acknowledging a later datagram before an earlier one answers `OutOfOrder`, since it would skip a
datagram the product never acted on. Acknowledging the datagram acknowledged last again succeeds,
so a retry after a lost answer is safe.

When datagrams arrive for a product, the UA holds its worker until the product acknowledges
them, so the worker can act on them without the user opening the product. How long the worker is
held for this should be bounded; the suggested bound is 30 seconds.

### API

```rust
/// Datagrams a product exchanges with the same product of a contact,
/// carried by the channel with the contact. A host without the backhaul answers
/// `Unsupported`. An app and a worker of a product see the same datagrams.
#[wire_trait(id = 28)]
#[async_trait::async_trait]
pub trait Backhaul: Send + Sync {
    /// Send a datagram to a contact. Answers the id the UA gave it.
    #[wire(id = 0)]
    async fn send(&self, cx: &CallContext, request: HostBackhaulSendRequest)
        -> Result<HostBackhaulSendResponse, CallError<HostBackhaulSendError>>;

    /// Each sent datagram's status now, then each change, until each is
    /// `Delivered` or `Failed`. Only the product's own datagrams are reported.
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
    pub destination: ContactHandle,
    /// Opaque to every UA.
    pub payload: Vec<u8>,
    /// One line that lets the UA show the datagram in the channel, and the
    /// welcome text of a channel request that carries it. `None` keeps it hidden.
    pub preview: Option<String>,
}
pub struct HostBackhaulSendResponse { pub datagram_id: String }
pub enum HostBackhaulSendError {
    NotConnected,
    /// The handle names no contact the user allowed the product.
    UnknownChannel,
    /// The user declined the contact's request or blocked the contact.
    ChannelRefused,
    DatagramTooLarge,
    /// Too many datagrams already wait for the channel request.
    ChannelFull,
}

pub struct HostBackhaulSubscribeOutgoingRequest { pub datagram_ids: Vec<String> }
pub struct HostBackhaulSubscribeOutgoingItem {
    pub datagram_id: String,
    pub status: OutgoingDatagramStatus,
}
pub enum HostBackhaulSubscribeOutgoingError { NotConnected }

pub struct HostBackhaulSubscribeUnacknowledgedRequest {}
pub struct HostBackhaulSubscribeUnacknowledgedItem {
    pub datagram_id: String,
    /// The sender, in this product's handle space.
    pub from: ContactHandle,
    pub payload: Vec<u8>,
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
    /// Submitted to the statement store.
    Sent,
    /// A device of the contact acknowledged it; for a datagram a request
    /// carried, the contact accepted the request.
    Delivered,
    Failed { failure: DatagramFailure },
}
pub enum DatagramFailure { ChannelRefused, Expired }
```

### Implementation idea

A channel is the person chat with a contact, and a channel request is a chat request.

The core runs the backhaul over two dependencies:

- Channel negotiation interface. It reads where the chat with a contact stands and sends the
  chat request that carries a first datagram.
- Datagram exchange interface. It stores a datagram as a message in an established chat, reports
  where a sent datagram is, and reads the received datagrams of a product from a contact after a
  sequence.

The backhaul itself manages the grants, the per-channel cursors and the datagrams waiting for a
request.

The channel negotiation and datagram exchange layers can be implemented as bridges to the
existing native code. They may later be replaced one by one by the core
implementation. The backhaul layer itself is suggested to live in the core from day one.

This way, a datagram is one more content variant of a message of the base specification: it
carries the product id, which the sending UA stamps, the payload and an optional preview.
Transport, encryption, push notifications and multidevice sync are those of the base
specification and its multidevice extension.

A datagram with a preview is a message of the person chat. The UA shows it as a card: the sending
product's name and icon, and the preview.

Each datagram gets a string id the UA generates, for exampled a UUID. It is the message id, or the request id for a
datagram a request carries.

A product that declares `includes.messageExtension` in its worker manifest draws the card itself
through the [unified renderer](unified-renderer.md). The host builds the render context from the
message id it stores, as it does for a chat message, and the product looks the datagram up in
what it sent or received and keeps what it wants to draw. When the product includes no message
extension, cannot find the datagram, or its render fails, the UA keeps its own default card.
