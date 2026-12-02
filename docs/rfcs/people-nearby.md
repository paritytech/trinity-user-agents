---
title: "Connecting people nearby: sessions over Bluetooth and NFC"
owner: "@wsteves"
status: draft
---

# RFC — Connecting people nearby: sessions over Bluetooth and NFC

> This RFC likely needs to be split into `Nearby`, `Files` and `Transfer`. The three are kept together until initial
> feedback as the case for each is clearest next to the others.

## Summary

Two people who are physically together, each with the same product open on a phone, can meet through their hosts over
Bluetooth or by an NFC tap. A nearby session is a connection between the same product on two phones that both users
confirmed, lasting while both keep the product on screen. Each product gets an opaque handle for the other person that
is valid for that nearby session, and can send small messages and files to the other person's copy of the product. Three
traits carry this: `Nearby`, `Files` and `Transfer`.

## Motivation

Two people standing together have to leave a product or type identifiers to do anything together in it. To pay, one
shows a QR code and the other scans it. To become contacts, one types the other's username. To pass a photo, they leave
the product. The phones can already reach each other over Bluetooth, the local network and NFC.

A product cannot do this itself, even with the `Bluetooth` and `NFC` grants [RFC 0002](0002-permission-model.md)
defines. A page in the hosts' web views cannot advertise over Bluetooth or present a tap, it cannot prove a username,
and every product would have its own discovery, authentication and encryption to get wrong. A product can read a file
with a file input, but that loads the bytes into the page, where a file of more than a few megabytes does not fit
through the product link, and it cannot save into the photo library.

### Requirements

1. **Unnamed.** The host gives a product no name or account for another person.
2. **Mutual.** Nothing from another person reaches a product until this user has confirmed that person in host UI.
3. **Authenticated.** A host learns another person's name only after proving its own, and shows a name only once it
   is proved.
4. **Local.** A nearby session, its messages and its files travel between the two phones, with no relay and no server.
5. **Optional.** A host without radios answers `Unsupported` and every product keeps working.

## Approach

A nearby session exists only while both products are on screen and the two phones hold a Bluetooth connection. Receiving
while a product is closed and hosts that are not phones are out of scope.

### Nearby session

```ts
// Tom: willing to be met while this screen is open.
from(truapi.nearby.visibleSubscribe()).subscribe((session) => greet(session.person));

// Sam: pick someone who is here, or tap their phone.
const met = await truapi.nearby.pick({ hint: "Choose who to drop files to" });
if (met.isOk() && met.value.outcome.tag === "Met") send(met.value.outcome.value.person);
```

The two screens the hosts draw:

```
 Sam's phone                             Tom's phone
+--------------------------------+      +--------------------------------+
| People nearby for drop.dot     |      | sam.dot wants to connect       |
| Choose who to drop files to    |      | in drop.dot                    |
|                                |      |                                |
|  (o) tom.dot                   | ---> |   [ Decline ]     [ Allow ]    |
|  ( ) omar.dot                  |      |                                |
| or hold your phones together   |      |                                |
+--------------------------------+      +--------------------------------+
   pick answers Met { person }    <---    visible_subscribe yields person
```

