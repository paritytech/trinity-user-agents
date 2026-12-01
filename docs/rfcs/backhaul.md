---
title: "Backhaul: signaling protocol"
owner: "@ERussel"
status: draft
---

# RFC — Backhaul: signaling protocol

## Summary

Backhaul is the transport a product uses to reach another user agent: a product sends a datagram
into a channel it holds a handle for, follows the datagram to delivered or seen, and receives the
datagram addressed to it. The user agent owns channel setup, encryption, devices and message ordering; the product
sees a handle, a datagram id and a status. What a datagram means is defined by the layer above, such
as Chat Extension v2, which carries its messages as datagrams.

## Motivation

- A product that wants to hand something to a contact, whether to another user or to the same
  product on that user's device, has no way to reach them.
- The chat between two people is run by the host and has no room for product content.
- When the other user is not a contact yet, nothing can be sent before a chat request is
  accepted. A product has no access to the chat lifecycle, so it has no way to hold a message
  until the request is accepted.
- [Chat Extension v2](chat-modality.md) lets a product own rooms and push feed updates, but
  refuses a product that writes as the user into a room the host keeps, and a person chat is
  such a room. A product also cannot learn whether anything it sent arrived.

## Vocabulary

- **User agent (UA).** The host application of one user across their devices: it holds the
  user's keys, contacts, and runs the core.
- **Product.** A dotNS-published application that runs inside the UA under its own id, as an
  app, a widget or a worker.
- **Datagram.** One unit the backhaul carries from a UA to the other participants of a channel:
  predefined datagrams, like message content from base spec, or a product-defined payload.
- **Channel.** A set of UAs that exchange signals. A peer channel has two participants and is
  the person chat with a contact; a group channel has more.
- **Contact handle.** The opaque value a product holds for a contact. It is not a global and
  the product cannot turn it into one, thus a contact can't be tracked accross multiple products

## Requirements

- **Multiple channels.** Two UAs may exchange datagrams in more than one channel.
- **Hidden datagrams.** An outside observer cannot read the content of a datagram.
- **Channels exposed to products.** A product sends a datagram into a channel and follows its
  status.
- **Setup abstracted.** A product that sends into a channel is never involved in the setup of
  the channel.
- **Hidden identity.** A product never learns a name, an account or a statement store topic; it
  holds the contact handle and nothing else. Different products receive different handles for
  the same channel.
- **Anonymity.** That fact that two UAs have a channel is not exposed to third parties.
- **Transport only.** The semantics of a datagram, and the interfaces built on channels, are
  defined by other notions such as the chat extension.
- **Deferred delivery.** A datagram sent into a channel that is not established yet waits, and
  goes as soon as the channel is established.
- **Push notifications.** A signal may be shown in a push notification.
- **Multidevice abstraction.** The user's devices are not exposed to products. A product sends
  into a channel and the protocol delivers to every device of every participant.
- **Ordering.** Datagrams are sent in the same order the product asked.

## Approach

The design has three parts:

- How a product obtains a contact handle.
- How a channel is established and how a datagram travels in it.
- The product-defined datagram and the status of a datagram.

### Obtaining a contact handle

This RFC assumes that a product receives a contact handle from a separate source before it can send datagram to it via Backhaul. 
For example, it can be done via a contact picker of the
[contacts RFC](contacts-api.md), extended with a dotNS username search so that a person who is
not a contact yet can be chosen.

### Establishing a channel and carrying a datagram

A channel that does not exist yet is established by the UA, never by the product. To do that UA sends the chat request of the base specification.

Every datagram sent into a channel that is not established yet is kept by the UA with status
`new` and goes once the channel is. A transport, encryption, multidevice
fan-out are those of the base specification and its multidevice extension.

### API

