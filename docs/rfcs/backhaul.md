---
title: "Backhaul: signaling protocol"
owner: "@ERussel"
status: draft
---

# RFC — Backhaul: signaling protocol

## Summary

Backhaul is the transport a product uses to reach another user agent: a product sends a datagram
into the channel with a contact, follows the datagram to delivered or seen, and receives the
datagrams addressed to it. The user agent owns channel setup, encryption, devices and ordering;
the product sees a contact handle, a datagram id and a status. What a datagram means is defined
by the layer above, such as [Chat Extension v2](chat-modality.md), which carries its messages as
datagrams.

## Motivation

- A product that wants to hand something to a contact, whether to another user or to the same
  product on that user's device, has no way to reach them.
- The chat between two people is run by the host and has no room for product content.
- When the other user is not a contact yet, nothing can be sent before a chat request is
  accepted. A product has no access to the chat lifecycle, so it has no way to hold a message
  until the request is accepted.
- Chat Extension v2 lets a product own rooms and push feed updates, but refuses a product that
  writes as the user into a room the host keeps, and a person chat is such a room. A product also
  cannot learn whether anything it sent arrived.

## Vocabulary

- **User agent (UA).** The host application of one user across their devices: it holds the
  user's keys and contacts, and runs the core.
- **Product.** A dotNS-published application that runs inside the UA under its own id, as an
  app, a widget or a worker.
- **Datagram.** One unit the backhaul carries from one UA to the other: a message of the base
  specification, or a product-defined payload.
- **Channel.** The pair of UAs that exchange datagrams: the person chat with a contact.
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
  goes as soon as the channel is established.
- **Push notifications.** A datagram may be shown in a push notification.
- **Multidevice abstraction.** The user's devices are not exposed to products. A product sends
  into a channel and the protocol delivers to every device of both participants.
- **Ordering.** Datagrams of one product reach the other UA in the order the product sent them.

## Approach

The design has three parts:

- How a product obtains a contact handle.
- How a channel is established and how a datagram travels in it.
- The product-defined datagram and the status of a datagram.

### Obtaining a contact handle

A product receives a contact handle from a separate source before it sends into the channel: the
contact picker of the [contacts RFC](contacts-api.md), or, for a person who is not a contact yet,
the host's username directory, which adds the person as a contact with a chat request before the
product picks them.

### Establishing a channel and carrying a datagram

A channel that does not exist yet is established by the UA, never by the product: the UA sends
the chat request of the base specification. Every datagram sent into a channel that is not
established yet is kept by the UA with status `New` and goes once the channel is. Transport,
encryption and multidevice fan-out are those of the base specification and its multidevice
extension; a product datagram is one more content variant of a message, so push notifications
and device sync treat it as any message. A datagram that arrives for a product is a message in
flight for its worker, so the UA holds the worker as it does for any such message.

A channel holds a bounded number of datagrams the other UA has not acknowledged. A send over
that bound fails with `ChannelFull`, and the product sends again once the subscription shows
earlier datagrams delivered.

### API

```rust
/// Transport between user agents, seen by a product as channels and
/// datagrams.
///
/// Every method needs a session and a host that serves the backhaul;
/// otherwise it answers `NotConnected` or `Unsupported`. There is no
/// execution restriction: an app and a worker of the same product see the
/// same channels.
#[wire_trait(id = 29)]
#[async_trait::async_trait]
pub trait Backhaul: Send + Sync {
    /// Send one datagram into the channel with a contact. Returns the
    /// datagram id the statuses are keyed on.
    #[wire(id = 0)]
    async fn send(
        &self,
        _cx: &CallContext,
        _request: HostBackhaulSendRequest,
    ) -> Result<HostBackhaulSendResponse, CallError<HostBackhaulSendError>> {
        Err(CallError::unavailable())
    }

    /// The events of a channel for this product: the current status of each
    /// datagram it sent, the datagrams it received and has not acknowledged,
    /// then every later change.
    #[wire(id = 1)]
    async fn subscribe(
        &self,
        _cx: &CallContext,
        _request: HostBackhaulSubscribeRequest,
    ) -> Subscription<HostBackhaulSubscribeItem, CallError<HostBackhaulSubscribeError>> {
        Subscription::interrupted(CallError::unavailable())
    }

    /// Drop received datagrams the product has acted on. Idempotent.
    #[wire(id = 2)]
    async fn acknowledge(
        &self,
        _cx: &CallContext,
        _request: HostBackhaulAcknowledgeRequest,
    ) -> Result<HostBackhaulAcknowledgeResponse, CallError<HostBackhaulAcknowledgeError>> {
        Err(CallError::unavailable())
    }
}
```

