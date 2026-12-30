---
title: "Shared Chain Follow"
owner: "@TarikGul"
status: draft
---

# RFC — Shared Chain Follow

## Summary

The core keeps one shared `chainHead_v1_follow` per connection for its own reads. Core reads borrow a pinned block from
it through a lease, or take heads from its block events, using only methods in the JSON-RPC interface spec. With the
Subxt follow that submits transactions beside it, the core holds two follows per connection, which is all the light
client allows. Products see no API change.

## Motivation

An app that uses the light client runs all of its chain access on it, with no traditional RPC behind it. Most core reads
use legacy JSON-RPC: dotNS lookups, heads and block reads, account nonces, transaction validation, storage watches,
metadata and runtime versions, the EVM dry run, the installation registry, and the allowance and Bulletin reads. smoldot
serves these and warns that they "have loose semantics and cannot be properly implemented on a light client" and "will
be deprecated and removed in the distant future". The specified replacement is a pinned block from `chainHead_v1_follow`
read with `chainHead_v1_storage`, `chainHead_v1_call`, `chainHead_v1_header` and `chainHead_v1_body`.

Core reads cannot open a follow each. smoldot allows 2 follows per connection, which is also all the spec guarantees,
and the Subxt follow holds one. A full node allows 4. A burst of reads fills either and fails the rest with `-32800`.

### Requirements

1. **Budget.** Core reads fit the light client's follow budget whatever the burst.
2. **Consistency.** Every read in one attempt of an operation sees the same block.
3. **Single.** Each core read takes one code path on every host, since the core cannot tell which backend serves it.
4. **Additive.** Products see no API or wire change.
5. **Specified.** Core chain reads use only methods in the JSON-RPC interface spec.

## Approach

Each core chain connection carries a follow hub, and the hub and the connection's Subxt client are the only code that
opens a follow on it. The hub opens one follow, with `withRuntime: true` so it can serve `chainHead_v1_call` and track
the runtime of each pinned block. It uses the follow, storage, call, header, body and unpin methods `ChainRuntime`
already has, and reads values and hashes only. The hub opens the follow when the first read asks for it and keeps it
while idle. When the connection is lost, the head streams end and the next read opens a new follow.

### Leases

An operation runs as a closure the hub hands a lease. The lease pins the best block or a hash the hub has reported, and
never moves, so every read in the attempt sees one state. A lease on a hash waits within the deadline for the hub to
report it, and fails if the hub has already unpinned it. Dropping the lease releases its block.

A read waits at most 120 s for the follow's first block. The finalized block is known once the follow sends
`initialized`, and the best block once it sends `bestBlockChanged`. A read of the finalized head or of a hash proceeds
on the finalized block alone, and only a best lease or a read of the best head waits for the best block.

Each operation has one 30 s deadline that starts after that wait and counts its queue time and every attempt, and a
lease past it fails only its operation. The deadline bounds how long a lease holds a block past finality, which keeps pins under the full node's 60 s
pin age and inside smoldot's 31 finalized or pruned pins per follow.

The hub tracks every block the follow reports. It unpins all but the newest `initialized` hash at once, and any other
block once it has been finalized past or pruned for the length of the deadline and no lease holds it, so a reader that
learns a hash from a transaction watch can still lease it.

### Operations

Storage, call and body operations share one limit per follow, below the 16 operations the spec guarantees. Each storage
key counts against the limit, so the hub splits a read's keys into storage operations no larger than the limit, all on
the same lease. When a lease ends with operations running, the hub sends `chainHead_v1_stopOperation` for each.

`operationError` and `operationInaccessible` fail the lease. `limitReached`, a storage operation with discarded items
and `null` from `chainHead_v1_header` mean the follow is stale, `-32801` means the node no longer holds a block the hub
pinned, and the hub handles all four as a stop.

### Block events

The hub fans out best and finalized heads from `bestBlockChanged` and `finalized`, with numbers from the header of each
block it reports. A storage watch reads its keys through a lease on each new head of its kind, best or finalized, with
one read in flight that skips to the newest head, and reports the values that changed.

### API

