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
RFC opens that engine to products through `submit_transaction`, a new
`Signing` call. `create_transaction` already abstracts how a product builds and
signs a transaction. `submit_transaction` abstracts how the product submits
it. The product hands over the signed bytes from `create_transaction` with
their origin, a group, a key and retry rules. The host checks the bytes against
the origin, broadcasts them and tracks them. When an attempt fails in a way
the product chose to retry, the host rebuilds the transaction and signs the
new attempt itself. Three more calls let the product read and follow its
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
- **Product-chosen retries.** A product chooses, per transaction, which
  failures the host retries, the maximum number of attempts, and a deadline.
- **Single effect.** At most one attempt of a transaction takes effect.
- **No product code.** No product code runs while the host retries or tracks.
  A product cannot block the host, drain the battery in the background, or
  retry more often than the host allows.
- **One confirmation.** The user confirms a transaction once, through
  `create_transaction` or an RFC 0010 `AutoSigning` grant. Later attempts do
  not prompt. A valid signature over the submitted transaction is the host's
  only proof of that confirmation, so the host verifies it before it signs
  any retry.
- **Isolation.** A product sees only its own groups.

## Explanation

### Design decisions

- Building and submitting stay separate calls. The product builds and signs
  through `create_transaction`, whose prompt or `AutoSigning` grant covers the
  first attempt. `submit_transaction` does not prompt.
- That confirmation also covers retries. The user confirms a logical
  operation, not one signed transaction, so the host signs retries of the
  confirmed call without a new prompt.
- `submit_transaction` needs no remote permission, `ChainSubmit` included.
- The product also names the transaction's origin. The host checks that the
  signed bytes match what it would build for that origin, then signs later
  attempts for the same origin.
- One call submits one transaction. A product adds more transactions to a
  group with more calls.
- A product names a transaction by its group and key. The pair is the
  transaction's idempotency key, and registering it twice fails.
- The product holds the signed bytes of the first attempt, because
  `create_transaction` returned them. It never sees the bytes of a retry.
- The host never retries a `DispatchFailed` attempt. The fee is paid and the
  call ran, so to avoid repeated draining, the retry is always aborted.
- `TransactionOrigin` has one variant in this RFC, `ProductAccount`.

### Overview

```mermaid
sequenceDiagram
    participant P as Product
    participant H as Host
    participant C as Chain
    P->>H: signing.createTransaction(payload)
    H->>H: consent or AutoSigning
    H-->>P: signed bytes
    P->>H: signing.submitTransaction(origin, bytes, group, key, retryRules)
    H->>H: check bytes against origin, verify signature
    H-->>P: Ok
    H->>C: attempt 1, the submitted bytes
    C-->>H: expired or rejected
    H->>C: attempt 2, rebuilt with new era and nonce, signed by the host
    P->>H: signing.observeGroup(group)
    H-->>P: statuses and attempt counts
```

### API placement

The calls join the `Signing` trait, trait id 13, after its existing methods,
which take wire ids 0 to 7. The new calls take wire ids 8 to 11. In TypeScript
they are `truapi.signing.submitTransaction`, `queryGroup`, `observeGroup` and
`listGroups`.

### Origin

```rust
// What authorizes every attempt, and so which extensions the host checks on
// the submitted transaction and sets on each retry.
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
transaction. For such an origin the host checks that the proof comes from the
expected alias, and rebuilds the proof on each retry.

### Submit

```rust
// Register a signed transaction under the caller's group and key, then
// broadcast and track it, across restarts. Does not prompt.
// The host stores nothing and broadcasts nothing unless every check passes
// (see "Validation").
#[wire(id = 8)]
fn submit_transaction(
    request: HostSubmitTransactionRequest,
) -> Result<(), HostSubmitTransactionError>;

struct HostSubmitTransactionRequest {
    // What authorized the transaction, and what authorizes its retries
    origin: TransactionOrigin,
    // Chain the transaction executes on
    genesis_hash: [u8; 32],
    // The signed transaction, as create_transaction returned it
    transaction: Vec<u8>,
    // The caller's name for transactions it reads together.
    // At most 64 bytes of UTF-8, without "/".
    group: String,
    // The caller's name for this transaction within `group`. Unique per
    // product across chains. At most 64 bytes of UTF-8, without "/".
    key: String,
    retry_rules: RetryRules,
}

struct RetryRules {
    // Total attempts, the first one included. 1 disables retries.
    max_attempts: u32,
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
    // fixes a stale one. An invalid call is retried until max_attempts.
    rejected: bool,
}