```rust
/// Transport between user agents, seen by a product as channels and datagrams.
///
/// Every method needs a session and a host that serves the backhaul;
/// otherwise it answers `NotConnected` or `Unsupported`. 
/// There is no execution restriction: an app and a worker of the same
/// product see the same channels.
#[wire_trait(id = 27)]
#[async_trait::async_trait]
pub trait Backhaul: Send + Sync {
    /// Send one datagram into a channel. Returns the datagram id the statuses
    /// are keyed on. 
    /// `UnknownChannel` when the handle names no channel the
    /// UA holds; 
    /// `DatagramTooLarge` over the payload cap; 
    /// ChannelIsFull one needs to wait recipient to read the channel;
    #[wire(id = 1)]
    async fn send(
        &self,
        _cx: &CallContext,
        _request: HostBackhaulSendRequest,
    ) -> Result<HostBackhaulSendResponse, CallError<HostBackhaulSendError>>

    /// The events of a channel for this product: the current status of each
    /// signal it sent, the signals it received and has not acknowledged, then
    /// every later change.
    #[wire(id = 2)]
    async fn subscribe(
        &self,
        _cx: &CallContext,
        _request: HostBackhaulSubscribeRequest,
    ) -> Subscription<HostBackhaulSubscribeItem, CallError<HostBackhaulSubscribeError>>

    /// Drop received signals the product has acted on. Idempotent.
    #[wire(id = 3)]
    async fn acknowledge(
        &self,
        _cx: &CallContext,
        _request: HostBackhaulAcknowledgeRequest,
    ) -> Result<HostBackhaulAcknowledgeResponse, CallError<HostBackhaulAcknowledgeError>>
}
```

```rust
/// Opaque per product: the same channel gives two products two handles.
pub struct ChannelHandle { pub bytes: Bytes32 }

/// Unique in its channel, minted by the UA.
pub type DatagramId = String;

/// What a datagram carries. The chat variants are those of the base
/// specification's message content; `product` and the details exchange are
/// the additions of the backhaul.
pub enum DatagramContent {
    /// A message of the base specification, as the chat extension carries it.
    Chat(ChatMessageBody),
    /// A payload only the named product reads.
    Product(ProductSignal),
}

/// A product-defined signal.
pub struct ProductDatagram {
    /// The product that reads the payload. Stamped by the sending UA.
    pub product_id: ProductId,
    /// Opaque to every UA. Bounded by the payload cap.
    pub payload: Vec<u8>,
    /// A datagram this one relates to, such as the one it answers.
    pub related_to: Option<DatagramId>,
    /// One line for a push notification and for a UA that cannot draw the
    /// signal. `None` leaves the UA its own placeholder.
    pub preview: Option<String>,
}

/// Where a sent signal is. Ranks are monotonic in declaration order.
pub enum OutgoingDatagramStatus {
    /// Kept by the UA; the channel may not be established yet.
    New,
    /// Submitted to the statement store.
    Sent,
    /// Acknowledged by a device of every other participant.
    Delivered,
    /// Shown to every other participant, where their UAs send receipts.
    Seen,
    /// Will never be delivered.
    Failed,
}

/// One change in a channel.
pub enum ChannelEvent {
    /// The status of signals this product sent.
    OutgoingStatuses(Vec<(DatagramId, OutgoingDatagramStatus)>),
    /// Signals addressed to this product.
    IncomingSignals(Vec<IncomingDatagram>),
}

/// A received datagram.
pub struct IncomingDatagram {
    pub id: DatagramId,
    /// The handle of the participant that sent it, in this product's handle
    /// space.
    pub from: ContactHandle,
    pub content: DatagramContent,
    /// Milliseconds since the Unix epoch, as the sender stamped it.
    pub timestamp: u64,
}

pub struct HostBackhaulSendRequest { pub destination: ContactHandle, pub content: SignalContent }
pub struct HostBackhaulSendResponse { pub datagram_id: DatagramId }
pub struct HostBackhaulSubscribeRequest { pub channel: ChannelHandle, datagrams: Set<DatagramId> }
pub struct HostBackhaulSubscribeItem { pub event: ChannelEvent }
pub struct HostBackhaulAcknowledgeRequest { pub signal_ids: Vec<DatagramId> }
```

`Sent` is the submission of the statement; `Delivered` is the transport acknowledgement of the
base specification; `Seen` is a receipt the receiving UA sends only for product signals and only
when its user allows receipts. In a group channel `Delivered` and `Seen` mean every other
participant.