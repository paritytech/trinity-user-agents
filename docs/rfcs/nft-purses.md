---
title: "NFT Purses"
owner: "@valentunn"
status: draft
---

# RFC — NFT Purses

|                 |                                                                                                   |
| --------------- | ------------------------------------------------------------------------------------------------- |
| **Start Date**  | 2026-10-02                                                                                        |
| **Description** | A purse API for NFT items with per-item keys, idempotent chain operations, and backup recovery.  |
| **Authors**     | Valentin Sergeev                                                                                  |

## Summary

This RFC defines a host API for keeping NFT items in firewalled purses. It is based on
[RFC 0017](0017-coinage-payment.md) and changes it in four ways:

- querying and rebalancing a purse return individual item public keys;
- a cheque carries its item public keys in a cleartext part;
- every chain-exposed operation is registered under an idempotency key and observed by that key, so a product can
  recover the outcome after a restart;
- the host's obligations when restoring purses from a backup are defined.

## Motivation

RFC 0017 exposes purses as balances. Products working with NFT items need to address individual items: list them,
move a specific set of them between purses, hand a specific set over to another user, and transfer one of them to an
external key.

Purse operations settle on chain and can outlive the product session that started them. A product that reloads, or a
host that restarts, must be able to learn what happened to an operation instead of starting a second one over the same
items.

The host must also prevent the same item from being spent twice, for example by a rebalance while a cheque for that
item is in flight. This requires the host to know which items are busy, which in turn rules out letting products
build arbitrary transactions over purse items.

Finally, a reinstalled host restores purses from a backup. Products need a way to rediscover their purses, and the
RFC must state what the host is and is not obliged to recover.

## Explanation

### Design decisions

- Purse queries are paginated, since one purse can hold hundreds of items.
- `list_purses` lets a product rediscover its purses after a host reinstall.
- Chain-exposed operations are asynchronous. A call only registers the operation under an idempotency key;
  `observe_operation_status` follows it. Registering a key twice fails.
- The host tracks which items are in use, either by an active operation or because they were handed off in a cheque,
  and refuses to consume them again. This covers the keys of a received cheque too: while one operation moves an item
  from a key, whether a purse key or a cheque key, no other operation may move it, since only one move can land.
  `revoke_cheque` moves items handed off in a cheque into fresh keys of their purse.
- The host keeps every cheque it creates, and `list_cheques` returns them to the product that created them, so a
  product can recover a cheque whose response or copy it lost.
- Products cannot sign arbitrary transactions with purse items, because the host could then not track item status.
  `transfer_item` covers the one external transfer products need.