```rust
use core::future::Future;
use futures::stream::BoxStream;
use subxt::{ArcMetadata, utils::H256};

use crate::{
    chain::{HashAndNumber, Heads, WatchedHead},
    chain_runtime::{ChainRuntime, RuntimeFailure},
};

/// A handle on the one shared chainHead follow of a core chain connection, cheap to clone.
#[derive(Clone)]
pub struct FollowHub { /* shared hub state */ }

impl ChainRuntime {
    /// The hub of the core connection to the chain with `genesis`, the only one live for that chain.
    pub async fn follow_hub(&self, genesis: H256) -> Result<FollowHub, RuntimeFailure>;
}

/// The block a lease pins.
#[derive(Clone, Copy, Debug)]
pub enum At {
    /// The newest best block the hub has reported.
    Best,
    /// A block by hash, waited for within the deadline until the hub reports it.
    Hash(H256),
}

impl FollowHub {
    /// Runs `op` on a lease within one deadline. If the follow stops under it, `op` runs once more on the new follow,
    /// for `Hash` only if the new follow reports that block, so `op` must be safe to run twice.
    pub async fn run<T, E, F, Fut>(&self, at: At, op: F) -> Result<T, RunError<E>>
    where
        F: FnMut(Lease) -> Fut + Send,
        Fut: Future<Output = Result<T, E>> + Send;

    /// The newest finalized and best heads, once the follow has reported them.
    pub async fn current(&self) -> Result<Heads, HubError>;

    /// The newest finalized head, without waiting for the follow to name a best block.
    pub async fn finalized(&self) -> Result<HashAndNumber, HubError>;

    /// Heads of one kind, starting with the current one, kept open across stops and ended when the connection is lost.
    pub fn heads(&self, kind: WatchedHead) -> BoxStream<'static, HashAndNumber>;

    /// The hash of a finalized block the follow has reported, for checking that a block is canonical. The hub may
    /// have unpinned it.
    pub fn finalized_hash(&self, number: u64) -> Option<H256>;
}

/// A pinned block, released when the lease drops, its deadline passes or the follow stops.
pub struct Lease { /* block, hub handle */ }

impl Lease {
    /// The pinned block.
    pub fn block(&self) -> HashAndNumber;
    /// The runtime metadata at the pinned block.
    pub async fn metadata(&self) -> Result<ArcMetadata, HubError>;
    /// Values for `keys`, in operations within the limit, `None` where an entry is absent.
    pub async fn storage(&self, keys: Vec<Vec<u8>>) -> Result<Vec<Option<Vec<u8>>>, HubError>;
    /// The SCALE encoded result of a runtime call.
    pub async fn call(&self, function: &str, args: &[u8]) -> Result<Vec<u8>, HubError>;
    /// The extrinsics in the pinned block.
    pub async fn body(&self) -> Result<Vec<Vec<u8>>, HubError>;
}

/// Why a lease read failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubError {
    /// The operation ran past its deadline.
    Deadline,
    /// The follow stopped under the lease.
    Stopped,
    /// The hub has unpinned the block.
    UnknownBlock,
    /// The node could not reach the value.
    Inaccessible,
    /// The node reported an error.
    Failed(String),
}

/// Why `run` failed.
#[derive(Debug)]
pub enum RunError<E> {
    /// The hub could not lease a block or finish the operation in time.
    Hub(HubError),
    /// The operation returned its own error.
    Op(E),
}
```

The hub decides a rerun from its own record of a stop under the lease, not from the error `op` returns, so readers keep
their own error types. `HubError::Deadline` and `HubError::Stopped` map to `RuntimeFailureKind::Unavailable` and the
others to the failures products see today. Dropping a lease sends a release to the hub's task.

### Readers

Every core legacy reader moves to the hub.

| Reader | Through the hub |
| --- | --- |
| dotNS manifests, identities, public profiles | A lease wrapper implementing `DotnsTransport` and `RuntimeApiCaller`, used inside `run` |
| Heads | `current`, `finalized` and `heads` |
| Block header, body and events | `block`, `body` and `storage` on a lease |
| Inclusion and allowance reads at a block | A lease at `At::Hash` |
| Durable transaction search | `body` on a lease for each finalized block the hub reports, and `finalized_hash` for the canonicity check |
| Metadata, runtime version, extrinsic building | `metadata` and `call` on a lease |
| Runtime code hash for the metadata cache | A `hash` storage read of `:code` on the follow the call runs on |
| Transaction validation | `TaggedTransactionQueue_validate_transaction` on a lease, with the leased hash |
| Storage watches | `heads` and `storage` on a lease, with `WatchedStorage` returning metadata |
| NFT purse scan and installation registry | A lease on the finalized hash per batch, so batches of one scan may read different blocks |
| EVM dry run, allowance and Bulletin reads | `storage` and `call` on a lease |

Readers already on the Subxt follow stay there: the current block, ring VRF and Bulletin submission.

Account nonces are the higher of `AccountNonceApi_account_nonce` on a best lease and one past the last nonce the core
submitted for the account. The core forgets a submitted nonce once its transaction is dropped or expires. Transactions
submit through the Subxt client. Allowance submission uses `transactionWatch_v1_submitAndWatch`, which needs no follow,
and treats a retraction as a wait, not a rejection.

### Stops

When the follow stops, the hub fails every lease's reads with `HubError::Stopped` and runs each operation's closure once
more on a new follow, inside the same deadline. An `At::Best` operation reruns on the new follow's best block, and an
`At::Hash` operation reruns only if the new follow reports that hash. The hub reopens after a backoff that grows
while the follow keeps stopping. Best head subscribers wait for the new follow's first `bestBlockChanged`, and finalized
head subscribers take its newest finalized block and may see a gap.

### Enforcement

The hub and the Subxt client are the only core code that opens a follow, and a test over a scripted core connection
fails if a third opens. Tests use the scripted chainHead connection for bursts, stops and stale operations, and the live
smoldot test in `truapi-provider` for one read of each kind. The hub logs when an operation waits for a slot, when the
follow stops, and when an operation fails.

## Trade-offs

- **One hub per chain.** Every core read on a chain shares one follow, so any stop fails all reads in flight at once.
- **Finality stalls.** A full node stops every follow while a block runs more than 128 past finality, so core reads fail
  there and products cannot open until finality catches up.
- **Phones give up parallel reads.** iOS and Android run the core on full nodes, so a burst queues behind the hub's
  limit with none of the light client benefit. The wait at cold start is measured before the hub lands.
- **Storage watches poll.** The spec has no storage subscription, so a watch reads its keys on every head.
- **Local nonces.** The core sees transactions another wallet submits from the same account only once they land.
- **Two follows, not one.** Subxt opens its own follow and offers no way to share one, and its operations have no limit.
- **Dropped: a read path per backend.** It needs the core to know its backend and a second path for every reader.
- **Dropped: keep legacy reads.** They open no follow, but they keep the core on methods smoldot plans to remove.
- **Dropped: one follow shared with products.** One product's leak would stop the follow for everyone.
- **Not covered.** Durable recovery across a gap in the follow, such as a restart, since no spec method on the light
  client reaches older blocks. The statement store methods, which stay on the legacy `statement_*` names. Bulletin's
  `bitswap_v1_get`. The CLI's own legacy reads.