```rust
pub trait Nearby: Send + Sync {
    /// The host shows who is here, with a hint that follows the scanner's hint rules. The user picks one person or taps
    /// their phone, that person confirms, and the answer is `Met { person }`, `Dismissed` or `Declined`. `person` is 32
    /// opaque bytes, valid until the nearby session ends.
    async fn pick(&self, cx: &CallContext, request: HostNearbyPickRequest)
        -> Result<HostNearbyPickResponse, CallError<HostNearbyPickError>>;
    /// While open, lets pickers of this product find this user, and yields the `person` of each nearby session the user
    /// allowed.
    async fn visible_subscribe(&self, cx: &CallContext)
        -> Subscription<HostNearbyVisibleSubscribeItem, CallError<HostNearbyVisibleSubscribeError>>;
    /// Ends when the nearby session with `person` does, and yields nothing before that.
    async fn session_subscribe(&self, cx: &CallContext, request: HostNearbySessionSubscribeRequest)
        -> Subscription<HostNearbySessionSubscribeItem, CallError<HostNearbySessionSubscribeError>>;
    /// One payload of at most 2,048 bytes to the other copy of the product. Answers once the other host has it.
    async fn send(&self, cx: &CallContext, request: HostNearbySendRequest)
        -> Result<HostNearbySendResponse, CallError<HostNearbySendError>>;
    /// Each payload from a person this user has a nearby session with, once, with a message id that is unique within
    /// its nearby session and the sender's `person`. A payload that arrives before the product subscribes is held, at
    /// most 16 per nearby session, until it does or the nearby session ends.
    async fn messages_subscribe(&self, cx: &CallContext)
        -> Subscription<HostNearbyMessagesSubscribeItem, CallError<HostNearbyMessagesSubscribeError>>;
}
```

- The host draws the picker and the confirmation, as it draws the [scanner](host-scanner.md) viewfinder. Only an App
  or a Widget on screen may call `Nearby`. A Worker may not, even after a tap.
- **Bluetooth finds people and carries the nearby session.** A visible host advertises over Bluetooth Low Energy an
  identifier that changes, not a name, and the picking host connects to it. Around each change it advertises both, so
  a picker whose clock is a little off still finds it. The nearby session, its messages and its files run over that
  connection.
- **A tap selects a person without the list.** While one user is visible and the other has the picker open, an Android
  phone presents an NFC tag holding a one-time value and what the other needs to open the Bluetooth connection, and the
  other reads it. An iPhone reads from a button on the picker that opens the iOS scan sheet. The tap replaces finding
  the person in the list and nothing else: the proof and the confirmation follow as for a pick.
- **Each host proves its user.** A picking host first proves its own user's identity account, and only then does the
  visible host answer with its own, proved the same way. Each sends a fresh key for the nearby session and authenticates
  the exchange (both fresh keys, both accounts and the product) with the chat key registered for its account on Asset
  Hub, under a context of its own so a proof cannot pass as a chat message. The name a host shows comes from the same
  chain record, so nobody declares their own name. No account signs and no prompt is shown. The nearby session's secret
  comes from the two fresh keys, so a recorded nearby session cannot be read later and one secret opens no other.
- The confirmation waits 30 seconds (to be confirmed), and an unanswered one answers `Declined`. After a decline the visible host answers
  further requests from that person `Declined` without showing them, while this `visible_subscribe` is open.
- Messages and transfers are sealed and authenticated under that secret and bound to the product, so nobody else can
  send into a nearby session or move a message to another product.
- A host reads a person's chat key from the chain the first time and keeps it, so meeting someone again needs no
  network. It reads the key again whenever it is online.
- The handle is per nearby session and per product. It is not a Contacts handle: it resolves only on this host, and
  stops resolving when either product leaves the screen, the connection drops, or either host restarts. A host holds at
  most 8 nearby sessions per product, and a visible host that holds 8 answers a picker `Declined`.
