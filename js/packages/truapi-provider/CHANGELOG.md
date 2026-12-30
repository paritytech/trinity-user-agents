# @parity/truapi-provider

## 0.8.0

### Minor Changes

- 320d14e: On the light client, `statement_submit` reads the signer's Statement Store allowance at the verified best
  People-chain block before it broadcasts. A missing or depleted allowance answers `rejected` / `noAllowance` and data
  larger than the allowance answers `rejected` / `dataTooLarge`, as a node does. An allowance that cannot be read within
  15 seconds answers `unknown` / `allowanceUnavailable`, which the core treats as unsent and the SSO paths send again.
  Nothing is broadcast in those cases. A statement that is broadcast answers `new` with `"retention":"unverified"`,
  since no store confirmed holding it.

## 0.7.0

### Major Changes

- ad23371: The embedded light client runs smoldot 8 and smoldot-light 6, so legacy runtime calls such as `state_call`
  reuse a runtime the client already holds instead of downloading the runtime code again at every new block.

  `provider.readMetrics(genesisHash)` resolves with the counters and gauges smoldot keeps for a chain something is
  connected to, as a `ChainMetrics`, and rejects for a chain nothing is connected to. Each metric carries smoldot's name
  for it and its kind, `counter` or `gauge`, with one value per combination of labels. smoldot marks the list of metrics
  and their labels unstable. Reading does not keep the chain running. A connection forwards `sudo_unstable_*` calls
  before the chain syncs, as it does `lifecycle_unstable_*` calls.

  Breaking: `ChainLifecycle.peers` is an object with the number of peers on each notifications protocol. Its fields are
  `blockAnnounces`, `transactions`, `grandpa` and `statement`, and `peers.blockAnnounces` is the number it replaces. The
  `lifecycle_unstable_followEvent` notifications a connection forwards carry `peers` in the same shape.

### Patch Changes

- bf996ae: truapi-provider and truapi-host ship refreshed light-client chain specs.
- 938a510: truapi-host ships refreshed stack descriptors for paseo-next-v2 (sequence 1794930301), previewnet (sequence
  1795640486). truapi-provider and truapi-host ship refreshed light-client chain specs.
- b8e4140: truapi-host ships refreshed stack descriptors for previewnet (sequence 1795727266). truapi-provider and
  truapi-host ship refreshed light-client chain specs.
- 37a38d8: Handshake and WebSocket creation errors name a node by its scheme, host and port, without the path or query
  that can carry an API key.

## 0.6.0

### Major Changes

- 37c2aff: A provider can run the chains of a Trinity stack. `builder.setStack(link, descriptorBytes)` takes the stack's
  link and its descriptor as served, `builder.lightSpecs()` lists where each chain's light spec is published, and
  `builder.addLightSpec(genesisHash, specBytes)` takes each spec the host fetched. The provider checks every spec
  against the descriptor's `sha256` and the chain's genesis hash, syncs each parachain through the stack's relay, and
  runs the statement-store protocol only on the chains the descriptor marks. `provider.addLightSpec` adds a spec after
  `build`. A stack's provider does not resolve chains from the bundled catalog.

  Breaking: the storage client is called as `load(genesisHash, stack)` and `save(genesisHash, blob, stack)`. `stack`
  identifies the stack and is `undefined` without one. A store that serves more than one stack must key on `stack` and
  the genesis hash. A stack's provider starts each blob with a line naming the stack and its `generation` and reads back
  only its own. A provider without a stack stores what it stored before. The provider never deletes a blob; the README
  lists the ones no provider reads again. Free the previous provider before building one for a stack's new `generation`;
  `free()` also keeps a snapshot not yet handed to the client from being stored.

### Patch Changes

- cc9c407: truapi-host ships refreshed stack descriptors for polkadot (sequence 1794915853), previewnet (sequence
  1795128637). truapi-provider and truapi-host ship refreshed light-client chain specs.
- c9bd7c0: truapi-provider and truapi-host ship refreshed light-client chain specs.
- 090d276: truapi-provider and truapi-host ship refreshed light-client chain specs.
- db2a45b: The bundled network catalog takes each chain's genesis hash from its bundled chain spec, so the catalog
  resolves a chain restarted from genesis by the hash of its refreshed spec.

## 0.5.1

### Patch Changes

- b6c9e41: truapi-host ships refreshed stack descriptors for paseo-next-v2 (sequence 1794499750). truapi-provider and
  truapi-host ship refreshed light-client chain specs.
- 4b23681: The Rust crate can build a provider for a Trinity stack from its descriptor and the light specs a host hands
  over, through `LightStack` and `EmbeddedChainProviderBuilder::stack`. Such a provider refuses to load or save
  warm-start state with `ProviderError::StackStorage`. The JavaScript API is unchanged. The WebAssembly bundle grows by
  about 3%, because it now carries the descriptor checks.
