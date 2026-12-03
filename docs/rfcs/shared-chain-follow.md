---
title: "Shared Chain Follow"
owner: "@TarikGul"
status: draft
---

# RFC — Shared Chain Follow

## Summary

dotNS lookups in the core share one `chainHead_v1_follow` per connection and borrow a pinned block from it through a
lease. With the Subxt follow beside it, the core holds at most two follows per connection, which is all the light client
allows, and dotNS reads only methods in the JSON-RPC interface spec. Products see no API change.

## Motivation

An app that uses the light client runs all of its chain access on it, with no traditional RPC behind it. dotNS lookups
(manifests, identities, public profiles) read Asset Hub over legacy JSON-RPC (`chain_getBlockHash`, `state_getStorage`,
`state_call`) at the best block. smoldot serves these today but warns that they "have loose semantics and cannot be
properly implemented on a light client" and "will be deprecated and removed in the distant future". The specified
replacement is a pinned block from `chainHead_v1_follow` read with `chainHead_v1_storage` and `chainHead_v1_call`.

dotNS cannot move there with a follow per lookup. smoldot allows 2 follows per connection, which is also all the spec
guarantees, and the core's Subxt follow already holds one. A full node allows 4. A burst of lookups fills either and fails
the rest with `-32800`.

The core needs dotNS on chainHead within 2 follows per connection.

### Requirements

1. **Budget.** dotNS lookups hold one follow per connection, whatever the burst.
2. **Consistency.** Every read in one attempt of a lookup sees the same block.
3. **Single.** The core's dotNS reads take one code path on every host.
4. **Additive.** Products see no API or wire change.
5. **Specified.** dotNS reads use only methods in the JSON-RPC interface spec.

## Approach

The core's own Asset Hub connection gets a follow hub that owns one follow, opened with `withRuntime: true` so it can
serve `chainHead_v1_call`. It uses the follow, storage, call and unpin methods `ChainRuntime` already has, and adds
leases, an unpin rule, an operation limit, and routing each operation's result from the follow back to its read. The
hub opens the follow when the first lookup asks for it and drains its events on a background task.

A lookup runs as a closure the hub hands a lease. The lease pins the best block when its first read runs and never
moves, so every read in the attempt sees one state. It implements the existing `DotnsTransport` and
`RuntimeApiCaller`, so the manifest, identity and profile code run their reads against a lease in place of a
`DotnsLookup`. Dropping the lease releases its block.

Each lookup has one 30 s deadline that counts its queue time and every attempt. A lease past it fails only its lookup.
Identity's retries and the manifest ceiling wrap the lookup as they do now. The deadline keeps every pin under the full
node's 60 s rule, which stops follows holding older pins first when its pin pool fills, and keeps lease held blocks
inside smoldot's 31 finalized or pruned pins per follow at any block time of 1 s or more.

The hub unpins a block once it is finalized past or pruned and no lease holds it.

Each storage operation reads one key. Storage reads and runtime calls share one limit per follow, sized below the 16
operations the spec guarantees, since the core cannot tell which backend serves it. A slot is held until the operation
ends or the follow stops. When a lease ends with operations still running, the hub sends `chainHead_v1_stopOperation`
for each and frees their slots, since smoldot otherwise keeps retrying a read for up to a minute. Lookups for names a
product chooses, such as a manifest behind a cross product grant, share a smaller cap inside that limit, so the host's
own reads always find a slot. One product's burst can slow another product's lookups but never the host's.

An operation that ends in `operationError` or `operationInaccessible` fails its lookup. The two are treated the same on
purpose, since smoldot already retries an inaccessible read before reporting it. `limitReached` or `-32801` on an
operation means the follow is stale, since the hub never exceeds its own limit, and the hub handles it as a stop.

When the follow stops, the hub fails the lease's reads and runs the lookup's closure once more on a new follow, with a
new block, inside the same deadline. The hub opens that follow only when a lease asks for it.

The hub lives as long as its connection and keeps its follow while idle, so a lookup never waits for `initialized`,
which on the light client waits for the finalized block's runtime. When a host closes the core's socket, the next lookup
opens a new follow.

The hub and the Subxt client are the only core code that opens a follow, and a test over a scripted core connection
fails if a third opens. The change adds no trait and no dependency. Tests use the scripted chainHead connection for
bursts, stops, reruns and stale operations, and the live smoldot test in `truapi-provider` for one lookup end to end.
The hub logs when a lookup waits for a slot, when the follow stops, and when a lookup fails, since a failed manifest
lookup reads as a refused grant.

## Trade-offs

- **Shared fate.** Any stop ends every lease in flight at once. A full node stops all follows when a block runs more
  than 128 past finality, and stops them on every new follow until finality catches up, so lookups fail there as
  transactions already do. smoldot stops a follow on a finality gap, and the rerun then waits for the runtime and may not
  fit the deadline. One rerun recovers a single stop.
- **Phones give up parallel reads.** iOS and Android run the core on full nodes, which run at most 16 operations per
  follow, so a large burst queues behind the hub's limit and phones take the cost with none of the light client benefit.
  The added wait at cold start is measured before the hub lands.
- **Dropped: a dotNS path per backend.** Keeping legacy reads on full nodes needs the core to know its backend, a new
  signal through every host bridge, and a second dotNS path.
- **Two follows, not one.** dotNS on the Subxt follow would save one, but Subxt puts no limit on its own operations,
  gives up on `LimitReached` after ten instant retries, and never ends a runtime call the node reports as failed or
  inaccessible, so a lookup burst would fail transaction reads.
- **Idle follow.** The held follow streams block events and unpins for the life of the connection, including on phones.
- **Dropped: a separate core connection for the hub.** It gets its own follow cap, so other core code could still
  follow, but every host pays another socket per chain.
- **Dropped: keep legacy reads.** They open no follow, but they keep dotNS on methods outside the spec that smoldot
  plans to remove.
- **Dropped: one follow shared with products.** Products have their own connections and budgets, and pooling them lets
  one product's leak stop the follow for everyone.
- **Not covered.** The core's other legacy readers: block heads and block reads, account nonces, transaction
  validation, storage watches, the EVM dry run, the installation registry and statement allowance. The CLI's own dotNS
  reads for username search and name registration. Product connections that use up their follow budget again by
  re-following after a reconnect.

## Open questions

- The operation limit and the product cap inside it.
- How each remaining legacy reader moves to chainHead within the same 2 follows.