- Backup recovery restores assets only. In-use statuses and purse-to-product ownership are not guaranteed to survive,
  see [Backup recovery](#backup-recovery). A device transfer carries them, see [Device transfer](#device-transfer).

### API placement

The calls below form a separate `NftPurse` trait beside RFC 0017's `CoinPayment` trait, which is unchanged. Method
names match their `CoinPayment` counterparts where the operation is the same. As with `CoinPayment`, the
implementation prefixes the trait's types with the trait name (`NftPurseCheque`, `NftPurseStatus`, ...); this RFC
leaves the prefix out for readability.

### Purse ids and ownership

```rust
type PurseId = u32;
const MAIN_PURSE: PurseId = u32::MAX;

enum PurseOwner {
    // Purse is owned by the product
    Product(ProductId),
    // Purse is owned by the root: no product can read it without a grant or drain it without a confirmation.
    // The main purse is root-owned, and so are purses recovered without metadata
    // (see "Backup recovery").
    Root,
}
```

A purse created with `create_purse` is owned by the calling product, which uses its own purses without any check. A
purse owned by `Root` or by another product is checked in one of two ways:

- Reading: `list_purses`, `query_purse` and `create_items` require the `NftPurseRead` user-agent permission, granted
  per owner. One grant covers every purse of that owner.
- Draining: calls that move items out of the purse (`rebalance_purse`, `create_cheque`, `transfer_item` and `refund`)
  ask the user for a confirmation on every call, like `createTransaction`. Nothing is stored, so a confirmation never
  covers a later call.

```rust
enum UserAgentPermission {
    // existing variants...
    NftPurseRead { owner: PurseOwner },
}
```

A `CoinPayment` grant does not cover NFT purses, and an `NftPurseRead` grant does not cover coin purses. A grant for
`Root` does not cover any product, and a grant for one product does not cover another.

### Purse items

```rust
type ItemKey = [u8; 32];

// Logical status of an item. Not exposed to products directly; defined so that the
// calls below can refer to it. Whether the host stores it or derives it from the
// transaction graph is an implementation detail.
// Only Idle items can be consumed by an operation.
enum ItemStatus {
    // Available for operations
    Idle,
    // In use by an active operation, or handed off in a cheque.
    // Reverts to Idle if the operation fails terminally. A handed-off key stays InUse:
    // revoking the cheque moves its item to a fresh Idle key instead.
    InUse,
}
```

### Item moves

The chain gives each NFT a budget of fee-less moves (`Scarcity::MaximumMoves`), counted since its last paid
move. The host moves an NFT with no fee-less move left through a paid move. It pays the fee by claiming PGAS
into the item's key first, implicitly and without a confirmation, as
[RFC 0010](0010-allowance.md) does for product accounts. Each such claim spends one slot of the user's daily
PGAS budget.

| Call | Moves an item paid when it has |
| --- | --- |
| `rebalance_purse`, `transfer_item` | no fee-less move left |
| `refund` | at most one fee-less move left, so the sender's `revoke_cheque` stays fee-less |
| `deposit`, `revoke_cheque` | never: a sender leaves every handed-off item a fee-less move |

A move whose claim fails, for example when the user has no personhood or no claim slot left today, is
reported in `Status::Incomplete.failed` as `Unfunded`. A `deposit` or `revoke_cheque` move of an item with no
fee-less move left is reported there as `MovesExhausted`. A call over an item whose moves the host has not read from the chain yet answers
`ItemUnavailable`, and the product calls again.

### Purse management

#### Create purse

```rust
// `name` is at most 64 bytes of UTF-8. A longer name fails with GenericError.
fn create_purse(name: String) -> Result<PurseId, GenericError>;
```

#### Create items in purse

```rust
// Create `count` new keys in `purse`.
// The returned vec has exactly `count` entries.
// `count` must be in [1, 1000].
// Requires NftPurseRead { owner: owner(purse) } if owner(purse) != PurseOwner::Product(self).
fn create_items(purse: PurseId, count: u32) -> Result<Vec<ItemKey>, CreateItemsError>;

enum CreateItemsError {
    Denied,
    CountOutOfRange,
    Other(GenericError),
}
```

#### Query purse

```rust
// Return the items that are present on chain AND are Idle, i.e. the spendable items.
// A page past the end returns { has_next: false, items: [] }.
// Requires NftPurseRead { owner: owner(purse) } if owner(purse) != PurseOwner::Product(self).
fn query_purse(
    purse: PurseId,
    page: u32,
    page_size: u32,
) -> Result<PurseInfoPage, QueryPurseError>;

struct PurseInfoPage {
    has_next: bool,
    items: Vec<ItemKey>,
}

const MAX_PAGE_SIZE: u32 = 100;

enum QueryPurseError {
    Denied,
    // page_size < 1 or page_size > MAX_PAGE_SIZE
    PageSizeOutOfBounds,
    Other(GenericError),
}
```

#### List purses

```rust
// List all purses owned by `owner`.
// A product without purses gets an empty vec.
// Requires NftPurseRead { owner } if owner != PurseOwner::Product(self).
fn list_purses(owner: PurseOwner) -> Result<Vec<Purse>, ListPursesError>;

struct Purse {
    id: PurseId,
    // After backup recovery this may be chosen by the host,
    // if the host could not recover purse metadata.
    name: String,
}

enum ListPursesError {
    Denied,
    Other(GenericError),
}
```

#### Rebalance purse

```rust
// Consume `keys` from `from` and mint new keys in `to`.
// Returns once the operation is registered; follow it with `observe_operation_status(key)`.
// The items are InUse while the operation is active.
// Asks for a confirmation if owner(from) != PurseOwner::Product(self).
fn rebalance_purse(
    from: PurseId,
    to: PurseId,
    keys: Vec<ItemKey>,
    key: IdempotencyKey,
) -> Result<(), RebalancePurseError>;

enum RebalancePurseError {
    Denied,
    // `from` or `to` was not found
    PurseNotFound,
    // `keys` is empty
    NoItems,
    // Some item in `keys` was not found in `from`
    ItemNotFound,
    // Some item in `keys` is not Idle
    ItemUnavailable,
    // An operation with `key` is already registered
    OperationExists,
    Other(GenericError),
}
```

#### Operation status

`rebalance_purse`, `deposit`, `refund`, `revoke_cheque` and `transfer_item` register an operation under an
idempotency key, and `observe_operation_status` follows any of them. A deposit is registered under its cheque id, a
refund under `blake2_256("nft-purse/refund" ‖ cheque_id)` and a revoke under `blake2_256("nft-purse/revoke" ‖
cheque_id)`, each scoped to the calling product like any other key.

```rust
// Chosen by the product, scoped to it: another product's key is never visible.
// A product can derive it from the call's inputs, for example
// blake2_256(SCALE((from, to, sorted keys))) for a rebalance.
type IdempotencyKey = [u8; 32];

// Emits the status of the operation registered under `key`, and ends after a terminal value.
// An operation stays observable after it ends.
fn observe_operation_status(
    key: IdempotencyKey,
) -> Result<Subscription<Status>, ObserveOperationStatusError>;

enum ObserveOperationStatusError {
    // No operation of this product is registered under `key`
    OperationNotFound,
    Other(GenericError),
}

enum Status {
    // Emitted while neither an optimistic success nor a terminal failure is observed.
    InProgress,

    // Per-item clearing progress.
    // Emitted while at least one item is not yet cleared in a finalized block.
    Clearing {
        cleared: Vec<ClearedItem>,
    },

    // Terminal. All items are cleared in a finalized block;
    // every ClearedItem.finalized is true.
    Cleared {
        cleared: Vec<ClearedItem>,
        reference: ClearingReference,
    },

    // Terminal. All transactions are settled and some of them failed.
    Incomplete {
        cleared: Vec<ClearedItem>,
        failed: Vec<FailedItem>,
        reference: ClearingReference,
    },
}

struct FailedItem {
    // Source item, from the origin purse or from the cheque
    key: ItemKey,
    reason: FailureReason,
}

enum FailureReason {
    // Someone else moved the item first, such as the sender's revoke beating a deposit,
    // or the recipient's deposit beating a revoke
    MovedByOtherParty,
    // The wait limit passed while the item had not reached its source key, its key was locked,
    // or the host could not sign its move
    TimedOut,
    // The move needed a PGAS claim to pay its fee, and the claim failed
    Unfunded,
    // The move had to be fee-less, and the item has no fee-less move left
    MovesExhausted,
    Other,
}

struct ClearedItem {
    // Source item, from the origin purse or from the cheque
    consumed: ItemKey,
    // Destination item, in the destination purse
    minted: ItemKey,
    // Whether the transfer transaction is finalized
    finalized: bool,
}

struct ClearingReference {
    // Binary Merkle root of the SCALE-encoded `leaves`, as `binary_merkle_tree::merkle_root`
    // computes it with Blake2-256. A verifier must check the leaf count.
    root: [u8; 32],
    // Source item and the transaction that moved it, sorted by item
    leaves: Vec<(ItemKey, TransactionHash)>,
}

type TransactionHash = [u8; 32];
```

### Handing off items

```rust
type ReceiveKey = [u8; 32];
type X25519PublicKey = [u8; 32];
// Opaque cheque id
type ChequeId = [u8; 32];

enum ChequeDestination {
    // One-time ReceiveKey created by the receiver with `create_receive_key`, for
    // transmission over a channel dedicated to this transfer. The ReceiveKey is the
    // transfer identity and idempotency key; the host derives the ChequeId from it as
    // blake2_256("nft-purse/cheque-id" ‖ ReceiveKey), with the label in ASCII.
    // The payment is receiver-initiated: the receiver has to hand the ReceiveKey to
    // the sender first.
    Ephemeral(ReceiveKey),

    // Long-lived destination managed by a receiver that expects cheques encrypted
    // to `encryption_key`. The payment is sender-initiated: the receiver publishes
    // a static key and a transmission channel and monitors the channel for cheques.
    Static {
        // Recipient key for x25519 key agreement
        encryption_key: X25519PublicKey,
        // Identity and idempotency key
        cheque_id: ChequeId,
    },
}

// The part of ChequeDestination the recipient needs to find the decryption key.
enum ChequeRecipient {
    Ephemeral(ReceiveKey),
    Static,
}

struct Cheque {
    version: u8, // 1
    id: ChequeId,
    recipient: ChequeRecipient,
    items: Vec<ItemKey>,
    encrypted_secrets: Vec<u8>,
}
```

For version 1, `encrypted_secrets` is `E ‖ nonce ‖ ciphertext`:

- `E` is a fresh ephemeral X25519 public key (32 bytes), and `nonce` is 12 random bytes.
- The key is HKDF-SHA256 with no salt and empty info over the X25519 shared secret of the ephemeral secret and the
  recipient key: the `ReceiveKey` for `Ephemeral`, `encryption_key` for `Static`. A low-order recipient key is refused.
- `ciphertext` is ChaCha20-Poly1305 under that key and nonce, with no associated data, of the SCALE-encoded
  `Vec<SealedChequeItem>` holding one entry per item, in the order of `items`.

```rust
struct SealedChequeItem {
    // The item's 64-byte sr25519 secret key: the scalar, then the nonce, as schnorrkel's
    // `SecretKey::to_bytes` writes it, not the ed25519-expanded form
    secret: [u8; 64],
    // Where the item's NFT stood at its key when the cheque was created, if the host knew
    revoke_hint: Option<RevokeDetectionHint>,
}

struct RevokeDetectionHint {
    // The NFT format `value` is in. A host ignores a hint whose tag it does not know
    tag: [u8; 8],
    // At most 64 bytes. For tag `scarcity`, SCALE((instance: u64, state_nonce: u64))
    value: Vec<u8>,
}
```

A deposit that finds a key empty uses the hint to tell an NFT that has not arrived from one the sender's revoke took.

The cleartext `items` are not bound to the ciphertext, so the recipient checks that each secret derives the key listed
at its position.

On the sender side, the host associates a cheque with the product that created it with `create_cheque`. On the
receiver side, it associates a cheque with the product that deposited it with `deposit`. These associations, not purse
ownership, decide who may call `revoke_cheque` and `refund`.

#### Create one-time receive key

```rust
// Receiver side: start a ChequeDestination::Ephemeral handoff into `into`.
// Needs no grant or confirmation: receiving only adds items to a purse.
fn create_receive_key(into: PurseId) -> Result<ReceiveKey, CreateReceiveKeyError>;

enum CreateReceiveKeyError {
    PurseNotFound,
    Other(GenericError),
}
```

#### Static receive key

```rust
// Receiver side: the X25519 key a sender seals a ChequeDestination::Static cheque to,
// for the product to publish. The same for every product.
// The same key in every product identifies the user across products, so it needs the
// identity disclosure consent `get_user_id` asks for.
fn static_receive_key() -> Result<X25519PublicKey, StaticReceiveKeyError>;

enum StaticReceiveKeyError {
    // The user did not consent to disclosing their identity to the product
    PermissionDenied,
    Other(GenericError),
}
```

#### Listen for payment

```rust
// Receiver side: watch the channel of a ChequeDestination::Ephemeral payment.
// First emits OneTimePaymentItem::Channel with the channel, then
// OneTimePaymentItem::Cheque with the first cheque addressed to the key, then ends.
// The receiver hands the channel and the ReceiveKey to the sender out of band
// (deep link, QR code, ...). Only the product that created the key may listen;
// any other key answers ReceiveKeyNotFound.
fn listen_one_time_payment(key: ReceiveKey) -> Result<Subscription<OneTimePaymentItem>, ListenOneTimePaymentError>;

enum OneTimePaymentItem {
    Channel(PaymentTransmissionChannel),
    Cheque(Cheque),
}

enum ListenOneTimePaymentError {
    ReceiveKeyNotFound,
    Other(GenericError),
}

// Receiver side: watch one of the calling product's long-lived inboxes for
// ChequeDestination::Static payments. The product picks `inbox_domain` and
// publishes it with its payment instructions.
// First emits PaymentInboxItem::Channel with the channel, then the Static cheques
// already stored there as one batch, possibly empty, then each batch of new cheques.
// Never ends on its own.
fn listen_payment_inbox(inbox_domain: [u8; 32]) -> Result<Subscription<PaymentInboxItem>, ListenPaymentInboxError>;

enum PaymentInboxItem {
    Channel(PaymentTransmissionChannel),
    Cheques(Vec<Cheque>),
}

enum ListenPaymentInboxError {
    Other(GenericError),
}

enum PaymentTransmissionChannel {
    Standard {
        sss_topic: [u8; 32],
    },
}
```

The `Standard` channel is a People chain statement-store topic. Labels are ASCII:

- One-time payment: `blake2_256("nft-purse/payment-channel" ‖ ReceiveKey)`.
- Payment inbox: `blake2_256("nft-purse/payment-inbox" ‖ identity_account ‖
  blake2_256(product_id) ‖ inbox_domain)`, where `identity_account` is the receiver's
  wallet identity account, which a sender finds from the receiver's username, and
  `product_id` is the receiving product's id in UTF-8. Mixing in the product id means
  a product can only listen to its own inboxes.

A sender publishes one statement under the topic. Its data is the cheque sealed to the
key that opens it: the ReceiveKey for a one-time payment, the static receive key for an
inbox. The sealed form is the one `encrypted_secrets` uses (ephemeral X25519 public key,
12-byte nonce, then the ChaCha20-Poly1305 ciphertext and tag, under a key HKDF-SHA256
derives from the X25519 shared secret), over `SCALE(version: u8 = 0, topic: [u8; 32],
cheque: Cheque)`. The topic inside the authenticated plaintext stops a cheque copied
under another topic from counting. The cheque must fit in one statement.

A listener emits a cheque when its envelope opens, decodes exactly, carries version 0
and the watched topic, and names the expected recipient: `Ephemeral(key)` with the id
derived from the key for a one-time payment, `Static` for an inbox. Anything else on the
topic is skipped. The item secrets are not checked: `deposit` checks them, and receiving
a cheque proves nothing about its items. Every listen emits every matching cheque the
statement store still holds, including ones already deposited, so the product skips
those by cheque id; depositing one twice answers OperationExists. Senders choose the ids
of `Static` cheques, so two cheques in one inbox may share one. A dropped connection ends
a listen with `Other`, and the product listens again on the same channel.

#### Create a cheque

```rust
// Sender side: create a cheque that the product delivers to the recipient.
// Only the recipient can claim the items, but the cheque carries privacy-sensitive
// cleartext (item keys, recipient), so the transmission channel must add its own
// encryption layer.
// The items become InUse for good. `revoke_cheque` moves them into fresh keys instead.
// The cheque id is the idempotency key, scoped to the calling product: creating a second
// cheque with the same id fails with OperationExists.
// The host keeps the returned cheque, and `list_cheques` returns it again, so a product
// that gets OperationExists on a retry finds the cheque there.
// Asks for a confirmation if owner(from) != PurseOwner::Product(self).
// Refused with ItemsMovesExhausted, before any confirmation, when some item has no fee-less
// move left for the recipient's deposit. The product rebalances those items first.
fn create_cheque(
    from: PurseId,
    to: ChequeDestination,
    items: Vec<ItemKey>,
) -> Result<Cheque, CreateChequeError>;

enum CreateChequeError {
    Denied,
    PurseNotFound,
    ItemNotFound,
    ItemUnavailable,
    // `items` is empty
    NoItems,
    // This product already created a cheque with the same id
    OperationExists,
    Other(GenericError),
    // These items have no fee-less move left
    ItemsMovesExhausted(Vec<ItemKey>),
}
```

#### Revoke cheque

```rust
// Move whatever sits at the cheque's keys back into fresh keys of the purse they left,
// so the cheque's secrets no longer reach the items.
// The product must be certain the recipient will not deposit the cheque: a deposit that
// lands first keeps the items.
// Needs no confirmation: the items return to the purse they left, which the product
// was allowed to drain when it created the cheque.
// Returns once the moves are registered; follow them with `observe_operation_status`
// under blake2_256("nft-purse/revoke" ‖ cheque_id).
// Revoking again registers moves only for keys whose last move failed, for example after
// the recipient refunded; it is a no-op while every key is moving or moved.
// A cheque this product did not create is ChequeNotFound.
// A cheque whose items another operation is moving, such as a deposit of it on this
// device, is ItemsInUse.
fn revoke_cheque(cheque_id: ChequeId) -> Result<(), RevokeChequeError>;

enum RevokeChequeError {
    // This product created no cheque with this id
    ChequeNotFound,
    // Another operation is moving some of the cheque's items
    ItemsInUse,
    Other(GenericError),
}
```

Each move waits up to 30 minutes for its key to hold an NFT, and a key that holds nothing by then is reported in
`Status::Incomplete.failed` as `TimedOut`. A key the recipient emptied first is reported there as `MovedByOtherParty`
as soon as the host sees the deposit. That is the best block that includes the deposit
when the revoke's move was not submitted yet, and the finalized block otherwise. A reorg can drop a deposit seen in a
best block, and the key is then reported failed while its NFT is back at it. Revoking again moves it.

#### List cheques

```rust
// Sender side: every cheque the calling product created on this host, oldest first.
// Each comes back exactly as create_cheque returned it, so a product that lost the
// response or its own copy can deliver it again or revoke it.
// Lists a cheque whatever happened to it since: deposited, revoked or refunded.
// Needs no grant or confirmation. Another product's cheques are never listed.
fn list_cheques() -> Result<Vec<ChequeRecord>, ListChequesError>;

struct ChequeRecord {
    cheque: Cheque,
    // The purse the items left
    from: PurseId,
    // The destination create_cheque was called with
    destination: ChequeDestination,
    // Host wall clock at creation, Unix milliseconds. Informational only.
    created_at: u64,
}

enum ListChequesError {
    Other(GenericError),
}
```

#### Deposit a cheque

```rust
// Receiver side: deposit a received cheque into `to`.
// Cheque.id is the idempotency key: depositing the same cheque again fails with OperationExists.
// Depositing a cheque with the same id but different content is undefined behavior.
// Needs no grant or confirmation: receiving only adds items to a purse.
// Returns once the transfers are registered; follow them with `observe_operation_status`
// under Cheque.id.
fn deposit(what: Cheque, to: PurseId) -> Result<(), DepositError>;

enum DepositError {
    PurseNotFound,
    // `to` is not the purse the cheque's receive key was created into
    PurseMismatch,
    OperationExists,
    // Cheque.items is empty
    EmptyCheque,
    // The cheque cannot be opened or does not match `items`
    CorruptedCheque,
    // Another operation is moving some of the cheque's items
    ItemsInUse,
    Other(GenericError),
}
```

Who may deposit a cheque depends on its recipient:

- An `Ephemeral` cheque may be deposited only by the product that created its `ReceiveKey`, and only into the purse
  the key was created into. `to` naming another purse fails with `PurseMismatch`. A receive key this host does not know,
  or one another product created, fails with `CorruptedCheque`, so a product learns nothing about another product's
  receive keys.
- A `Static` cheque opens with the host's static receive key (see `static_receive_key`). Any product may deposit it into
  any purse.

A deposit fails with `ItemsInUse` while another operation moves any of the cheque's items, so the same items are
moved at most once on a host: by another product depositing the same `Static` cheque, by a deposit of it under another
id (a `Static` cheque's id is not sealed), or by a revoke of a cheque this host created. Once that operation fails, the
items can be deposited again.

`CorruptedCheque` covers a cheque whose `version` is not 1, whose `items` list a key twice, whose `id` is not the one
its `ReceiveKey` derives, whose `encrypted_secrets` do not decrypt with the recipient's key or do not decode, that holds
a different number of secrets than `items`, or whose secret at some position is not a valid secret key or does not
derive the key listed there.

A deposit does not need the items to be at the cheque's keys yet: each transfer waits up to an hour for its key to
hold an NFT, so a product does not have to wait for the sender's mint or transfer to land. A key that holds nothing by
then is reported in `Status::Incomplete.failed` as `TimedOut`. A deposit that the sender's revoke beat is reported
there as `MovedByOtherParty` within about 30 seconds of the host seeing the revoke. The host tells the revoke from an
NFT that has not arrived by the hint the sender sealed with the item's secret.

#### Refund a cheque

```rust
// Receiver side: return the items of a previously deposited cheque to the cheque's keys.
// Refused with DepositInProgress until every move of the deposit has finalized or failed.
// Refunding the same cheque again fails with OperationExists.
// Asks for a confirmation if the purse it was deposited into is not owned by PurseOwner::Product(self).
// Returns once the moves are registered; follow them with `observe_operation_status`
// under blake2_256("nft-purse/refund" ‖ cheque_id).
fn refund(what: ChequeId) -> Result<RefundResponse, RefundError>;

struct RefundResponse {
    // Items whose move back to their cheque key started
    started: Vec<ItemKey>,
    // Items the deposit brought in that were spent since, and stay
    unavailable: Vec<ItemKey>,
}

enum RefundError {
    // The user did not confirm draining the purse
    Denied,
    // This product deposited no cheque with this id
    ChequeNotFound,
    // Some move of the deposit has not finalized or failed yet
    DepositInProgress,
    OperationExists,
    // Every item the deposit brought in was spent since
    ItemUnavailable,
    Other(GenericError),
}
```

The items go back to the keys the cheque handed off, so the sender reclaims them with `revoke_cheque`.

### Transfer item

```rust
// Transfer a purse item to `destination`.
// Asks for a confirmation if owner(purse(item)) != PurseOwner::Product(self).
fn transfer_item(
    item: ItemKey,
    destination: ItemKey,
    key: IdempotencyKey,
) -> Result<(), TransferItemError>;

enum TransferItemError {
    Denied,
    // The item is not in any known purse
    ItemNotFound,
    // The item is not Idle
    ItemUnavailable,
    // An operation with `key` is already registered
    OperationExists,
    Other(GenericError),
}
```

### Backup recovery

The host's only obligation during backup recovery is to recover all assets. In addition:

- The host SHOULD allocate purses and purse items so that they can be enumerated on recovery.
- The host MAY recover purse metadata (name, owning product). A purse whose metadata is not recovered SHOULD be owned
  by `PurseOwner::Root`, and the host SHOULD give it a name of its choice.
- The host MAY recover handoff marks and the information needed to rebuild `InUse` statuses.
- The host MAY recover the cheque records `list_cheques` returns. A cheque whose record is not recovered is no longer
  listed.

Every call that reads or changes purses SHOULD wait until recovery has finished. Otherwise a product could see only some
of its purses. If the user signs out during the wait, the call returns `Denied`. `static_receive_key` and
`listen_payment_inbox` use no purse, so they do not wait.

### Device transfer

A device transfer moves the user's purses to a new phone while the old one is at hand. The old phone SHOULD send:

- every purse with its id, name and owning product;
- the highest item index of each purse under each installation. The new phone derives every key up to it and watches them;
- the items handed off in cheques. They stay `InUse` on the new phone, and `revoke_cheque` still finds them;
- the records that `list_cheques` returns.

It does not send the secrets of one-time receive keys or the history of operations. A cheque sent to a receive key of
the old phone cannot be deposited on the new one, and an operation started on the old phone cannot be observed or
refunded there. A move that is not final yet can still finish, but the new phone does not know about it. The host SHOULD
warn the user about such moves before the transfer.

Purses belong to one active phone at a time:

- Once the user confirms the transfer, purse calls on the old phone wait. Its purses then cannot change after their data
  was read. If the transfer fails, the calls continue.
- Purse calls on the new phone wait until it is the active one and has finished backup recovery. Recovery finds the NFTs
  that the purses hold.
- A phone that becomes active again runs backup recovery again, because the other phone can have received NFTs since.

When both phones have a purse with the same id, the new phone keeps the received name and owner. If the received purse has
no owner, the new phone keeps its own name and owner.

## Drawbacks

- Products cannot sign arbitrary transactions with purse items. Any external use of an item beyond `transfer_item`
  needs a new host call.
- `revoke_cheque` relies on the product's claim that the recipient never saw the cheque. A wrong claim lets both
  sides attempt to claim the same items; the mandatory key rotation limits but does not remove that race.
- Since `InUse` statuses may be lost on backup recovery, items handed off in an undeposited cheque come back as `Idle`
  and can be spent again by the sender, racing the recipient's deposit. A device transfer keeps those statuses.
- Recovered purses without metadata become root-owned, so the product that created them loses default access and has
  to go through the permission flow.
- A paid move spends one of the user's daily PGAS claim slots without asking. A user without personhood cannot move an
  NFT that has no fee-less move left.
- `create_cheque` refuses items with no fee-less move left, so sending one takes a `rebalance_purse` that has landed
  first.

## Testing, Security, and Privacy

- Products never see item secrets. Secrets leave the host only inside `Cheque.encrypted_secrets`.
- The host stores every cheque it creates, including `encrypted_secrets`, which stay sealed to the recipient.
- A cheque's cleartext part links item keys and, for `Ephemeral`, the receive key. Products must transmit cheques
  over an encrypted channel.
- A paid move's PGAS claim names the item key on chain, as the target of `Pgas::claim_pgas`. The claim's ring proof
  keeps the person who claimed anonymous.

## Prior Art and References

- [RFC 0017: Coinage Payment User Agent API](0017-coinage-payment.md), which this RFC is based on.
- [RFC 0002: Permission Model for Host API](0002-permission-model.md).

## Future Directions

- A device transfer could also carry one-time receive keys and the history of operations.
- Showing the fee of a paid move, which needs a fee estimate and a field in `Status`.
- `create_cheque` moving items with no fee-less move left into fresh keys itself, instead of refusing them.