- a01f5bd: A parachain connect that fails keeps the stored database of its relay for the next attempt, instead of
  dropping it and leaving the relay to sync from its checkpoint.

## 0.5.0

### Minor Changes

- 0d63024: truapi-provider bundles the `paseo` network: the Paseo relay with Asset Hub Paseo, People Paseo and Bulletin
  Paseo. A host starts any of them on the light client from its genesis hash alone, or registers all four with
  `addNetwork("paseo")`. The statement store runs on People Paseo. The Paseo relay is shared with `paseo-next-v2`, and a
  lookup by the relay's genesis hash still resolves to `paseo-next-v2`; each parachain resolves to its own network.
  truapi-host compiles the catalog in, so it ships the new specs too.

### Patch Changes

- 9646fa5: truapi-host ships refreshed stack descriptors for previewnet (sequence 1794171056). truapi-provider and
  truapi-host ship refreshed light-client chain specs.

## 0.4.0

### Minor Changes

- 88cf440: `connect` on a provider with an `addRpcChain` registration fails for any chain not registered on it, instead
  of starting the light client for it from the bundled catalog. A provider without one still reaches every bundled
  network by genesis hash. To mix the two, call `addNetwork` before `addRpcChain`: `addNetwork` registers all four
  chains of the network, and a later registration replaces an earlier one.

### Patch Changes

- 220baea: Refactor the Rust host runtime and browser provider to the workspace Rust guidance: unit tests live in their
  own files, lint suppressions are removed by fixing their causes, unused functions and derives are dropped, and
  truncating casts are checked. The JavaScript API and wire protocol are unchanged.

## 0.3.2

### Patch Changes

- b4a1e6e: The bundled Paseo and previewnet relay chain specs carry fresh warp-sync checkpoints, so a cold-start light
  client syncs from a recent finalized block.

## 0.3.1

### Patch Changes

- b92e186: `ChainProviderBuilder.setConnectionTypes({ secure, localhost, unsecure })` limits the kinds of connection the
  light client opens to peers: `wss://`, plain `ws://` to localhost, and plain `ws://` to any other peer. Each defaults
  to `true`; a page served over `https` can pass `{ unsecure: false }`, since the browser blocks those dials there as
  mixed content.
- b92e186: The bundled Paseo and previewnet relay chain specs carry warp-sync checkpoints at blocks 1264462 and 158908,
  so a cold-start light client warp-syncs from a recent finalized block.

## 0.3.0

### Minor Changes

- 715742a: A light-client connection holds the requests it is sent until smoldot first reports the chain as synced, then
  forwards them in the order they arrived, so every request is answered by a chain that has caught up. `chainSpec_v1_*`
  queries, `statement_*` and `bitswap_*` calls, and the `lifecycle_unstable_*` subscription, which reports the sync
  itself, are forwarded straight away. Held requests count against the 1024-frame budget of a connection, so a chain
  that never syncs refuses further requests with "light client response queue full".

  `provider.lifecycle(genesisHash)` watches the sync progress of a chain something is connected to. Each `next()` on the
  returned watch resolves with a `ChainLifecycle`: the phase (`connecting`, `syncing` with `at` and `target`, or
  `ready`), the connected peer count, and the health (`ok`, or `stalled` for `noPeers` or `noProgress`). The first call
  resolves with the current state, later ones with each change, and `undefined` after `close()` or once nothing holds
  the chain.

### Patch Changes

- de343d4: The `truapi-host` CLI previewnet preset and truapi-provider's previewnet catalog carry the relay, Asset Hub,
  Bulletin and People genesis hashes previewnet reports after its latest reset, and the bundled previewnet chain specs
  match them.

## 0.2.2

### Patch Changes

- a8fd3a0: The browser bundle is 4.25 MiB raw and 0.94 MiB brotli, down from 5.31 MiB and 2.01 MiB. smoldot's secp256k1
  multiplication tables are built the first time a runtime call uses a secp256k1 host function, in about 10 ms, instead
  of shipping as 1 MiB of precomputed points.

## 0.2.1

### Patch Changes

- a0387c9: The embedded light client answers `statement_subscribeStatement` the way a full node does: the subscription
  id is followed immediately by a snapshot batch carrying `remaining: 0`, empty when nothing matches, so a client that
  waits for the end of the replay before issuing its first query resolves rather than hanging. Live notifications still
  omit `remaining`, keeping a snapshot distinguishable from a gossiped statement.

## 0.2.0

### Minor Changes

- 087bdf6: The embedded light client holds at most 32 connections at once. A `connect` past that is refused with "the
  light client already holds 32 connections" instead of adding another chain, request queue, response stream and frame
  channel that nothing will release. Closing a connection hands its slot back.

  The ceiling is a backstop against connections a consumer never closes, not a budget to spend: the bundled catalog
  resolves eight chains, so one reused connection per chain stays well under it.
