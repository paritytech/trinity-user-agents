---
title: "Durable transactions for products"
owner: "@valentunn"
status: draft
---

# RFC: Durable transactions for products

|                 |                                                                                                                         |
| --------------- | ----------------------------------------------------------------------------------------------------------------------- |
| **Start Date**  | 2026-12-02                                                                                                              |
| **Description** | TrUAPI calls that let a product hand transactions to the host's durability engine, which signs, retries and tracks them. |
| **Authors**     | Valentin Sergeev                                                                                                        |

## Summary

The core follows its own transactions to a proven verdict through the
[transaction durability engine](../design/transaction-durability-engine.md),
across crashes and dropped connections, and retries the ones that failed. This
RFC opens that engine to products through two new `Signing` calls.
`create_and_submit_transaction` takes a call with its origin, and the host
builds, signs, broadcasts and retries each attempt. It confirms the call as
`create_transaction` does. `submit_transaction` takes a transaction the
product already signed, and the host broadcasts and tracks it without
retrying or prompting. Three more calls let the product read and follow its
groups.

## Motivation

A product that submits a transaction today calls `signing.createTransaction`
and `chain.broadcastTransaction`, then watches the broadcast itself. The watch
ends when the connection drops, the page closes or the phone suspends the app.
The product then cannot tell whether the transaction took effect. It cannot
retry safely either, because the first copy may still be included.

