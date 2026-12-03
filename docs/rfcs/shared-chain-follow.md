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

Each core chain connection gets a follow hub that owns one follow, opened with `withRuntime: true` so it can serve
`chainHead_v1_call` and track the runtime of each pinned block. It uses the follow, storage, call, header, body and
unpin methods `ChainRuntime` already has, and reads values and hashes only. The hub opens the follow when the first read
asks for it and keeps it while idle.

### Leases

An operation runs as a closure the hub hands a lease. The lease pins the best block, the finalized block, or a hash the
hub has reported, and never moves, so every read in the attempt sees one state. A hash the hub has not reported, or has
already unpinned, fails the lease. Dropping the lease releases its block.

Each operation has one 30 s deadline that counts its queue time and every attempt, and a lease past it fails only its
operation. The deadline keeps pins under the full node's 60 s rule and inside smoldot's 31 finalized or pruned pins per
follow.

The hub tracks every block the follow reports. It unpins all but the newest `initialized` hash at once, and any other
block once it is finalized past or pruned and no lease holds it.

### Operations

Storage, call, header and body operations share one limit per follow, below the 16 operations the spec guarantees. A
storage operation carries all the keys a read needs, and each key counts against the limit. Reads made for a product and
storage watches each have a smaller cap inside the limit, so the host's own reads always find a slot. When a lease ends
with operations running, the hub sends `chainHead_v1_stopOperation` for each.

`operationError` and `operationInaccessible` fail the lease. `limitReached`, `-32801`, and `null` from
`chainHead_v1_header` mean the follow is stale, and the hub handles them as a stop.

### Block events

The hub fans out best and finalized heads from `bestBlockChanged` and `finalized`, with numbers from the header of each
block it reports. A storage watch reads its keys through a lease on each new head of its kind, best or finalized, with
one read in flight that skips to the newest head, and reports the values that changed.

### Readers

Every core legacy reader moves to the hub.

| Reader | Through the hub |
| --- | --- |
| dotNS manifests, identities, public profiles | Leases implementing `DotnsTransport` and `RuntimeApiCaller` |
| Heads | Block events |
| Block header, body and events | Header, body and a storage read on a lease |
| Inclusion and allowance reads at a block | A lease on the reported hash |
| Durable transaction search | Bodies read on a lease as each block is reported |
| Metadata, runtime version, extrinsic building | Runtime calls and the follow's runtime on a lease |
| Transaction validation | `TaggedTransactionQueue_validate_transaction` on a lease, with the leased hash |
| Storage watches | Block events and storage reads on a lease |
| EVM dry run, installation registry, allowance and Bulletin reads | Storage reads and runtime calls on a lease |

Account nonces are the higher of `AccountNonceApi_account_nonce` on a best lease and one past the last nonce the core
submitted for the account. The core forgets a submitted nonce once its transaction is dropped or expires. Transactions
submit through the Subxt client. Allowance submission uses `transactionWatch_v1_submitAndWatch`, which needs no follow,
and treats a retraction as a wait, not a rejection.

### Stops

When the follow stops, the hub fails every lease's reads and runs each operation's closure once more on a new follow,
with a new block, inside the same deadline. It reopens after a backoff that grows while the follow keeps stopping. Best
head subscribers wait for the new follow's first `bestBlockChanged`, and finalized head subscribers take its newest
finalized block and may see a gap.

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
- **Not covered.** Durable recovery after a restart longer than the follow's view, since no spec method on the light
  client reaches older blocks. The statement store methods, which sit outside the spec. The CLI's own legacy reads.