- `send` and `messages_subscribe` carry what the two copies of a product tell each other, such as an invoice and a
  receipt. The open [invites RFC (#273)](https://github.com/paritytech/trinity-user-agents/pull/273) proposes the same
  pair addressed by username and delivered at any time, and the two should share an envelope if both land.
- Cancelling `pick` closes the picker, and ending `visible_subscribe` stops advertising and presenting at once
  ([Request cancellation](request-cancellation.md)).

### Files and Transfer

```ts
// Sam, with the `person` that `nearby.pick` answered. Illustrative: `toHex` is the product's own helper.
const picked = await truapi.files.pick({ kinds: ["Image"], multiple: true });
assert(picked.isOk() && picked.value.outcome.tag === "Picked", "files.pick failed:", picked);
const transferId = { bytes: toHex(crypto.getRandomValues(new Uint8Array(32))) };
await truapi.transfer.send({ transferId, to: person, files: picked.value.outcome.value.files.map((f) => f.handle) });

// Tom.
from(truapi.transfer.incomingSubscribe()).subscribe(async (offer) => {
  await truapi.transfer.accept({ transferId: offer.transferId });
  from(truapi.transfer.statusSubscribe({ request: { transferId: offer.transferId } })).subscribe(async (status) => {
    if (status.state !== "Done") return;
    const files = offer.files.map((f) => f.handle);
    await truapi.files.save({ source: { tag: "Handles", value: { files } }, destination: "Photos" });
  });
});
```

```rust
pub trait Files: Send + Sync {
    /// The host's file picker. Answers `Picked { files }` with at most 64 files, or `Dismissed`. Each file is a handle
    /// with its name, MIME type and size.
    async fn pick(&self, cx: &CallContext, request: HostFilesPickRequest)
        -> Result<HostFilesPickResponse, CallError<HostFilesPickError>>;
    /// Saves 1 to 64 handles, or at most 4 MiB of bytes the product made, to `Photos` or `Files` in one host screen.
    /// Answers `Saved` once every file is saved, or `Dismissed`.
    async fn save(&self, cx: &CallContext, request: HostFilesSaveRequest)
        -> Result<HostFilesSaveResponse, CallError<HostFilesSaveError>>;
}

pub trait Transfer: Send + Sync {
    /// Offers 1 to 64 file handles to a person this user has a nearby session with, under a 32-byte id the product
    /// provides. Answers once both hosts hold the offer. Nothing moves until the other side accepts.
    async fn send(&self, cx: &CallContext, request: HostTransferSendRequest)
        -> Result<HostTransferSendResponse, CallError<HostTransferSendError>>;
    /// Follows one transfer: bytes done and `Offered`, `Sending`, `Done`, `Declined`, `Cancelled` or `Failed`. Yields
    /// the current state first and ends after any of the last four. Ending it does not stop the transfer.
    async fn status_subscribe(&self, cx: &CallContext, request: HostTransferStatusSubscribeRequest)
        -> Subscription<HostTransferStatusSubscribeItem, CallError<HostTransferStatusSubscribeError>>;
    /// Stops a transfer this side started or accepted. The other side ends `Failed`.
    async fn cancel(&self, cx: &CallContext, request: HostTransferCancelRequest)
        -> Result<HostTransferCancelResponse, CallError<HostTransferCancelError>>;
    /// Each offer from a person this user has a nearby session with: its id, the sender's `person`, and each file's
    /// handle, name, MIME type and size. An offer that arrives before the product subscribes is held as a message is.
    async fn incoming_subscribe(&self, cx: &CallContext)
        -> Subscription<HostTransferIncomingSubscribeItem, CallError<HostTransferIncomingSubscribeError>>;
    /// Takes an offer. The bytes then move, and the handles become readable by `files.save` once it is `Done`.
    async fn accept(&self, cx: &CallContext, request: HostTransferAcceptRequest)
        -> Result<HostTransferAcceptResponse, CallError<HostTransferAcceptError>>;
    /// Refuses an offer. Both sides end `Declined`.
    async fn decline(&self, cx: &CallContext, request: HostTransferDeclineRequest)
        -> Result<HostTransferDeclineResponse, CallError<HostTransferDeclineError>>;
}
```

- `pick` and `save` are host screens, and the core checks every file a host answers, so a malformed name or type
  never reaches a product. Pointing the picker at a file is the consent. A product stays on screen for the visibility
  rule while a host screen it opened is in front.
- Bytes travel in sealed chunks, each checked against a hash the offer names, over the nearby session's Bluetooth
  connection. Bluetooth carries a photo in minutes and not a video, so a transfer over it has a size limit.
- Above that limit the two hosts move the same sealed chunks over the Wi-Fi network both phones are on, agreed over
  Bluetooth. The nearby session, its secret and its lifetime are unchanged, and a transfer is at most 256 MiB (to be
  confirmed).
- A transfer is all or nothing: the other side accepts or declines the whole offer, and a transfer that does not reach
  `Done` delivers no file. A nearby session holds at most 4 open transfers from each side, and a host holds at most 512
  MiB of unsaved received files per product.
- A transfer id is unique per product on each host, so a host refuses an offer whose id it already holds. A finished
  transfer stays readable by `status_subscribe` until its nearby session ends.
- A received file the product has not saved is dropped when the nearby session ends. A saved file stays.
- A host restart ends every nearby session and transfer. `status_subscribe` then answers `TransferNotFound`, and the
  sending product cannot tell whether the files arrived. Nothing is restored after account recovery.
- Files shared into a product from outside are left to the
  [Input modality (#634)](https://github.com/paritytech/trinity-user-agents/pull/634).

### Answers

What a call answers when it cannot proceed, apart from `Unsupported` on a host without the trait:

| Answer | Calls | Meaning |
| --- | --- | --- |
| `NotVisible` | Every call | The caller is not an App or Widget on screen. |
| `Busy` | `pick` (both), `save` | Another picker, save sheet or scan is open. |
| `NotConnected` | All of `Nearby` and `Transfer` | Nobody is signed in. |
| `NoUsername` | `nearby.pick`, `visible_subscribe` | The user has no username with a usable chat key to prove. |
| `PermissionDenied` | `nearby.pick`, `visible_subscribe`, `save` | The user refused nearby visibility, or refused the host the save destination. |
| `TooManySessions` | `nearby.pick` | This product already holds 8 nearby sessions. |
| `RadioUnavailable` | `nearby.pick`, `visible_subscribe` | Bluetooth is off, or the OS refused the host application. |
| `SessionNotFound` | `session_subscribe`, `nearby.send`, `transfer.send` | The nearby session with the person has ended. |
| `FileNotFound` | `save`, `transfer.send` | A handle this host did not issue, or no longer holds. |
| `TooLarge { max }` | `nearby.send`, `save`, `transfer.send` | Past the limit. A transfer within 256 MiB that is too large for the carrier the two phones have ends `Failed`. |
| `PeerNotReading` | `nearby.send`, `transfer.send` | The other host already holds 16 unread messages or offers for the product. |
| `AlreadyExists` | `transfer.send` | The transfer id is in use on either phone. |
| `TooManyTransfers` | `transfer.send` | This side already has 4 open transfers in the nearby session. |
| `TransferNotFound` | `status_subscribe`, `cancel`, `accept`, `decline` | No transfer of this id in a live nearby session, or for `accept` and `decline` no unanswered offer. |
| `InvalidRequest { reason }` | Any | The request broke a stated rule; nothing was shown. |

### Permissions and hosts

What the user is asked:

| Call | Asks the user |
| --- | --- |
| `nearby.pick`, `visible_subscribe` | **Nearby visibility**, once per product: "let people near you who use this product see your username while this is open" |
| Being met | The host's confirmation, once per nearby session |
| Everything else | Nothing further; the nearby session is the consent |

Both calls ask, because both name the user to other hosts: a picking host proves its user's identity to each visible
host in range in order to list them. Nearby visibility is a product-scoped decision stored like any RFC 0002 decision,
and the host shows an indicator while the user is visible or picking. The product is granted neither `Bluetooth` nor
`NFC`: it never touches a radio, as a scanning product never touches the camera. The OS also asks once per host
application: Bluetooth, Local Network on iOS, Nearby devices on Android, and adding to Photos.

What each phone can do, by platform rule:

| | iPhone | Android |
| --- | --- | --- |
| Find, meet and send over Bluetooth | Yes | Yes |
| Read a tap | Yes, through the iOS scan sheet | Yes |
| Present a tap | No | Yes |

Apple grants host card emulation only in the European Economic Area and for uses such as payments, keys and tickets, so
an iPhone and an Android phone tap with the Android phone presenting, and two iPhones meet over Bluetooth.

Bluetooth and NFC sit behind an optional host extension that both phone hosts have to write. A web, desktop or CLI host
answers `Nearby` and `Transfer` with `Unsupported`, and may serve `Files`. The test host serves all three over a
loopback, so a product can test a nearby session without two phones. The wire trait ids are the next free ones at merge.

### Uses

What each in-person use is built from, and what it still needs:

| In person | Built from | Missing |
| --- | --- | --- |
| Drop files and photos | `files.pick`, `nearby.pick`, `transfer.send` | Nothing |
| Hand over an NFT | The two products exchange a receive key and a cheque as messages, using the NFT purse API | Not atomic: the sender can revoke before the deposit settles |
| Pay with Coinage | The payee's product sends a receivable and amount; the payer's product creates the cheque and sends it back | The core serving [RFC 0017](0017-coinage-payment.md), and a cheque that fits one message |
| Add a contact | The host offers "add to contacts" on its picker and its confirmation sheet | A host feature; no product API |

Paying by tapping a terminal or a tag, with no nearby session, also needs RFC 0017 to define a canonical invoice
encoding, so a host can read an invoice from a tag without the product that made it.

## Trade-offs

- A product cannot draw its own list of people nearby. It gets a picker and a handle, which keeps the host from
  naming anyone to a product.
- Both people need the product open. Reaching someone who is not looking is left to the invites RFC.
- The first nearby session with a person needs a network connection to read their chat key.
- A person whose chain record holds no X25519 chat key cannot meet anyone. About 5% of records sampled on Paseo Next
  hold an older key type.
- Bluetooth is slow, so large files wait for a shared Wi-Fi network (to be confirmed).
- The picker proves to each visible host before listing it, and a phone holds only a handful of Bluetooth connections
  at once, so a crowded room lists slowly.
- The proof shows who a host acts for, not where it is. A device relaying between two phones extends their range and
  reads nothing.
- Opening the picker names the user to every visible host in range, not only to the person picked. A person who proves
  their own name learns the names of the visible people around them, and anyone who knows a product can tell that
  someone nearby has it open.
- Considered and dropped:
  - Returning usernames and identity accounts to the product. They are global identifiers two products can join on.
  - A raw Bluetooth or NFC API. Each product would rebuild discovery, authentication and encryption.
  - A byte stream on `Nearby` in place of `Files` and `Transfer`. Every byte would cross the product link twice and sit
    in page memory on both phones, which rules out a video, and the receiving product still could not save into the
    photo library.

## Open questions

- The exact proof and key agreement. [RFC 0022](0022-account-derivations.md) names the `chat` key for device
  authentication in chat requests and defers encryption to a separate RFC, which should define both. RFC 0022 says P-256
  where the chain carries an X25519 key, and a paired host holds the same private key.
- Whether reusing the chat key for this proof is acceptable, given its separate context.
- Where a host reads a chat key. It is the `AccountNames` record on Asset Hub today, which the dotNS contracts are
  planned to replace.
- Whether nearby visibility is a new RFC 0002 device permission or a decision of its own.
- The size limit over Bluetooth, to be set from measured throughput between iOS and Android.
- Whether an iPhone reliably reads a tap an Android phone presents, to be confirmed on devices.
- Whether Wi-Fi Aware can carry large files with no shared network. iOS 26 pairs it through a system screen, and
  pairing an iPhone with an Android phone is unproven.
- Whether a contact picked with `contacts.pick` should become a valid `Transfer` recipient, which would amend the
  Contacts API and needs delivery outside a nearby session.