```rust
/// Unique in its channel, minted by the UA. Also the message id of the
/// base specification.
pub type DatagramId = String;

/// What a datagram carries.
pub enum DatagramContent {
    /// A message of the base specification, shown in the person chat as the
    /// chat extension draws it.
    Chat(ChatMessageBody),
    /// A payload only the named product reads. Never shown in the person
    /// chat.
    Product(ProductDatagram),
}

/// A product-defined datagram.
pub struct ProductDatagram {
    /// The product that reads the payload. Stamped by the sending UA.
    pub product_id: ProductId,
    /// Opaque to every UA. Bounded by the payload cap.
    pub payload: Vec<u8>,
    /// A datagram this one relates to, such as the one it answers.
    pub related_to: Option<DatagramId>,
    /// One line for a push notification and for a UA that cannot draw the
    /// datagram. `None` leaves the UA its own placeholder.
    pub preview: Option<String>,
}

/// Where a sent datagram is. Ranks are monotonic in declaration order.
pub enum OutgoingDatagramStatus {
    /// Kept by the UA; the channel may not be established yet.
    New,
    /// Submitted to the statement store.
    Sent,
    /// Acknowledged by a device of the other participant.
    Delivered,
    /// Shown to the other participant, where their UA sends receipts.
    Seen,
    /// Will never be delivered.
    Failed,
}

/// One change in a channel.
pub enum ChannelEvent {
    /// The status of datagrams this product sent.
    OutgoingStatuses(Vec<(DatagramId, OutgoingDatagramStatus)>),
    /// Datagrams addressed to this product.
    IncomingDatagrams(Vec<IncomingDatagram>),
}

/// A received datagram.
pub struct IncomingDatagram {
    pub id: DatagramId,
    /// The sender, in this product's handle space.
    pub from: ContactHandle,
    pub content: DatagramContent,
    /// Milliseconds since the Unix epoch, as the sender stamped it.
    pub timestamp: u64,
}

pub struct HostBackhaulSendRequest {
    pub destination: ContactHandle,
    pub content: DatagramContent,
}
pub struct HostBackhaulSendResponse { pub datagram_id: DatagramId }
pub enum HostBackhaulSendError {
    /// No session.
    NotConnected,
    /// The handle names no contact the UA holds.
    UnknownChannel,
    /// The payload is over the cap.
    DatagramTooLarge,
    /// The channel holds its bound of unacknowledged datagrams.
    ChannelFull,
}

pub struct HostBackhaulSubscribeRequest {
    pub channel: ContactHandle,
    /// The sent datagrams whose status to follow. Empty follows every
    /// datagram this product sent into the channel.
    pub datagrams: Vec<DatagramId>,
}
pub struct HostBackhaulSubscribeItem { pub event: ChannelEvent }
pub enum HostBackhaulSubscribeError { NotConnected, UnknownChannel }

pub struct HostBackhaulAcknowledgeRequest { pub datagram_ids: Vec<DatagramId> }
pub struct HostBackhaulAcknowledgeResponse {}
pub enum HostBackhaulAcknowledgeError { NotConnected }
```

`Sent` is the submission of the statement; `Delivered` is the transport acknowledgement of the
base specification; `Seen` is a receipt the receiving UA sends only for product datagrams and
only when its user allows receipts.

### Permission model

The pick is the consent: the user choosing a contact for a product in UA interface allows that
product to send into that channel until the contact is removed or blocked, which is the
revocation the contacts RFC defines. A handle the UA cannot resolve answers `UnknownChannel`.
The UA bounds a product to a fixed number of sends an hour.

## Open questions

- Whether the handle of a channel is the contact handle of `contacts.pick`, which the contacts
  RFC keys per user so that every product gets the same value, or a handle minted per product as
  required above.
- Whether the receiving UA reports `Seen` when the product acknowledges a datagram, or when the
  product tells it the datagram was shown.