The tracking issue,
[trinity-user-agents#1818](https://github.com/paritytech/trinity-user-agents/issues/1818),
records the need. Jollity needs reliable submission for R2, and each product
sets its own limits on attempts and time.

The core already solves this for NFT transfers and PGAS claims. Its engine
proves every terminal status, by inclusion or by absence within the mortality
window, keeps tracking across restarts and runs in the background on mobile.
A product cannot reach any of it.

Requirements:

- **Survives restarts.** A product registers a transaction once and learns its
  final outcome, even if the product closes or the app restarts in between.
- **Product-chosen retries.** For a call it hands over through
  `create_and_submit_transaction`, a product chooses
  which failures the host retries, the maximum number of retries, and a
  deadline.
- **Single effect.** At most one attempt of a transaction takes effect.
- **No product code.** No product code runs while the host retries or tracks.
  A product cannot block the host, drain the battery in the background, or
  retry more often than the host allows.
- **One confirmation.** The user confirms a call once, through the host's
  prompt or an RFC 0010 `AutoSigning` grant. Retries do not prompt.
- **No secrets.** A product never receives a secret key or any other key
  material. The host signs every attempt it builds.
- **Isolation.** A product sees only its own groups.

## Explanation

### Design decisions

- The host retries only a transaction it builds and signs itself. Retrying a
  transaction the product signed would mean re-signing a call the host did
  not build, which needs the product's signature verified and the product's
  extensions trusted.
- So a product that wants retries hands over the call and its origin, and the
  host builds every attempt. A product that wants no retries signs through
  `create_transaction` and hands over the signed transaction, which the host
  only tracks.
- The two behaviors are two calls, because their permission models differ.
  `create_and_submit_transaction` signs, so it confirms the call as
  `create_transaction` does for the same account: without a prompt when an
  `AutoSigning` grant covers the account, and through the user otherwise.
  `submit_transaction` signs nothing, so it never prompts.
- The user confirms a call once, and that confirmation covers its retries.
  The user confirms a logical operation, not one signed transaction.
- A pairing host serves `create_and_submit_transaction` only when an
  `AutoSigning` grant covers the origin. Without the grant it holds no key,
  and each retry would prompt on the signing host.
- Neither call needs a remote permission, `ChainSubmit` included.
- `create_and_submit_transaction` carries no origin-independent extensions,
  such as the asset that pays the fee or a tip. The host sets every extension
  itself.
- `TransactionOrigin` has one variant in this RFC, `ProductAccount`.
- The host never retries a `DispatchFailed` attempt. The fee is paid and the
  call ran, so to avoid repeated draining, the retry is always aborted.
- One call submits one transaction. A product adds more transactions to a
  group with more calls.
- A product names a transaction by its group and key. The pair is the
  transaction's idempotency key, and registering it twice fails.

### Overview

```mermaid
sequenceDiagram
    participant P as Product
    participant H as Host
    participant C as Chain
    P->>H: signing.createAndSubmitTransaction(name, origin, callData, retryRules)
    H->>H: confirmation prompt or AutoSigning
    H-->>P: Ok
    H->>C: attempt 1, built and signed by the host
    C-->>H: expired or rejected
    H->>C: attempt 2, with a new era and nonce
    P->>H: signing.observeGroup(group)
    H-->>P: statuses and attempt counts
```

### API placement

The calls join the `Signing` trait, trait id 13, after its existing methods,
which take wire ids 0 to 7. The new calls take wire ids 8 to 12. In TypeScript
they are `truapi.signing.createAndSubmitTransaction`, `submitTransaction`,
`queryGroup`, `observeGroup` and `listGroups`.

### Origin

```rust
// What authorizes every attempt of a call, and so which extensions the host
// sets on it.
// New origins are appended as variants under a new request version, and a
// host that does not know a variant refuses it.
enum TransactionOrigin {
    // Signed by a product account of the caller.
    ProductAccount(ProductAccountId),
}
```

RFC 0020 rejected `enum Signer { Product, Legacy }` in favor of a type
parameter over signers. This RFC uses an enum because the origins expected
next have no signer. A proof extension authorizes an `AsPersonWithProof`
transaction, and the host builds a new proof for each attempt.

### Create and submit

```rust
// Build, sign and broadcast a call for `origin`, register it under the
// caller's group and key, and retry it under `retry_rules`, across restarts.
// Confirms the call as create_transaction does for the same account. The host
// stores nothing and broadcasts nothing unless every check passes (see
// "Validation").
#[wire(id = 8)]
fn create_and_submit_transaction(
    request: HostCreateAndSubmitTransactionRequest,
) -> Result<(), HostCreateAndSubmitTransactionError>;

struct HostCreateAndSubmitTransactionRequest {
    name: DurableTransactionName,
    origin: TransactionOrigin,
    // Chain the transaction executes on
    genesis_hash: [u8; 32],
    // SCALE-encoded call of the chain
    call_data: Vec<u8>,
    retry_rules: RetryRules,
}

struct DurableTransactionName {
    // The caller's name for transactions it reads together.
    // At most 64 bytes of UTF-8, without "/".
    group: String,
    // The caller's name for this transaction within `group`. Unique per
    // product across chains. At most 64 bytes of UTF-8, without "/".
    key: String,
}

struct RetryRules {
    // Attempts after the first one. A transaction without retries goes
    // through submit_transaction.
    max_retries: NonZeroU8,
    // Unix time in milliseconds. The host builds no attempt after it.
    deadline: Option<u64>,
    retry_on: RetryableFailures,
}

// DispatchFailed is never retried.
struct RetryableFailures {
    // The era ended and no block included the attempt. Nothing took effect
    // and nobody paid a fee.
    expired: bool,
    // The node refused the attempt. The next attempt takes a fresh nonce, which
    // fixes a stale one. An invalid call is retried until max_retries.
    rejected: bool,
}

enum HostCreateAndSubmitTransactionError {
    // No user is signed in
    PermissionDenied,
    // The user declined the call
    Rejected,
    // The host does not track transactions on this chain
    UnsupportedChain,
    // The chain stayed unreachable, so the host could not decode the call.
    // Nothing was registered.
    ChainUnavailable { reason: String },
    // The call does not decode against the chain's metadata
    FailedToDecode,
    // A pairing host serves this call only under an AutoSigning grant that
    // covers the origin, and none does
    RetriesNeedAutoSigning,
    // The caller already used this key in this group
    AlreadySubmitted,
    // `reason` names the field and the expected shape
    InvalidRequest { reason: String },
    // The product has as many live transactions as the host allows
    TooManyLiveTransactions { limit: u32 },
    Unknown { reason: String },
}
```

### Submit a signed transaction

```rust
// Register a transaction the product signed, for example through
// create_transaction, under the caller's group and key. The host broadcasts
// it and tracks it to a verdict across restarts, and never retries it. Does
// not prompt.
#[wire(id = 9)]
fn submit_transaction(
    request: HostSubmitTransactionRequest,
) -> Result<(), HostSubmitTransactionError>;

struct HostSubmitTransactionRequest {
    name: DurableTransactionName,
    // Chain the transaction executes on
    genesis_hash: [u8; 32],
    // The signed transaction
    transaction: Vec<u8>,
}

enum HostSubmitTransactionError {
    // No user is signed in
    PermissionDenied,
    // The host does not track transactions on this chain
    UnsupportedChain,
    // The bytes do not decode as a transaction of the chain
    FailedToDecode,
    // The transaction is immortal. The host proves a failure by the era
    // running out, so it never reaches a verdict on one that cannot expire.
    ImmortalTransaction,
    // The caller already used this key in this group, or the host already
    // tracks this transaction
    AlreadySubmitted,
    // `reason` names the field and the expected shape
    InvalidRequest { reason: String },
    // The product has as many live transactions as the host allows
    TooManyLiveTransactions { limit: u32 },
    Unknown { reason: String },
}
```

A product that does not know whether its call reached the host, for example
after a reload, calls again with the same group and key. It gets
`AlreadySubmitted` instead of a second transaction.

### Validation

The host decodes the request against the metadata of the chain that
`genesis_hash` names. It runs the checks both calls share, then the checks of
the call. The first failing check decides the error.

```rust
// Both calls
// 1. The group and key pair is unused.                    AlreadySubmitted
// 2. The product has fewer live transactions than the
//    limit.                                               TooManyLiveTransactions

// create_and_submit_transaction
// 3. `call_data` decodes as a call of the chain.          FailedToDecode
// 4. `retry_rules` fit the limits.                        InvalidRequest
// 5. On a pairing host, an AutoSigning grant covers
//    the origin.                                          RetriesNeedAutoSigning
// 6. The user confirms the call, unless an AutoSigning
//    grant covers the origin.                             Rejected

// submit_transaction
// 3. The bytes decode as a transaction of the chain.      FailedToDecode
// 4. The era is mortal.                                   ImmortalTransaction
// 5. No transaction of any product with the same hash
//    is live.                                             AlreadySubmitted
```

The hash check keeps one signed transaction to one registration. Two products
that register the same bytes would otherwise read two verdicts of one
extrinsic.

### Retries

The host builds every attempt of a call itself:

- The call is the submitted `call_data`.
- The origin decides the origin's extensions. For `ProductAccount`, the host
  signs with the product account's key and takes the account's next nonce.
- Each attempt gets a mortal era born at the current best block, and the
  genesis hash and runtime versions at that block.
- The host's defaults fill every other extension. The fee is paid in the
  chain's native token, with no tip.

The host builds a new attempt only once the previous one is proven unable to
take effect, and only for a failure the product chose to retry. That keeps
the single-effect requirement.

### Reading a group

```rust
// The status of every transaction in one of the caller's groups.
#[wire(id = 10)]
fn query_group(
    request: HostDurableGroupRequest,
) -> Result<DurableGroup, HostDurableGroupError>;

// query_group, emitted again after every change. An error ends the
// subscription, for example GroupNotFound before the first item.
#[wire(id = 11)]
fn observe_group(
    request: HostDurableGroupRequest,
) -> Subscription<DurableGroup, HostDurableGroupError>;

// The caller's group names, in the order of each group's first transaction.
#[wire(id = 12)]
fn list_groups() -> Result<Vec<String>, HostDurableListError>;

struct HostDurableGroupRequest {
    group: String,
}

struct DurableGroup {
    // In registration order
    transactions: Vec<DurableTransactionState>,
}

struct DurableTransactionState {
    key: String,
    status: DurableTransactionStatus,
    // Attempts so far. Always 1 for a signed transaction.
    attempts: u32,
    // Hash of the latest attempt's extrinsic. None until the host builds the
    // first attempt of a call.
    tx_hash: Option<[u8; 32]>,
}

enum DurableTransactionStatus {
    // No verdict yet. The latest attempt is submitted with no evidence either
    // way, or the host is building an attempt. A failure the host retries
    // keeps the transaction here.
    Pending,
    // The latest attempt took effect at a block that is not finalized.
    // Returns to Pending when a reorg removes the block.
    InBestBlock { block_hash: [u8; 32], block_number: u64 },
    // Terminal. Took effect at a finalized block.
    Finalized { block_hash: Option<[u8; 32]>, block_number: Option<u64> },
    // Terminal. Can no longer take effect.
    Failed(DurableTransactionFailure),
}

enum DurableTransactionFailure {
    Expired,
    DispatchFailed,
    Rejected,
    // The host built no further attempt of a call. The attempts or the
    // deadline ran out, the origin's account is no longer available, the
    // AutoSigning grant a pairing host retries under is gone, for example
    // after the user signed out, or the host
    // could not build the call, for example after a runtime upgrade changed
    // its encoding.
    Abandoned,
}

enum HostDurableGroupError {
    // The caller has no group with this name
    GroupNotFound,
    Unknown { reason: String },
}
```

Every terminal status is proven. A success the host finds after a restart or
a dropped connection shows up only once its block is finalized, not at the
best block.

A product that broadcasts its signed transaction itself, through
`broadcastTransaction`, does not break the single-effect requirement. Both
broadcasts carry the same extrinsic, and the chain includes it at most once.

### Limits that protect the user

```rust
// The same on every host, so a product can rely on them.
const PRODUCT_DURABILITY_LIMITS: ProductDurabilityLimits = ProductDurabilityLimits {
    // Larger values fail with InvalidRequest
    max_retries: 4,
    // How far ahead `deadline` may be, 6 hours. Later deadlines fail with
    // InvalidRequest.
    max_deadline_ahead_ms: 6 * 60 * 60 * 1000,
    // Live means not terminal. More fail with TooManyLiveTransactions.
    max_live_transactions_per_product: 16,
};
```

The host spaces attempts out, and no product setting shortens that delay. A
product cannot raise a limit in this RFC. "Future directions" lists how it
could ask for more.

### Background execution and lifecycle

On iOS and Android the host tracks and retries product transactions from a
background worker while the product, or the whole app, is closed. The product
reads the result through `query_group` or `observe_group` the next time it
runs.

The host keeps a product's groups until the user resets or removes the
product. A product has no call to delete a group.

### Where the calls are served

iOS, Android and the CLI host serve the five calls. Hosts without the
durability engine answer each of them with `unavailable`. Today that is the
web host, and so dotli, until
[trinity-user-agents#2250](https://github.com/paritytech/trinity-user-agents/issues/2250)
lands. A product keeps its own retries there.

A pairing host, such as dotli or the CLI's pairing role, holds a product's
keys only under an `AutoSigning` grant. The grant hands it the product's
subtree secret key ([RFC 0022](0022-account-derivations.md)) and the
product's ring-VRF domain entropy
([RFC 0024](0024-personhood-as-product.md)). With them it signs every attempt
locally, and it can build aliases and ring proofs for the product's
registered keys. Without the grant the signing host signs each attempt and
prompts for it, so a pairing host serves `create_and_submit_transaction`
only under a grant that covers the origin.

## Drawbacks

- Retries cover only what the host can express. A product whose next attempt
  depends on chain state, such as a fresh proof or an updated call, keeps its
  own retry loop.
- A signed transaction is never retried. A product that needs its own
  extensions, such as a fee asset or a tip, gives up retries.
- `create_and_submit_transaction` pays fees only in the chain's native
  token.
- A product that stops between two calls leaves a group with only the first
  transaction.
- A `Rejected` retry cannot tell a stale nonce from an invalid call, so an
  invalid call is retried until `max_retries`.
- The host never retries a `DispatchFailed` attempt, even when the cause was
  temporary.
- A retry the host cannot build fails in the background as `Abandoned`.
- A pairing host without an `AutoSigning` grant serves only
  `submit_transaction`, which tracks but does not retry.
- The web host gets no durability until #2250 lands.

## Security and privacy

- The host retries only a call that it builds and signs itself, and that the
  user confirmed or an `AutoSigning` grant covers.
- A product never receives key material. The host signs every attempt of a
  call, with keys that stay in the host, and the product submits only a call
  or bytes it already holds. The keys an `AutoSigning` grant hands a pairing
  host stay in that host too.
- A retry runs only after the previous attempt is proven unable to take
  effect, and the host sets the era and nonce of each attempt. No two attempts
  are valid at once.
- The host refuses a signed transaction it already tracks.
- The limits bound the work and the fees one product can cause.
- Only the product that created a group sees its name and statuses. A product
  never sees the engine's ledger ids, which count every durable transaction on
  the device.
- Product accounts sign the transactions, so retries add no link between
  products.

## Ergonomics and compatibility

A product replaces its `createTransaction`, broadcast, watch and retry loop
with one `createAndSubmitTransaction` and one `observeGroup`. A product that
wants no retries keeps `createTransaction` and replaces only its broadcast and
watch with `submitTransaction`. It can call again after a reload without a
double submission. The calls are new `Signing` methods with
wire ids 8 to 12, so existing products are unaffected. A product must handle
`unavailable` on hosts that do not serve them.

## Prior art and references

- [Transaction durability engine](../design/transaction-durability-engine.md):
  the engine this RFC opens to products.
- `rust/crates/truapi/src/pgas_claims.rs`: a domain that retries `Expired` and
  `Rejected` up to 5 attempts before a deadline, the shape of `RetryRules`.
- [RFC 0010](0010-allowance.md): `AutoSigning`.
- [RFC 0020](0020-create-transaction.md): `createTransaction`, which signs
  the transactions a product passes to `submit_transaction`, and the rejected
  `enum Signer`.

## Future directions and related material

- Higher limits on request. A product asks for more retries, a later
  deadline or more live transactions, and the user grants it as a permission.
- A call that returns the limits the host applies to the caller, once they
  can differ per product.
- Origin-independent extensions in `create_and_submit_transaction`, such as
  the asset that pays the fee or a tip.
- Product-defined retry logic. The vision is a generic retry solution, and a
  declarative start is acceptable for now. A product would supply its own
  build and retry logic, run in a worker whose run time and frequency the host
  bounds. It would cover retries that depend on chain state.
- Ordering within a group, where a transaction waits for an earlier one to
  finalize.
- Best-block latency after a restart, through a completion check a product
  describes, such as a storage key and the value it should hold.
- An `Account([u8; 32])` origin for the user's own accounts.
- An `AsPersonWithProof` origin. The host builds a new proof from the
  expected alias for every attempt and leaves `VerifyMultiSignature`
  disabled. A pairing host can build those proofs under an `AutoSigning`
  grant, which carries the product's ring-VRF domain entropy.