enum HostSubmitTransactionError {
    // No user is signed in
    PermissionDenied,
    // The host does not track transactions on this chain
    UnsupportedChain,
    // The bytes do not decode as a transaction of this chain
    UndecodableTransaction,
    // The transaction is not one the host would build for `origin`. It is
    // unsigned, or its signer is not the origin's account.
    OriginMismatch,
    // The transaction is immortal. The host proves a failure by the era
    // running out, so it cannot retry a transaction that never expires.
    ImmortalTransaction,
    // The signature does not verify over the transaction on this chain
    InvalidSignature,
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

The host decodes the transaction against the metadata of the chain that
`genesis_hash` names. It first runs the checks every origin shares, then the
checks of the request's origin. The first failing check decides the error.

```rust
// Every origin
// 1. The bytes decode as a transaction of the chain.     UndecodableTransaction
// 2. The era is mortal. Its period is the period of
//    every retry.                                        ImmortalTransaction
// 3. No transaction of any product with the same hash
//    is live, and the group and key pair is unused.      AlreadySubmitted

// ProductAccount
// 4. The transaction is signed: a signed V4 transaction,
//    or a V5 general transaction whose
//    VerifyMultiSignature is Signed. An unsigned V5
//    transaction is refused.                            OriginMismatch
// 5. The signer is the public key of the origin's
//    product account.                                    OriginMismatch
// 6. The signature verifies over the call, the
//    extensions and their implicit data as this chain
//    gives them: the genesis hash, the spec and
//    transaction versions, and the birth block hash.     InvalidSignature
```

The signature check is what lets the host sign retries without a prompt. A
product could otherwise forge bytes that name its own product account in the
signer field, and the host would then sign retries of a call the user never
confirmed. Checking the signature against the implicit data also proves that
the genesis, the runtime versions and the birth block are consistent.

The hash check keeps one authorization to one effect. Without it, a product
could register the same bytes under two keys, and the host would build two
independent retries of the same call.

### Retries

The host broadcasts the submitted bytes as the first attempt. When an attempt
fails with a failure the product chose to retry, the host rebuilds the
transaction:

- It keeps the decoded call and every extension the host does not set.
- It keeps the extension version and the format, V4 or V5, of the submitted
  transaction, and the period of its era.
- It sets the reserved extensions: a new era born at the current best block,
  the account's next nonce, the runtime versions at that block and its own
  signature.

The host signs a retry without a prompt. The single-effect requirement holds,
because the host builds a new attempt only once the previous one is proven
unable to take effect, and it signs the call the user confirmed.

```rust
// Set by the host on every retry. The submitted transaction holds its own
// values, which the validation checks.

// For every origin, because each attempt has its own era, birth block and
// runtime versions.
const RESERVED_FOR_EVERY_ORIGIN: [&str; 4] =
    ["CheckMortality", "CheckGenesis", "CheckSpecVersion", "CheckTxVersion"];

fn reserved_by_origin(origin: &TransactionOrigin) -> &'static [&'static str] {
    match origin {
        // Each attempt takes the account's next nonce and the host's signature.
        TransactionOrigin::ProductAccount(_) => &["CheckNonce", "VerifyMultiSignature"],
    }
}
```

The host does not check origin extensions such as `AsPerson`. The runtime
refuses a conflicting set, and the attempt fails as `Rejected`.

### Reading a group

```rust
// The status of every transaction in one of the caller's groups.
#[wire(id = 9)]
fn query_group(request: HostDurableGroupRequest) -> Result<DurableGroup, HostDurableGroupError>;

// query_group, emitted again after every change.
#[wire(id = 10)]
fn observe_group(
    request: HostDurableGroupRequest,
) -> Result<Subscription<DurableGroup>, HostDurableGroupError>;

// The caller's group names, in the order of each group's first transaction.
#[wire(id = 11)]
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
    // Attempts so far, the submitted one included
    attempts: u32,
    // Hash of the latest attempt's extrinsic
    tx_hash: [u8; 32],
}

enum DurableTransactionStatus {
    // No verdict yet. The latest attempt is submitted with no evidence either
    // way, or the host is building a retry. A failure the host retries keeps
    // the transaction here.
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
    // The host built no further attempt. The attempts or the deadline ran
    // out, the origin's account is no longer available, or the host could not
    // rebuild the transaction, for example after a runtime upgrade changed the
    // call's encoding.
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

### Holding the signed bytes

The product has the first attempt's bytes from `create_transaction`, and may
broadcast them itself through `broadcastTransaction`. That does not break the
single-effect requirement. Both broadcasts carry the same extrinsic, the host
follows that extrinsic, and the chain includes it at most once. The host
builds a retry only once that extrinsic is proven unable to take effect.

### Limits that protect the user

```rust
// The same on every host, so a product can rely on them.
const PRODUCT_DURABILITY_LIMITS: ProductDurabilityLimits = ProductDurabilityLimits {
    // Larger values fail with InvalidRequest
    max_attempts: 5,
    // How far ahead `deadline` may be, 6 hours. Later deadlines fail with
    // InvalidRequest.
    max_deadline_ahead_ms: 6 * 60 * 60 * 1000,
    // Live means not terminal. More fail with TooManyLiveTransactions.
    max_live_transactions_per_product: 16,
};
```

The host spaces attempts out, and no product setting shortens that delay.

### Background execution and lifecycle

On iOS and Android the host tracks and retries product transactions from a
background worker while the product, or the whole app, is closed. The product
reads the result through `query_group` or `observe_group` the next time it
runs.

The host keeps a product's groups until the user resets or removes the
product. A product has no call to delete a group.

### Where the calls are served

iOS, Android and the CLI host serve the four calls. Hosts without the
durability engine answer each of them with `unavailable`. Today that is the
web host, and so dotli, until
[trinity-user-agents#2250](https://github.com/paritytech/trinity-user-agents/issues/2250)
lands. A product keeps its own retries there.

## Drawbacks

- Retries cover only what the host can express. A product whose next attempt
  depends on chain state, such as a fresh proof or an updated call, keeps its
  own retry loop.
- A product makes two calls per transaction, `create_transaction` and then
  `submit_transaction`.
- The user confirms each transaction separately unless `AutoSigning` covers
  its account. A product that stops between two calls leaves a group with only
  the first transaction.
- A `Rejected` retry cannot tell a stale nonce from an invalid call, so an
  invalid call is retried until `max_attempts`.
- The host never retries a `DispatchFailed` attempt, even when the cause was
  temporary.
- A retry the host cannot rebuild fails in the background as `Abandoned`.
- The web host gets no durability until #2250 lands.

## Security and privacy

- The host signs a retry only after it verified the signature of the
  submitted transaction. A product cannot get the host to sign a call that
  the user or an `AutoSigning` grant did not authorize.
- A retry signs only the call and the product's extensions from the submitted
  transaction, and only after the previous attempt is proven unable to take
  effect.
- The host refuses bytes it already tracks, so one authorization leads to at
  most one effect.
- Reserved extensions stop a product from fixing an era or nonce that would
  let two attempts both be valid.
- The limits bound the work and the fees one product can cause.
- Only the product that created a group sees its name and statuses. A product
  never sees the engine's ledger ids, which count every durable transaction on
  the device.
- Product accounts sign the transactions, so retries add no link between
  products.

## Ergonomics and compatibility

A product keeps its `createTransaction` code and replaces its broadcast, watch
and retry loop with one `submitTransaction` and one `observeGroup`. It can call
again after a reload without a double submission. The calls are new `Signing`
methods with wire ids 8 to 11, so existing products are unaffected. A product
must handle `unavailable` on hosts that do not serve them.

## Prior art and references

- [Transaction durability engine](../design/transaction-durability-engine.md):
  the engine this RFC opens to products.
- `rust/crates/truapi/src/pgas_claims.rs`: a domain that retries `Expired` and
  `Rejected` up to 5 attempts before a deadline, the shape of `RetryRules`.
- [RFC 0010](0010-allowance.md): `AutoSigning`.
- [RFC 0020](0020-create-transaction.md): `createTransaction`, which builds
  the transaction this RFC submits, and the rejected `enum Signer`.

## Future directions and related material

- Product-defined retry logic. The vision is a generic retry solution, and a
  declarative start is acceptable for now. A product would supply its own
  build and retry logic, run in a worker whose run time and frequency the host
  bounds. It would cover retries that depend on chain state.
- Ordering within a group, where a transaction waits for an earlier one to
  finalize.
- Best-block latency after a restart, through a completion check a product
  describes, such as a storage key and the value it should hold.
- An `Account([u8; 32])` origin for the user's own accounts.
- An `AsPersonWithProof` origin. The host checks that the submitted proof
  comes from the expected alias, rebuilds the proof on every retry and leaves
  `VerifyMultiSignature` disabled.
