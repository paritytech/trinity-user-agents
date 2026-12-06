# @parity/truapi-host

## Unreleased

### Patch Changes

- Integrate TrUAPI 0.30 while retaining Epoca Chat, Profile, Coinage, PGAS and
  JAM peer transport. Migrate authenticated Epoca 0.26 core-storage keys and
  retire experimental permission decisions so those capabilities request fresh
  consent; released permission identifiers remain unchanged.

- Keep monitoring accepted Lite username claims until chain ownership is confirmed
  or the wallet activation is disposed. Recover from transient chain-read failures
  without resubmitting registration or reporting a fixed polling cutoff as failure.
- Preserve per-product game reminder callbacks across the worker boundary, and
  keep test-host resource/preimage policy changes from invalidating the active
  local identity or interrupting an in-flight Lite username claim.
- Integrate the 0.26 role-specific runtime contracts while retaining native Chat,
  local identity, receiving, and session teardown protections. Signing-host subtree
  keys are derived synchronously; pairing-host key requests remain asynchronous.
## 0.33.0

### Major Changes

- 568580c: Add the Chat Extension v2 methods and types to `chat`. A product changes a room with `setRoomMetadata` (name,
  description, icon and the text of an empty room), `setRoomPreview` (sort time, badge, which can be an image, pinning,
  the preview line or an activity line such as "Ben is typing"), `deleteRoom` and `updateFeed`, which also deletes a
  message. The preview line comes from a `ChatPreviewMessage`, a message without reactions that names the message it
  replies to by id. The host asks a product questions that the product answers through `onMessagesQuery`, `onUserAction`
  and `onReactionsQuery`. Each handler returns one result, `ok` with the answer or `err` with the failure. A user action
  can delete a message. A message body can be `Custom`: the product draws it through `Renderer::render`, like a custom
  message it posts with `postMessage`.

  These methods are new in v0.2, so a v0.1 client cannot call them. Their errors name each failure and have no
  catch-all: a host failure arrives as `HostFailure`, and a request or an answer that does not pass the core's checks as
  `MalformedFrame`. A user action in a room that does not keep its messages in the product fails with `NotAvailable`.

  The host makes room ids. `createRoom` version 2 takes `roomIdSource`, the product's own name for the room, and
  `config`, the parts of the room the product serves (its messages, who reacted and the reports of what the user saw).
  It answers `roomId`, the blake2b-256 hash of the product and that source. Every later call names the room with that
  `roomId`, so a product that names a room with its own string must keep the id that `createRoom` returns. A host's
  `createChatRoom` callback receives the derived `roomId` and answers only the registration status. Each `createRoom`
  replaces the configuration of the room, also for a room that exists, so a product declares its rooms again each time
  it starts. A room that `createRoom` version 1 creates keeps the `roomId` that the product gives, because a version 1
  answer carries no id and the product names the room with that id in its later calls. A host's `createChatRoom`
  callback then receives that id. `postMessage` and `setRoomFooter` keep their shapes and versions, so a product built
  against the earlier client calls them the same way through the client a host injects.

- 9522d1b: The mock host reports a chain as supported only when it serves it: `onlyServedChains` (Rust
  `MockConfig::only_served_chains`) defaults to `true`, so `featureSupported` answers from `servedChains`. The test
  fixture fills `servedChains` from `networks` and `chain`, and otherwise from the chains in `runtimeConfig.testStack`.
  An explicit `mock.servedChains` replaces that list. A suite that proxies a chain through `mock.chainProxies` without
  declaring it lists its genesis in `mock.servedChains`, and `onlyServedChains: false` reports every chain as supported.
- 2d5fa6f: A contact handle from `contacts.pick` is scoped to the calling product: the same contact has a different
  handle in every product, and the same one on every host of the user. A handle from another product, or one picked
  before this release, does not resolve. `HostContactLookup.handle_key` is per session and product, so a host that keeps
  handle hashes keeps them per key.
- d6f465b: A `TestStack` needs an `id` and a `generation`: the stack's identity and the run of its chains, which a host
  with a bundled descriptor takes from the stack's pointer and descriptor. `mockTestStack()` uses `mock` for both. A
  stack the fixture builds from `networks`, or `liveChain` returns, names its `generation` after its genesis hashes in
  lowercase, and keeps `mock` while those are the mock chains.

### Minor Changes

- 8f2509f: Native hosts recover NFT purses after a reinstall. While a session is active, the core reads the
  installations the seed registered in the stack's `AccountDataStore` contract and walks their purses on Asset Hub
  together: the main purse, then purse ids from 0 until 10 in a row are empty under every earlier installation, each
  purse until more than 1000 keys in a row hold nothing. Keys that hold an NFT return under their purse, and a purse
  with no record is recreated, owned by Root and named `Recovered purse <id>`. Creating a purse waits while any
  registered installation is unfinished. Hosts change nothing.
- 83afd9e: `notifications.sendPushNotification` takes an optional `title`, shown in place of the product id. Only a
  trusted product may set one. The core trims whitespace and zero width characters from the title, drops one that is
  then empty and the title any other product sends, and the call still succeeds. The client sends a request without a
  title as v0.1, so hosts that predate v0.2 keep serving it; a titled request needs a host that serves v0.2. A domain
  error comes back tagged `V2` whichever version was sent.

  Hosts receive the title as `HostPushNotificationRequest.title`, which is absent unless the core let it through. The
  app hosts show the product id when it is absent. The mock host records it as `NotificationLogEntry.title`, and the CLI
  prints it above the notification text.

- 8f2509f: The `trinity-stack` crate's `Descriptor::contract_address` returns the address of a contract the descriptor
  names in `contracts`. The core's `Stack` exposes the `AccountDataStore` contract, where each seed registers its
  installations, as `account_data_store`, or `None` when the stack names none.
  `truapi-host stack bundle --skip-same-projection` counts `contracts` as read, so a published copy that changes only
  them is still written.

### Patch Changes

- 15eb4eb: The native durability engine composes transactions: a deferred transaction can wait for other transactions on
  the same chain, and is built once each has taken effect at a best block. Each dependency either cascades its failure
  to the dependent or leaves the dependent to its policy, which sees how every dependency ended. A dependent whose
  attempt fails while a dependency has not taken effect, as after a reorg, waits for it again. The JavaScript API and
  wire protocol are unchanged.
- be155df: Rust embedders hold the user's root entropy as `truapi::host_logic::root_entropy::RootEntropy`, built once
  from the bytes a host hands over. Every derivation is a method on it, and local session activation takes it in place
  of raw bytes. The wasm and UniFFI entry points still take bytes. Derived keys and addresses are unchanged.
- 405f7be: Simplify the native durability engine: each domain is registered with its chain, oracle and one policy, a
  recovery pass asks each oracle once without the domain's history, the builder alone starts and stops one worker per
  domain, each transaction cools down on its own before a rebuild, groups only label transactions for listing, and a
  transaction has at most one follower. Transactions of an unregistered domain stay as they are instead of being
  abandoned. Deferred (formerly scheduled) transactions keep their status names. The JavaScript API and wire protocol
  are unchanged.
- Updated dependencies [cc9c407]
- Updated dependencies [c9bd7c0]
- Updated dependencies [090d276]
- Updated dependencies [568580c]
- Updated dependencies [b59c82d]
- Updated dependencies [4ad5f6a]
- Updated dependencies [3b2e486]
- Updated dependencies [3080698]
- Updated dependencies [db2a45b]
- Updated dependencies [9522d1b]
- Updated dependencies [2d5fa6f]
- Updated dependencies [83afd9e]
- Updated dependencies [9f83c66]
- Updated dependencies [fef6583]
- Updated dependencies [8f2509f]
  - @parity/truapi@0.33.0

## 0.32.0

### Major Changes

- 90dbd11: Product account operations on both host roles go through `HostAccounts` over an `AccountHolder`:
  `WalletAccountHolder` on a signing host, or `RemoteAccountHolder` on a paired host, which sends wallet operations to
  the phone. `ProductAuthority` is removed. `HostAccounts` binds each call to the calling product and the current wallet
  activation, confirms signing, transaction, VRF and allocation requests with the user before the account holder acts on
  them, and keeps the grants it was issued.
  - A paired host answers `NotAvailable` for an allocated resource whose grant it cannot keep, instead of failing the
    whole allocation.
  - A paired host keeps its Bulletin allowance key when a refresh fails, and replaces it once the phone issues a new
    one.
  - A signing host keeps the Bulletin allowance key it issued for the current wallet activation, and serves later
    requests for it from memory.
  - The VRF signing prompt waits for the user's answer on both roles. The call's deadline bounds only the exchange with
    the account holder that follows.

- dd86dab: The host runtime gains `clearProductState(productId)`, which forgets one product: its grants, Allow once
  answers and keys, and the values it wrote to product storage. Stop the product's executions first, since a value
  written after the clear is kept. Storage is cleared through a new required callback,
  `productStorage.clearProduct(productId)`, which removes every value the product owns and is idempotent. A subscription
  to a removed key then sees it empty.

  Every key the core hands a host for a product's values starts with
  `truapi:product-storage:v1:<UTF-8 byte length of the id>:<id>:`. A host with one shared store removes the keys with
  that prefix. A host that keeps a store per product drops that product's store.

  The Swift and Kotlin bridges gain `clearProductState(productId:)` on `TrUAPIHostRuntime` and
  `clearProductStorage(productId:)` on `HostBridge`. The core calls it on the bridge the runtime was built with, since a
  product that is not running has no bridge of its own. A bridge that does not override it rejects the call, so
  `clearProductState` fails on that host.

- f73c18e: The game product, Jollity (`dim2` on every network), reads the dotNS usernames of the unblocked chat contacts
  of the user with `contacts.usernames({})`, which answers `{ usernames }` without a prompt. Any other product, and a
  host that lists no usernames, gets `Unsupported`. While nobody is signed in, Jollity gets a domain error with the
  reason `No active session`.

  A JS host serving contacts passes `contactUsernames` beside `contacts` and `pickContact`. The `contacts` host
  callbacks now require `contactUsernames`, so a TypeScript host that serves contacts fails to compile until it adds it,
  and one that cannot list usernames returns `{ tag: "Unsupported" }`. Native hosts get `contactUsernames` on
  `ContactsHostBridge` with a default that answers `Unsupported`.

- 7774baa: `RendererNode::Materials` replaces `Effect`, which is removed with `EffectProps` and `Rainbow`. A `Materials`
  node names materials by ID with their arguments and holds the content they draw over. Hosts draw it as its children
  for now, and refuse a tree that still carries `Effect`.

  `system.featureSupported` takes a `Materials` question (format version, features). Products ask it before sending
  materials. A host answers yes only when it draws them. A host built before this release cannot read the question and
  answers with an error, which products read as no.

  `renderer.failureSubscribe` reports `Materials` nodes that fell back, on a host that answers yes.

  Native hosts map `RendererNode.materials` and answer `HostFeatureSupportedRequest.materials` in their exhaustive
  switches.

- 704fb2e: `getDeviceEncryptionKey()` and `SessionUiInfo.deviceEncPublicKey` name this device's own encryption key. On a
  paired host it is the key from the pairing QR, which the wallet registered: `undefined` before pairing, and new with
  every login. The paired wallet device's key is `SessionUiInfo.peerDeviceEncPublicKey`.
- 543ec13: Native hosts consume public profiles through a cancellable finite stream with explicit resolution options.
  Android avatar views collect cached and refreshed metadata independently of Coil image loading and preserve the
  displayed image during replacement.

  Breaking for Rust and Kotlin consumers: one-shot public-profile resolution is unavailable. Rust callers use
  `observe_public_profile(username, options)` and Kotlin callers collect `observePublicProfile(username, options)`.
  Swift callers use `resolvePublicProfile(username:options:)`, which returns an `AsyncThrowingStream`.

- 47f60df: The wasm core fetches newer copies of its Trinity stack descriptor while it runs. Breaking for a host that
  uses the raw glue: `WasmPairingHostRuntime`, `WasmSigningHostRuntime` and `WasmProductRuntime` have no constructor.
  Build each with `await WasmPairingHostRuntime.create(callbacks, hostConfig)` instead, which resolves once the core has
  read its stack record from the host's core storage, or after a few seconds without it. Hosts built with
  `createWebWorkerPairingHostRuntime` need no change.

  A host passes two raw callbacks to `create`, typed as `StackCallbacks`: `fetchStackDescriptor` makes the HTTP request,
  and `stackChanged` receives a `StackStatus` at start and on each change. The core asks for a fetch once its copy is an
  hour old, which is at start unless its stored copy was fetched less than an hour ago, and on `refreshStack()`, and
  `stackStatus()` returns the current status. A `WasmProductRuntime` built on its own does not refresh. The core keeps
  the last copy it verified in core storage under the new `StackRecord` key. A newer copy that changes a genesis hash,
  the network, the TLD or the generation sets `restartRequired` once it is stored, and applies once the runtime is built
  again. `StackStatus.generation` names the generation the core runs, for a host to key cached chain data by. Without
  `fetchStackDescriptor` the core stays on the copy it started from. The `/web` worker runtime does not pass these
  callbacks yet.

- 4ea389e: The core refuses a stack without an Asset Hub chain, as it does one without People or Bulletin.
  `TestStack.assetHub` is required, and the native `PublicProfileError` has no `AssetHubNotConfigured` case.

### Minor Changes

- fb1ed6d: Adds `ImageSource::Inline`, an image carried in the renderer tree itself, so a product can draw a picture it
  makes at run time. It is PNG, JPEG or WebP and at most 64 KiB, and in JSON its bytes are a `0x` hex string. A host
  built before this release cannot draw a tree that uses it.
- bdc258a: Native hosts keep materials in the core database. The core reads a material from Bulletin itself, over its
  own Bulletin connection, and keeps only text that hashes to its ID. Materials a saved Pocket face draws are never
  evicted, and the rest share 4 MiB. At start-up the core fetches the materials saved faces draw and the database lacks.
  Hosts change nothing.
- ec663ec: Native hosts can resolve the materials of any tree: `resolveMaterials` on the runtime and on a product
  execution reports, for each `Materials` node, whether it is loading, ready with its shaders for the platform (Metal on
  iOS, GLSL ES elsewhere), or drawn plain and why, and takes the app's reports of shaders or images it could not use.
  `materialNoise` and `checkMaterialImage` go with it. Products now get `Renderer::failureSubscribe`, and the materials
  question answers yes when the host sets `HostRuntimeConfig.materialsEnabled`, which is off by default, so hosts change
  nothing until they turn it on.
- 56f7a7e: Native hosts keep the Trinity stack descriptor current while the runtime runs. A host installs
  `NativeStackCallbacks` with `set_stack_callbacks`: `fetch_stack_descriptor` makes the HTTP request and `stack_changed`
  receives a `StackStatus` at start and on each change. `stack_status()` returns the current status and
  `refresh_stack()` asks for a fetch now. The core keeps the last copy it verified in its database and starts from it
  when it is newer than the bundled one. Without the callbacks the core stays on the copy it started from.
- 8c61cfa: `nftPurse.listCheques` returns every cheque the calling product created on this host, oldest first, exactly
  as `createCheque` returned it, with the purse its items left, its destination and its creation time. A product that
  lost a cheque can deliver it again or revoke it.
- fb1ed6d: The core serves the card back. `expandedCard.setBackShown` reaches the host through the new
  `HostBridge.setExpandedCardBackShown`, which defaults to `unsupported` and answers with the new
  `ExpandedCardTurnOutcome`. The core keeps a card's back beside its front, and `pocketCardFace` takes a side that the
  Kotlin and Swift wrappers default to the front. A product connection receives a press on a back only once it has drawn
  that back. The core empties the bytes of an inline image a host must not draw, in rendered trees and in face files, so
  it draws as empty space.
- fb1ed6d: Adds the back of a Pocket card. `RenderContext` gains `PocketCardBack`, the context a product draws a card's
  back on and receives presses on it under. A product built before this release cannot decode it, so a product declares
  `back` only once it is on this release. `expandedCard.setBackShown` lets the widget under an opened card turn it to
  its back or its front, and a host that cannot turn cards answers `Unsupported`, as every host does in this release.
- afa0811: Native hosts observe public profile metadata as a finite stream. Required resolution options let callers
  force a dotNS lookup and suppress stale stored values independently. Stored metadata arrives first unless suppressed;
  a changed chain result follows when the record needs refreshing or the caller forces a lookup. An unchanged result
  renews freshness and is emitted only when no stored value was emitted. The core retains up to 1,000 records by last
  use, independently of its one-hour freshness policy. Hosts cache verified image bytes separately by CID through the
  Bulletin image loader. Native observations report completion and typed errors and support cancellation; the Rust WASM
  stream resolves one profile without a record cache.

### Patch Changes

- 1fa2e92: Every open action subscription of a product connection now hears each action. Before, a new `actionSubscribe`
  on the same connection silently replaced the previous one, so a product that subscribed more than once only heard
  actions on its newest subscription. Closed subscriptions are dropped, and with none open, actions are still buffered
  for the next subscriber. Actions buffered while no subscription was open still go only to the next subscription, not
  to every one opened after it; a follow-up will handle those. A product that calls `actionSubscribe` again without
  ending its old stream now gets each action on both streams, where the old stream used to end.
- 3ba496e: Native hosts keep only materials that pass format version 1, read as Shaderlab's reference parser reads it. A
  material of a format version or feature the core does not read is reported as unsupported, and a broken one as
  invalid. Hosts change nothing.
- 3b6942c: Native hosts build each material's shaders: the GLSL ES 3.00 an OpenGL ES app compiles, the same shaders
  Shaderlab's own compile step writes, and their Metal translation through naga, with where each uniform and texture
  goes. Nothing calls this yet, and hosts change nothing.
- d19447a: A pairing host sends one `ProductSubtreeRequest` to the paired signing host per SSO session and product while
  one is in flight, and every caller waiting for that subtree takes its answer: `account.get_account`, AutoSigning
  allocation, and the host's own subtree lookup. A request made after it settles asks again, so a failed fetch is not
  remembered. A cancelled caller leaves the others waiting, and cancelling the last one withdraws the request from the
  signing host.
- b39f728: Shared host operations emit `host_runtime.<method>` trace names on both roles. Rust embedders construct
  `HostRuntime::<PairingHost>::new(...)` for a paired wallet or `HostRuntime::<SigningHost>::new(...)` for a local
  wallet.
- c9f9250: The wire debugger link lives in its own module, so `@parity/truapi-host/worker-runtime` exports only the
  worker entrypoint.
- Updated dependencies [b6c9e41]
- Updated dependencies [f73c18e]
- Updated dependencies [fb833d9]
- Updated dependencies [db367fd]
- Updated dependencies [5710f49]
- Updated dependencies [12ff192]
- Updated dependencies [ef6c4de]
- Updated dependencies [be15021]
- Updated dependencies [ed0b17b]
- Updated dependencies [c45e73a]
- Updated dependencies [0fd13a7]
- Updated dependencies [18ea313]
- Updated dependencies [12386cf]
- Updated dependencies [fb1ed6d]
- Updated dependencies [0be1fba]
- Updated dependencies [7443158]
- Updated dependencies [7774baa]
- Updated dependencies [95d3229]
- Updated dependencies [8c61cfa]
- Updated dependencies [ed0b17b]
- Updated dependencies [fb1ed6d]
- Updated dependencies [fb1ed6d]
- Updated dependencies [d19447a]
- Updated dependencies [f6dc8f0]
  - @parity/truapi@0.32.0

## 0.31.0

### Major Changes

- a0db061: A product can dock one of its own cards in the footer of a room it created by setting the footer to `Card`
  with a `ChatCustomMessage`, and replaces or clears it by setting another footer. The host draws the card through the
  product's renderer with a new `ChatRoomFooter` render context, and a press inside it reaches the product's
  `rendererActionSubscribe` with that context.

  A TypeScript caller of `setRoomFooter` passes the footer as a tagged value, for example `{ tag: "TextInput" }`. The
  plain strings `"TextInput"` and `"Empty"` stay accepted and go out as those tagged values, so a published worker keeps
  working. Decoded footers are always tagged.

  The exported `RenderContext` and `ChatRoomFooter` types are the v0.2 ones, with the `ChatRoomFooter` render context
  and the `Card` footer, and the v0.1 ones are exported as `V01RenderContext` and `V01ChatRoomFooter`.

  A host serving chat reads `footer` in `setChatRoomFooter` as a tagged value, and native hosts handle the `Card` case
  of `ChatRoomFooter`.

- 5fd8dfc: A native wallet with its own SSO transport opens one service per peer with `openSsoService`, which replaces
  `handleSsoRequest` on the host runtime. Each service is bound to the wallet activation that authenticated the peer, so
  after a lock or wallet switch it answers not-connected instead of using the new wallet. `handleSsoControl` applies a
  `Cancel` at once, so it reaches the request it withdraws instead of waiting behind it.
- 7cb581f: The core takes its chain configuration from a Trinity stack descriptor. `ProductRuntimeConfig.stack` replaces
  `people`, `bulletin`, `assetHub` and `networkSuffix`: `pointer` is the stack's link
  (`polkadotapp://stack?key=0x…&url=…`), `descriptor` the bytes of the signed copy the host build bundles, and
  `allowsReservedValues` whether the build may run a stack on Polkadot's genesis hashes or the `dot` TLD. The core
  verifies the copy against the pointer's key and refuses a pointer without a key, a descriptor without a People or
  Bulletin chain, and a reserved value the build does not allow. `getChainInfo` answers from the descriptor's `chains`
  and `network`, so the `supportedChains` host callback and the `HostChainSet` and `HostChainEntry` types are removed.
  The test host runs a stack built from its parts: `mockRuntimeConfig()` returns a `testStack` over the `MOCK_GENESIS`
  chains, which only the `wasm/testing` bundle reads, `startTestHost` and `createMockClient` take
  `Partial<MockRuntimeConfig>` overrides, `fromNetworks` and `liveChain` build it from their chains, and
  `MockHostConfig.servedChains` replaces `supportedChains` as the genesis hashes `featureSupported` answers from under
  `onlyServedChains`.

### Minor Changes

- 7679e5f: Adds `ImageSource::Inline`, an image carried in the renderer tree itself, so a product can draw a picture it
  makes at run time. It is PNG, JPEG or WebP and at most 64 KiB, and in JSON its bytes are a `0x` hex string. A host
  built before this release cannot draw a tree that uses it.
- 5ba5669: Adds the back of a Pocket card. `RenderContext` gains `PocketCardBack`, the context a product draws a card's
  back on and receives presses on it under. A product built before this release cannot decode it, so a product declares
  `back` only once it is on this release. `expandedCard.setBackShown` lets the widget under an opened card turn it to
  its back or its front, and a host that cannot turn cards answers `Unsupported`, as every host does in this release.
- 3430e33: Native hosts load contact avatars with `loadImage` and a `Username` reference. The core caches dotNS profile
  records for one hour, with an optional forced refresh, and loads avatars through the shared Bulletin image loader. The
  result carries verified bytes, their format and the CID content key. A missing avatar is `ImageError::Unavailable`.
  The Rust WASM resolver reads the chain without a record cache.
- 1b4c8c3: Add `@parity/truapi-host/node`, the pairing host for a Node process such as a CLI.
  `createNodePairingHostRuntime` takes the same callbacks and options as `createWebWorkerPairingHostRuntime` and returns
  the same runtime, with the core in a `node:worker_threads` thread and its WASM read from disk.
  `createHeadlessHostCallbacks` supplies the capabilities a host without a screen does not have, and builds V4
  transactions unless the host passes its V5 chains as `extrinsicVersion`. The core reads its ring-VRF module from disk
  when it is loaded from a `file:` URL, so the core loads under Node without `fetch`. The core bundles declare
  themselves ES modules, so Node loads them without a warning, including Node 22 releases that do not detect module
  syntax. `./web` reads the dev log level from `localStorage` only when that is usable, which it is not on Node 25
  without `--localstorage-file`.

### Patch Changes

- 6e0e689: Bind native background tasks to the host's Tokio runtime and schedule browser tasks on the local WASM
  executor. Rust embedders construct `truapi::Spawner` with a runtime handle on native targets or `Default` on WASM, and
  submit futures with `spawn`.
- 0fbc7f0: A paired host sends each wallet operation through `RemoteAccountHolder`, which turns it into an SSO request
  and keeps the paired copy of the phone's ring-VRF registrations. Paired session changes hold back the host's grant
  writes: a login, a restored or external session and a sign-out finish revoking the previous session's grants and
  clearing its stored auth session before the next session is installed, and a deletion that failed is retried first. A
  login that another activation replaced is not installed, and activating an external session reports an error when the
  previous session's cleanup fails. A cancelled SSO request is withdrawn from the phone even when the wait for its
  answer is dropped.
- 52a7335: A paired signing host keeps serving when its connection to the People chain drops. It retries an
  acknowledgement, a pairing answer or a disconnect notice for about 15 seconds. If an acknowledgement still fails, it
  ends the session and answers the request once it reconnects. It retries a response until the People chain takes it,
  because the request has already run. A response the People chain refuses is published again when the request is
  delivered again, without running the request a second time. A light client that finds no peer to take a statement
  counts as an unreachable People chain.

  `truapi-host signing-host exec '/pair <link>'` restarts the responder after a failure and exits only when the paired
  host disconnects. It waits 1 second before the first restart, doubling up to 30 seconds. A session it cannot serve at
  all, such as one without an active local session, ends `/pair` with an error instead of restarting.

- Updated dependencies [9646fa5]
- Updated dependencies [a0db061]
- Updated dependencies [d504e3b]
- Updated dependencies [bc8f528]
- Updated dependencies [1038b44]
- Updated dependencies [95ee87f]
- Updated dependencies [939ef4b]
- Updated dependencies [be0f333]
- Updated dependencies [7679e5f]
- Updated dependencies [5ba5669]
- Updated dependencies [0d63024]
- Updated dependencies [52a7335]
  - @parity/truapi@0.31.0

## 0.30.0

### Major Changes

- 141ff32: Legacy-account sign payload, sign raw and create transaction reviews carry the account the core resolved the
  signer to: the wallet's identity account or the product's account at index 0, so a host knows the signer without
  resolving the request's address itself. Android's signing sheet uses it.

### Minor Changes

- baf831f: `createTransaction` moves to v0.2 and adds a `ChainUnavailable { reason }` error for a chain that stays
  unreachable, such as during a halt. Nothing was signed, so a product can retry on it, with a bound on the attempts. A
  paired wallet answering through the TrUAPI core reports a chain it cannot reach the same way. v0.1 callers still get
  `Unknown`. A product built against this version needs a host that serves v0.2. Hosts from 0.27 refuse it with
  `UnsupportedVersion`, which products see as `Unsupported`, and earlier ones answer with `MalformedFrame`.
- 6cd2e50: Native hosts load images with `loadImage(reference)`. The core reads a Bulletin blob by CID over its own
  Bulletin connection, returns it only once it hashes to the CID, passes on PNG, JPEG, GIF and WebP up to 2 MiB and 4096
  pixels per side, and rejects bytes in a format other than the one the reference declares. The result carries the
  bytes, their format and the CID as a content key. The browser core does not expose it.
- 0caf6b0: `testHost.setLoginBehavior("success" | "reject", account?)` answers a product's login request while the test
  host is signed out, as a user would on a real host. `"success"` signs in the first account, or the one named, and the
  product gets `Success`. `"reject"` answers `Rejected`. Unset, a signed-out host still answers `Rejected`, unlike
  `@parity/host-api-test-sdk`, which approved by default, so a suite relying on that calls
  `setLoginBehavior("success")`. A withdrawn request is answered `Cancelled`, and `signOut`, `switchAccount` and
  `setAccounts` wait for a sign-in a request started. The test host page answers the request itself, so the core is
  unchanged, and a request made while signed in still reaches the core, which answers `AlreadyConnected`. The type
  `setLoginBehavior` takes is exported as `LoginRequestBehavior`.
- f108863: `setConfirmUserActions(confirm)` on the mock host and the Playwright `testHost`, and
  `set_confirm_user_actions` on the Rust `MockPlatform`, change how reviews are answered while a test runs, so one test
  can decline a signature without a fixture booted with `confirmUserActions: false`. A permission the core has cached
  keeps its answer, and `reset` restores the configured value.
- b1ddf79: The test host passes a deep link on to the product: the host page's path, its hash and every query parameter
  it does not read as its own configuration reach the product's URL, as on a real host. `testHost.openDeepLink(link)`
  opens the product at a link from the Playwright fixture, so one fixture serves every link, and
  `deepLinkUrl(hostUrl, link)` from `@parity/truapi-host/testing/server` builds the same URL for a suite that starts the
  server itself.
- 0ea8ae3: Additions to the test host:
  - A preimage lookup is live. `seedPreimage` delivers the value to lookups already open for its key, once, so a product
    that subscribed before the seed receives it. The Rust `MockPlatform::insert_preimage` does the same.
  - Product storage can be seeded. `productStorage` on the fixture and the host page config holds entries before the
    product loads, for state a product reads once at startup, and a reload or `reset()` starts from it again.
    `seedProductStorage(key, value, productId?)` on the host page and the fixture writes an entry while the product
    runs. Both take the product's own key; the core builds the stored key through the new `productStorageKey` WASM
    export. `MockHost.writeProductStorage` and `MockPlatform::write_product_storage` store an entry under the core's key
    without counting as a host call.
  - `createTestHostServer` accepts `networks` and `chain` and expands them the way the fixture does, with explicit
    `mock` and `runtimeConfig` values winning. They need `productUrl`, as does every other page option, such as `mock`,
    `accounts` and `productStorage`. Without one the server returns a bare base, so it refuses them rather than dropping
    them. A value that only restates a default, such as `allowances: "granted"`, passes. It refuses a `uri` account as
    the fixture does.
  - `loopbackStatements: true` with no `networks` or `chain` is refused on the fixture and the server, since no declared
    chain could carry the statement store.

- 5d51bd0: `injectStatement` takes a statement's `channel`, `expiry` and `decryptionKey`, and the entries
  `getStatements` and `getSubmittedStatements` return carry them, so a suite can inject a statement with those fields
  and assert on the ones a product submits. `expiry` is a bigint, since the store packs a timestamp into its high 32
  bits. A topic, channel or key that is not 32 bytes, and an expiry outside a `u64` or given as an unsafe integer, is
  refused rather than encoded into a statement the store would misread.
- 0ea8ae3: The mock host can report chains it does not serve as unsupported. `onlyServedChains: true` answers
  `featureSupported` from `supportedChains`, as a real host does, so a product's "network unavailable" path is reachable
  on a host that serves no chains. It defaults to `false`, and becomes the default in a later breaking release. The Rust
  `MockConfig::only_served_chains` is the same option.
- 81c6cd7: `@parity/truapi-host/markers` exports `CORE_MARKERS`, the core's marker table keyed on the dotted target, so
  a web host reads what may leave the device from the same list the bindings carry to iOS and Android rather than
  keeping a copy of its own. It sits on its own subpath so reading the table does not pull in the host runtime.

### Patch Changes

- 88cf440: A statement allowance or PGAS transaction that the pool drops or finds invalid fails as soon as the node
  reports it, rather than after the two-minute submit timeout.

  In the `truapi-host` CLI, a light-client chain keeps running after its last connection closes, so it syncs once per
  process. Over RPC, a chain connection counts as dead after 50 seconds in which no data arrives at all, and a request
  waiting on it fails after 30 seconds in which no message arrives or makes progress, so a large message that is still
  downloading, such as a busy Bulletin block on a slow link, keeps both alive. The interactive status bar names the
  chain backend next to the network, as in `paseo-next-v2 (light-client)`.

- baf831f: While dotli redials a halted chain, the core retries the requests it refuses after 1, 2, 4, 8, 16 and 16
  seconds. `createTransaction` and other chain reads wait out a short halt instead of failing with
  `subscription dropped`. The error that ends a chain follow is logged at `warn`.
- 922fca5: Contract reads and writes share `EvmContractCaller`. Rust callers prepare a contract transaction with its
  signer, then execute the opaque request and wait for successful finalized dispatch. Revive wire types and resource
  estimates are private; dotNS reads retain their transport's block context and distinguish reverts from failed
  requests. Rust async trait implementations use `async-trait` directly.
- a51239b: Keep the pairing host's and the signing host's grants in one `HostGrantStore`. Resetting a product no longer
  ends other products' calls on a signing host or a session activation in progress on a paired host; it still discards
  grants that a request began issuing before the reset, including an allocation confirmed while the reset happened. A
  paired host now retries a failed deletion of a disconnected session's stored grants before the next session is
  installed.
- 5c8dbf4: A product that navigates its whole document inside an iframe host connects again.
  - `@parity/truapi`: a product addresses its iframe handshake to the embedding page's origin, taken from
    `location.ancestorOrigins` first. A referrer on the product's own origin, which is what a document loaded by the
    product's own navigation carries, no longer stands in for the host.
  - `@parity/truapi-host`: `createIframeHost` answers each new document's `truapi-ready` with a port of its own and
    moves the connection to it once the document sends a frame. `onPort` is called again with that port, and the
    function it returned for the previous port runs when it is replaced or the host is disposed. Each port is a new
    product session, so a host gives it a core connection of its own rather than piping it into the previous one. A
    stray ready from a document that already holds its port leaves its connection alone. With an opaque sandbox only the
    first document is connected, since a page the frame navigates to reports the same `"null"` origin as the product.
  - The test host gives each product document its own core, so a suite whose product sets `location.href` keeps talking
    to the host.

- 220baea: Refactor the Rust host runtime and browser provider to the workspace Rust guidance: unit tests live in their
  own files, lint suppressions are removed by fixing their causes, unused functions and derives are dropped, and
  truncating casts are checked. The JavaScript API and wire protocol are unchanged.
- 4b58ce1: Group the signing host's wallet code under `signing_host/wallet_account_holder`: account operations,
  allowance issuance and the renewal ledger with its native driver. Behavior is unchanged.
- 4b58ce1: A signing host's wallet lives in one `WalletAccountHolder`, the only reader of the root entropy, and it
  checks that the wallet activation a call began under is still installed each time it uses the keys. A wallet lock or
  switch now fails a VRF signature confirmed under the previous wallet, a transaction whose chain metadata was still
  loading, an alias or proof still preparing its ring, and a pairing answer still reading the device key, instead of
  completing them with the new wallet's keys or the old one's. A lock during a resource allocation fails the request
  instead of marking the remaining resources unavailable.
- Updated dependencies [951466e]
- Updated dependencies [c38ac5b]
- Updated dependencies [c38ac5b]
- Updated dependencies [88cf440]
- Updated dependencies [c38ac5b]
- Updated dependencies [f2175c9]
- Updated dependencies [baf831f]
- Updated dependencies [baf831f]
- Updated dependencies [a066379]
- Updated dependencies [f23a4e0]
- Updated dependencies [f23a4e0]
- Updated dependencies [e92024d]
- Updated dependencies [f23a4e0]
- Updated dependencies [f23a4e0]
- Updated dependencies [f23a4e0]
- Updated dependencies [f23a4e0]
- Updated dependencies [e92024d]
- Updated dependencies [e92024d]
- Updated dependencies [e92024d]
- Updated dependencies [e92024d]
- Updated dependencies [73fef81]
- Updated dependencies [5c8dbf4]
- Updated dependencies [6cd2e50]
- Updated dependencies [b19850d]
- Updated dependencies [c38ac5b]
- Updated dependencies [67eb927]
- Updated dependencies [81c6cd7]
- Updated dependencies [f23a4e0]
- Updated dependencies [e92024d]
  - @parity/truapi@0.30.0

## 0.29.0

### Major Changes

- b7b5ffe: Protocol and host APIs accept `ProductId` values for product identities. The TypeScript client exports a
  string brand and non-validating `asProductId` helper, with no WASM dependency. Host worker runtimes expose Rust-backed
  `parseProductId`; Swift and Kotlin construct immutable, native-owned values through the same Rust parser.

  Kotlin `ProductId.parse`, `ProductId.fromName`, `productId.executable` and `productId.owner` return
  `Result<ProductId>`, carrying a `ProductIdException` on invalid input. Callers must explicitly recover or propagate
  the failure.

  Kotlin `ProductId` is independent of Android parceling. Navigation payloads use an app-owned `Parceler<ProductId>`
  that writes the string value and validates it through Rust when restoring.

  Rust consumers import `ProductId`, `ProductIdError` and `PRODUCT_ID_MAX_BYTES` from the `truapi` crate root; these
  version-independent items are not exported through `truapi::latest`.

  Callers must pass typed IDs to product configuration, callbacks, proof contexts, registry queries, cross-product
  storage and NFT purse ownership. Valid IDs retain string wire and storage encodings. Malformed IDs in typed protocol
  fields fail decoding before dispatch. Persisted permission scopes and manifest labels keep their existing encodings.

  Native product-link and executable-name operations use shared Rust helpers. Product links must match the host-provided
  network suffix, including `.li` links. Both native hosts stop content loading on product-resolution failures or
  missing executables.

  The shared host execution enum is named `ExecutableKind` in Rust, Swift, Kotlin and TypeScript. Host consumers must
  update imports from `ProductExecutionKind`; its variants and wire encoding are unchanged.

### Minor Changes

- d730414: Native hosts keep the Pocket collection in the core database. The core stores which cards are in the Pocket
  and the newest face of each, and serves product Pocket calls from it. `HostRuntimeConfig.pinned_pocket_cards`
  (`pinnedPocketCards` in Swift and Kotlin) lists the cards the host pins, in the order they are listed. `addPocketCard`
  screens the card id and title as a product's, and refuses ones a product could not use with `PocketAddError`. The
  runtime gains `pocketCards()`, a stream of every card, pinned first, and `addPocketCard`, `removePocketCard` and
  `pocketCardFace`. The core keeps the newest face of a card from each Pocket card render, at most every two seconds and
  once more when the render stops. `PocketHostBridge`, the `pocket` argument of `openProductExecution` and
  `notifyPocketCardsChanged` are removed, `encodeRendererNode` and `decodeRendererNode` are removed, and
  `NativeRendererSubscription` is now `NativeSubscription`.

### Patch Changes

- 4e13a84: dotNS contract reads encode calls and decode return data through typed Solidity interfaces. A revert reason
  reads as `revert: <reason>` or `panic: <kind> (<code>)`.
- Updated dependencies [85ee8d8]
- Updated dependencies [ab108f7]
- Updated dependencies [aef8ba1]
- Updated dependencies [e8e2c17]
- Updated dependencies [e8e2c17]
- Updated dependencies [e8e2c17]
- Updated dependencies [d730414]
- Updated dependencies [b7b5ffe]
  - @parity/truapi@0.29.0

## 0.28.0

### Minor Changes

- 7a9b1e7: Native hosts can provide encrypted storage for the secrets the core keeps through the new
  `encryptedStorageRead`, `encryptedStorageWrite` and `encryptedStorageDelete` host callbacks, which default to a
  rejection. A missing key reads as absent; a store that cannot be read, or a value that no longer decrypts, is an
  error.
- 1136d53: Native hosts serve `NftPurse.createReceiveKey` and `NftPurse.createCheque`. `createReceiveKey` makes a
  one-time X25519 receive key into any purse, with no grant; its secret is kept in the host's encrypted storage, so a
  host that does not provide it cannot create receive keys. `createCheque` seals the secret of each item to the receive
  key or a static X25519 key and returns the cheque for the product to deliver; the items are spent from then on.
  `encryptedSecrets` is the ephemeral X25519 key, the 12-byte nonce, and the ChaCha20-Poly1305 ciphertext (HKDF-SHA256
  key) of the SCALE-encoded 64-byte sr25519 secrets in `items` order, each in schnorrkel's `SecretKey::to_bytes` form
  (scalar, then nonce), not the ed25519-expanded form. An ephemeral cheque id is
  `blake2_256("nft-purse/cheque-id" ++ receiveKey)`. `NftPurseCreateChequeError` gains `NoItems` and `OperationExists`,
  the latter for a second cheque with the same id from the same product. Handing off items of a purse the product does
  not own asks the user through `NftPurseDrain`, whose destination gains `Cheque`. The browser core answers both calls
  `Unsupported`.
- 860a5f4: Native hosts serve `NftPurse.deposit` and the new `NftPurse.staticReceiveKey`. `deposit` opens a received
  cheque and registers one move per item into the purse the product names, under the cheque id, which
  `observeOperationStatus` follows. An `Ephemeral` cheque may be deposited only by the product that made its receive
  key, and only into that key's purse: another purse answers the new `NftPurseDepositError.PurseMismatch`, and another
  product's receive key answers `CorruptedCheque`. A `Static` cheque opens with the key `staticReceiveKey` returns, the
  same for every product, so it is returned only with the identity disclosure consent `getUserId` asks for
  (`NftPurseStaticReceiveKeyError.PermissionDenied` otherwise). Any product may deposit a `Static` cheque into any
  purse, but items another deposit already moves answer the new `NftPurseDepositError.ItemsInUse`. Each move waits up to
  an hour for its cheque key to hold an NFT. The item secrets are kept in the host's encrypted storage, so each move can
  be signed again after a restart. The browser core answers both calls `Unsupported`.
- 54f55e6: Native hosts serve `NftPurse.listenOneTimePayment`, which replaces `listenForPayment`, and the new
  `NftPurse.listenPaymentInbox`. A sender publishes a statement whose data is the cheque sealed to the receiver's key:
  the ephemeral X25519 key, the nonce, then the ChaCha20-Poly1305 ciphertext of `SCALE(version: u8 = 0, topic, cheque)`.
  `listenOneTimePayment` watches `blake2_256("nft-purse/payment-channel" ‖ receiveKey)` for a receive key the product
  made, emits that channel, then the first cheque addressed to the key, and ends; another product's key answers
  `ReceiveKeyNotFound`. `listenPaymentInbox` watches
  `blake2_256("nft-purse/payment-inbox" ‖ identityAccount ‖ blake2_256(productId) ‖ inboxDomain)` for `Static` cheques
  sealed to the static receive key, emits that channel, then every cheque already stored as one batch, possibly empty,
  then each batch of new ones. Both emit cheques already deposited again while the store holds them, and end with
  `Other` when the connection drops. The browser core answers both `Unsupported`.
- 24f3157: Native hosts serve `NftPurse.rebalancePurse`, `NftPurse.transferItem` and the new
  `NftPurse.observeOperationStatus`. A chain operation takes an `idempotencyKey` the product chooses and returns once it
  is registered; a second call under the same key fails with `OperationExists`. `observeOperationStatus` follows any
  operation the product registered, by its key, until it is `Cleared` or `Incomplete`; deposits and refunds will be
  followed by their cheque id once they are served. Each transfer is a fee-less Scarcity transfer signed by its item
  key; an item a live transfer spends is no longer listed by `queryPurse`. Transferring items out of a purse the product
  does not own asks the user through the new `NftPurseDrain` confirmation review. `deposit` and `refund` take the same
  shape and still answer unavailable. The browser core answers the new calls `Unsupported`.
- 4a92efa: Native hosts serve `NftPurse.revokeCheque` and `NftPurse.refund`. `revokeCheque` moves the items at the keys
  of a cheque the product created back into fresh keys of its purse, and can be repeated to retry the keys whose move
  failed; another product's cheque answers `ChequeNotFound`, a cheque whose items a deposit on this device already moves
  answers the new `NftPurseRevokeChequeError.ItemsInUse`, and `NftPurseRevokeChequeError.Denied` is gone. `refund`
  returns the items a product deposited from a cheque to the cheque's keys once the deposit has settled, and answers
  which items move and which stay, with the new `NftPurseRefundError.DepositInProgress` and `ItemUnavailable`. Both are
  followed by `observeOperationStatus` under `blake2_256("nft-purse/revoke" ‖ chequeId)` and
  `blake2_256("nft-purse/refund" ‖ chequeId)`. Refunding out of a purse the product does not own asks the user through
  `NftPurseDrain` with the new `Refund` destination. A transfer now moves whatever its item key holds on its first
  attempt. The browser core answers both calls `Unsupported`.
- 5dfdb50: `NavigateDecision::Pocket` carries an `open` link's query parameters other than `product` and `card` in
  `page_query`, still encoded, and keeps them in `canonical_url`. A link with over 2048 bytes of them, or with
  characters a URL query cannot hold, is rejected. Swift code matching `.pocket` by position needs a slot for the new
  field.

### Patch Changes

- bbc7d8d: A chain call that fails because its connection dropped or closed carries the reason the transport gave, as in
  `remote_chain_spec_genesis_hash: RPC error: client error: json-rpc connection closed`. Each failed chain call is also
  logged as a warning with its failure kind, and a native host receives warnings and errors through `on_core_log` as
  `truapi.tracing.warn` and `truapi.tracing.error` lines, whatever the log level, each detail capped at 512 characters.
- f63cda7: Host-initiated methods returning `Result` generate asynchronous Rust callers and TypeScript handlers
  returning typed `neverthrow` results over one-item subscriptions. Calls support cooperative cancellation, startup
  buffering, and connection cleanup through the existing subscription transport.
- 38a51ce: A render stream the host opened fails with a host failure when its product connection closes, instead of
  finishing. A finished stream is a body the product completed, so the host keeps it as final; a failed one is a body
  the host can request again on the next connection. A product that ends a body itself still finishes the stream.
- bbc7d8d: A ring-VRF proof or signature refused as `NotAllowlisted` by the manifest check or the context check, or an
  alias read refused by the context check, is logged as a warning, so a native host receives it as a
  `truapi.tracing.warn` line. This covers the manifest check the runtime makes before a product call reaches the signing
  or pairing host, and each refusal is logged once, by the check that made it. The line names the reason, the
  `trustedProducts` entry checked, the proof context, where the manifest came from, and the scopes the entry lists. The
  source is the cache and its age in seconds, a fresh dotNS read, no Asset Hub, the dotNS lookup failure, or a timeout.
  A lookup that runs past the deadline of the product call is logged as a timeout, and a call the product cancels logs
  nothing. A context on another network from the key owner is logged with no source, since no manifest is read. An alias
  read the owner manifest does not grant still falls back to user consent and logs no warning. A caller, key handle or
  context that names no product is still refused without a line. The error a product receives is unchanged.
- Updated dependencies [bbc7d8d]
- Updated dependencies [f449b93]
- Updated dependencies [f63cda7]
- Updated dependencies [1136d53]
- Updated dependencies [860a5f4]
- Updated dependencies [54f55e6]
- Updated dependencies [24f3157]
- Updated dependencies [4a92efa]
- Updated dependencies [b1e64dc]
- Updated dependencies [2c8a677]
- Updated dependencies [c1a894d]
- Updated dependencies [2dfc294]
  - @parity/truapi@0.28.0

## 0.27.0

### Major Changes

- 0bd0f9b: Host integrations implement `requestWorkerTransition(productId, transition)` for worker lifecycle requests.
  `Start` requires the worker to run; `Stop` allows it to stop. Native Rust integrations use
  `request_worker_transition`, and the ledger controller is `WorkerController` with `install_worker_controller`.

### Minor Changes

- ff34f26: The core builds its own extrinsics through one builder: statement-store and long-term-storage allowances,
  PGAS claims, Bulletin preimages and the CLI's dotNS registrations. Every extrinsic is mortal, born at the finalized
  head for 64 blocks, and signs the genesis the host configured. Its version follows the new
  `transactionExtensionVersions` host callback, in the `extrinsicVersion` group: the chains the host builds as V5
  general transactions and the transaction extension pipeline each uses; every other chain is V4. A web host
  implementing `RequiredHostCallbacks` has to answer it; an empty list builds every chain as V4, which leaves the core
  unable to build the allowance, PGAS and dotNS extrinsics, since those exist only as V5. The `truapi-host` CLI answers
  People and Asset Hub on pipeline 1.
- d61da55: `system.info()` reports `truapiVersion`, the TrUAPI release whose runtime the host embeds, so a product can
  tag telemetry with it. The runtime fills it in on every host, including iOS and Android. A product built before this
  release ignores the field. A product built with it cannot decode the answer of an older host, so it should treat that
  error as the version being unknown.
- 8c23b5e: Add the `NftPurse` API. Native hosts create purses owned by the calling product and list an owner's purses,
  asking for the new `NftPurseRead` permission before showing Root's or another product's. Its other methods answer
  unavailable.
- e9b6d73: Native hosts serve `NftPurse.createItems` and `NftPurse.queryPurse`. `createItems` derives 1 to 1000
  receiving keys in a purse, on the hard path `//nft//<purse>//<installation>//<index>` under the installation the host
  reports through the new `currentInstallation` host callback. `queryPurse` pages through the keys that hold an NFT on
  Asset Hub at the best block, at most 100 at a time. Another owner's purse needs the `NftPurseRead` grant for both. The
  browser core answers both `Unsupported`.
- e6621cd: Account access, operation reviews and cross-product signature approvals go through one `ProductConsent` per
  runtime. An Allow once answer to an account-access prompt now covers that product's later requests until restart,
  lock, a wallet switch or that product's reset, only one account-access prompt is shown at a time, and a request that
  waited for it reuses the answer. Requests from a paired host share the phone's stored decisions and are always
  reviewed on the phone.
- 747865c: If a product sends a request in a version the host doesn't know, the host rejects it with an
  `UnsupportedVersion` error instead of failing to decode it, and the call fails as `Unsupported`. Older hosts still
  answer `MalformedFrame`.

### Patch Changes

- f67e9cb: The core closes a chain connection on which a request has waited 30 s with no frame arriving. The waiting
  requests fail with `json-rpc connection closed: no frame for 30s while a request waited`, the host is told to close
  the socket, and the next call opens a new connection without waiting for the host to miss a pong. The deadline
  outlasts the largest frame a chain sends on a slow link, the 1.3 MB Asset Hub runtime metadata, so a slow answer is
  not mistaken for a dead socket.
- 662da7f: Native hosts screen a product-supplied chat room icon through the core rather than reimplementing it.
  `screen_chat_icon` applies the rules `create_room` and `register_bot` already apply, for a host to call wherever it
  takes a room icon from a product, and raises `NativeChatFieldError`.
- f67e9cb: The SDK warns `[truapi] host link lost: <reason>` with the close reason each time its host connection drops,
  including each refused redial, and the host container warns `[truapi] host link back after N ms` when the link
  returns, timed from the first loss. The core warns when a json-rpc reply takes more than 5 s, when a json-rpc
  connection closes while requests wait, naming each with its age, and when `createTransaction` waits more than 2 s for
  the current block or cannot get it.
- f67e9cb: Every connection the runtime opens to a chain shares the output of the runtime calls that depend only on the
  runtime, such as the metadata. Products that start together and the transaction builder of the host download the 1 to
  1.5 MB metadata of each runtime once between them, keyed by the hash of the runtime code at the block they ask about.
  A product that asks while the download is on its way waits for it, and is told the operation is inaccessible if that
  download fails, so it asks again.
- c18c267: Runtime, CLI, and generated WASM host callbacks use shared error conversions while retaining protocol error
  variants and JavaScript rejection values. CLI storage and session failures retain nested causes, and allowance
  exhaustion is recognized through the error chain.
- f67e9cb: A call made while the SDK has lost its host connection waits for the connection it redials and is sent once
  that connection completes its handshake. A call or subscription whose frame already reached the host fails with
  `ConnectionResetError`, since the host may have started it. The waiting call fails with the same error when the SDK
  stops redialing: the page is hidden, the retries are spent, or the connection was disposed. The 120 s request deadline
  still bounds the wait.
- Updated dependencies [f67e9cb]
- Updated dependencies [b5e1aa4]
- Updated dependencies [0eb93a9]
- Updated dependencies [ff34f26]
- Updated dependencies [d61da55]
- Updated dependencies [f67e9cb]
- Updated dependencies [f231850]
- Updated dependencies [dce190f]
- Updated dependencies [8c23b5e]
- Updated dependencies [e9b6d73]
- Updated dependencies [0c77379]
- Updated dependencies [747865c]
- Updated dependencies [f67e9cb]
- Updated dependencies [c18c267]
- Updated dependencies [f67e9cb]
  - @parity/truapi@0.27.0

## 0.26.0

### Major Changes

- 8462d88: `parse_navigate` reads a Pocket deeplink as the host's own URL.
  `polkadotapp://pocket/add?product=<id>&card=<id>` and `polkadotapp://pocket/open?product=<id>&card=<id>` classify as
  `NavigateDecision::Pocket`, naming the product from the `product` parameter, and `polkadotapp://pocket` classifies as
  `NavigateDecision::PocketCollection`, which carries no `identifier`. A Pocket link with an action the core does not
  serve, or with no product or no card, is rejected. A product's own paths are App routes:
  `polkadot://<product>.<tld>/-/pocket/...` classifies as `DotName` and opens the product, so a product that links to
  the Pocket uses the new form. `navigate_to` passes a Pocket link without the `OpenUrl` grant other `polkadotapp://`
  links need.
- 8c6f4c9: `preimage.submit` raises no per-upload confirmation. The `PreimageSubmit` permission authorizes it:
  `AllowAlways` covers every upload, and `AllowOnce` covers a single upload. Allocating or renewing the Bulletin
  allowance may still ask the paired wallet. `UserConfirmationReview` has no `PreimageSubmit` variant and
  `PreimageSubmitReview` is not exported, so hosts that match on either remove that case; the remaining review variants
  keep their wire discriminants.
- 1a2efef: When the user refuses a resource allocation on the product's own host, the product receives a response whose
  outcomes are all `Rejected`, as RFC 0010 defines, instead of an error. A refusal on the phone for a paired host
  already answered this way.
- 7472b77: `development_createAccountProof` is not exported, and signing and pairing hosts derive every ring-VRF proof
  context from its product id. A `raw:` product id has no special meaning: its context is derived like any other
  product's, so a proof can no longer be bound to 32 caller-chosen bytes.

### Minor Changes

- 073b4f2: When a product signs with another product's account, the user is asked once for each kind of signature and
  each owning product, rather than for every signature. The approval lasts until the calling product is closed. This
  applies to payload, watermarked raw, transaction and statement proof signatures. If the user declines, the next
  signature asks again. Transactions that name contacts and unwatermarked raw bytes still ask every time. Only one of
  these prompts is open at a time, and a signature the user already approved does not wait for it.
- 7bf5a3e: Durable transactions can be scheduled before they are signed. A domain registers a `SubmissionPolicy`; a
  scheduled transaction waits in the ledger until the core's submission executor asks that policy to build it, then is
  broadcast and followed like a presigned one. A presigned transaction may name a policy too. When a transaction with a
  policy is proven failed, the policy decides whether it is built again instead of failing. `durable_work_changed(true)`
  also covers transactions waiting to be built, so the host keeps recovery running until they are. No domain schedules
  transactions yet.
- 28fa81c: A wallet-local session reads its usernames from the dotNS contracts on Asset Hub, the same lookup a paired
  session uses. Activation does not wait for it: the session starts under the lite username the host passes, if any, and
  when the dotNS record holds a name, the record's lite and full usernames replace it and the core reports them through
  `authStateChanged`. Hosts no longer need to read usernames from the People chain.
- 743f0ba: Add the `Motion` device permission. Products request it through `requestDevicePermission("Motion")` or the
  standard `DeviceMotionEvent.requestPermission()`, and the iOS host answers WebKit's motion request from the product's
  saved, one-use, or prompted decision. A host built before this release cannot decode `Motion` and rejects the request
  with a malformed-frame error, so products should treat that error as motion being unsupported.

### Patch Changes

- f1cfc42: Build and dry-run a Bulletin preimage transaction at a best block no older than the finalized block its
  mortality is anchored to, so the first submission of a session no longer fails with `BadProof` or `AncientBirthBlock`,
  or reads a stale nonce.
- 1a2efef: Before signing a Bulletin preimage submission, check that the product's Bulletin authorization can hold the
  whole payload, and ask for more first when it cannot, instead of waiting for the chain to reject the transaction.
- 10a36af: Anchor Bulletin preimage transaction mortality to finalized blocks so discarded forks do not invalidate
  signatures. Keep nonce lookup and dry-run validation at the best block.
- 19f5b48: Keep capability logic on latest protocol payloads and return responses, subscription items, and domain errors
  in the requested version. Local storage reads preserve V1 and V2 at the handler boundary.
- 9064140: Each product runtime holds its own chain connection, so a node's four-follow budget per connection is spent
  per product rather than shared across all of them. A product runtime's connections are torn down when it ends.
- eb57f87: A chain-head call or follow that fails because the chain connection closed, the follow was closed, or the
  product's connections were released reports that cause in its `HostFailure` reason, after the method name, instead of
  the method name alone.
- 11c6ceb: Keep each product's chain follows and transaction operations to itself: a product resolves only its own
  follow ids, cannot stop another product's transaction by its operation id, and releasing a product drops both.
- abfc1dd: Native hosts recognise a development server through the core. `parse_dev_server` reads an address a developer
  typed, such as `localhost:3000`, `10.0.2.2:3000` or `192.168.1.59:3000?product_id=humanity.dot`, and returns a
  `DevServerProduct`: the identifier the product runs under, the `http` origin it is served from, and the address to
  load. The identifier is the normalized `product_id` the address names, otherwise `localhost[:port]`. Only `localhost`
  and loopback or private IPv4 hosts over `http` qualify, and an address that does not raises `DevServerError`. Rust
  callers parse the address with `str::parse::<DevServerProduct>()`. A `localhost` identifier holds the core's
  development wildcard and a named one gets that product's accounts and storage, so hosts call it only in development
  builds. Native builds only.
- 8b58680: A paired session resolves its dotNS username again for accounts onboarded more than a week ago. Pending
  gateway claims count however old they are, because the PoP controller no longer expires them.
- 28fa81c: A session whose identity account holds only dotNS labels the PoP controller did not issue, such as a publicly
  registered name, resolves its username from the root key. Those labels are not usernames, so they no longer end the
  lookup with an empty result.
- 94628e3: Compile the automatic allowance renewal driver only on native targets while retaining allowance tracking in
  browser hosts.
- def1bb9: `payment.balanceSubscribe` checks the product's `BalanceAccess` again before passing on each balance, so
  revoking the grant ends the stream with `PermissionDenied`. The new `AlreadyExists` and `InvalidAmount` errors follow
  the existing variants, so `HostPaymentError` keeps the indexes it had before. The test host says why it cannot serve
  payments: the payment platforms are served only by native and Rust hosts.
- 81008a4: Statement Store, Bulletin and PGAS allowance allocation sign personhood operations through a
  `PersonhoodSigner`, so callers pass a signer instead of raw entropy.
- 6864e42: Allow `polkadotapp://` links through `system.navigateTo`, preserving payment parameters and requiring
  `OpenUrl` permission. Reject external `polkadot:` and `dot:` links.
- 33963a5: Keep each product connection's adapters, permissions and action channels in a `ProductConnection`, reach
  account operations through a `ProductAccounts` bound to that connection's product, and route login, logout and
  connection state through a `HostSession` trait split out of `ProductAuthority`.
- 93fee0a: `truapi-host` trims and lowercases the `productName` of a local product config before storing its grants, so
  `Peopl.Paseo` grants the same as `peopl.paseo`. The name must be a full product id: a bare label such as `peopl`, or a
  name such as `example.com`, stops the CLI at startup with an error, before any config is stored.

  Reading the cross-product signature permission for a target that is not a valid product id returns "not determined",
  and setting it returns an error.

- 93fee0a: A product id must be a name dotNS can register, or `localhost[:port]`. Each label is lowercase ASCII letters,
  digits and hyphens, does not start or end with a hyphen, and is at most 63 bytes, as the dotNS registrar requires. Any
  case is accepted and lowercased. An id such as `tést.dot`, `my_app.dot`, or one carrying an invisible character is
  refused wherever the runtime parses a product id.
- 1a2efef: A VRF request relayed from a paired host is always confirmed on the phone, even when the product it names
  holds a local AutoSigning grant.
- 33963a5: Apply every ring-VRF registry change through one prepared update under the registry's storage lock, and skip
  the storage write when the registry did not change. Test-host allocation controls live in one `TestResourceControls`.
- 822e310: Preserve the requested protocol version for all runtime responses, subscription items, and domain errors,
  including chat message failures and subscription interruptions, through one shared conversion boundary.
- 0e195c9: Run the pairing host's session selection, login and request channel in an `SsoRequestService`, and the
  signing host's pairing answers and served sessions in an `SsoResponderService`.
- a8623e2: Statement submissions and the Statement Store allowance paths run over the People-chain connection the chain
  runtime keeps open, so publishing a statement costs no WebSocket handshake. Statement subscriptions open their own
  connection.
- d24cf65: A product granted another product's ring-VRF key may now prove in, and read its alias in, the context of a
  third product whose manifest grants it `context` (or `all`). The third product must be on the key owner's network, and
  a refusal the user stored for that pair still applies. A third product that grants nothing stays refused:
  `NotAllowlisted` on the proof, `Rejected` on the alias read.
- 6ce480f: Trusted products (`peopl`, `dim2` and `stash`) get device permissions, such as notifications, without a
  prompt: the core does not call `device_permission` for them. They still need the OS grant. Stored device decisions do
  not apply to them, so per-product device toggles in the host have no effect.
- c843529: A blessed product signs raw bytes with the user's legacy account without a prompt when the bytes are signed
  inside the `<Bytes>` watermark, which cannot pass for a transaction's signing payload. The deprecated unwatermarked
  raw signing, payload signing and transaction creation with a legacy account still ask the user, as does every
  legacy-account signature for a product that is not blessed.
- Updated dependencies [10a36af]
- Updated dependencies [19f5b48]
- Updated dependencies [9a172e1]
- Updated dependencies [9064140]
- Updated dependencies [eb57f87]
- Updated dependencies [a8623e2]
- Updated dependencies [5ee4351]
- Updated dependencies [5ee4351]
- Updated dependencies [ddb729f]
- Updated dependencies [82db857]
- Updated dependencies [073b4f2]
- Updated dependencies [8b58680]
- Updated dependencies [28fa81c]
- Updated dependencies [7bf5a3e]
- Updated dependencies [eb035fe]
- Updated dependencies [eb035fe]
- Updated dependencies [eb035fe]
- Updated dependencies [eb035fe]
- Updated dependencies [eb035fe]
- Updated dependencies [28fa81c]
- Updated dependencies [743f0ba]
- Updated dependencies [98e4550]
- Updated dependencies [98e4550]
- Updated dependencies [98e4550]
- Updated dependencies [98e4550]
- Updated dependencies [def1bb9]
- Updated dependencies [6864e42]
- Updated dependencies [8c6f4c9]
- Updated dependencies [93fee0a]
- Updated dependencies [93fee0a]
- Updated dependencies [7472b77]
- Updated dependencies [822e310]
- Updated dependencies [6ce480f]
  - @parity/truapi@0.26.0

## 0.25.0

### Major Changes

- fd7926a: Add `chat.setRoomFooter`, which sets what a room the product created shows below its messages: the text
  input, or nothing for a room the product drives through actions alone. A host keeps the footer until the product sets
  another. A room the product did not create answers `UnknownRoom`, and a host that predates the method answers
  `Unsupported`. A host serving chat now implements `setChatRoomFooter`, and native hosts implement
  `ChatHostBridge.setRoomFooter`. Neither needs to check the room, because the core answers `UnknownRoom` before asking
  the host.

### Minor Changes

- 9fece5c: Native signing hosts follow presigned transactions to a verdict in the core. The core database gains a
  `durable_tx` ledger: a domain registers presigned mortal extrinsics, the core broadcasts them once committed, watches
  them, and decides every one it no longer watches from the chain, including those a previous process left live.
  `HostCallbacks` gains the required `durable_work_changed(pending)`, which the Swift and Kotlin `HostBridge` default to
  a no-op; while it reports `true` the host keeps a background task running that awaits `runDurableRecovery()`. No
  domain registers transactions yet.
- 84282d0: Serve `scanner.scan`. A host supplies the optional `scanner` callbacks to draw its viewfinder, and the core
  checks each request and each answer. The mock test host serves a scanner when created with a `scanner` answer, and
  `setScanAnswer` changes the next one. `contacts.pick` now stops waiting when the product cancels.
- 34ba9f8: `parse_navigate` classifies `polkadot://<product>.<tld>/-/pocket`, with no action, as
  `NavigateDecision::PocketCollection`: a product's link to the Pocket itself rather than to one card. Like a card link
  it resolves into the host's own surface, so `navigate_to` passes it without an `OpenUrl` grant. A host that matches
  `NavigateDecision` exhaustively needs an arm for the new variant.
- 7944c68: Native hosts read the `@parity/truapi-host` release their core was built from with `truapi_host_version`. The
  iOS and Android debug menus show it beside the TrUAPI Runtime switch.

### Patch Changes

- 14ef0cb: Answer a Widget's `expandedCard.setFaceShown` with `Unsupported`, since a browser host has no expanded cards.
  The generated host-callback types include `ExpandedCardHost`, the hook native hosts implement; a browser host supplies
  nothing for it. `HostCallbacks` gains a required `setExpandedCardFaceShown`, so a native embedder that implements it
  directly, rather than through `HostBridge`, has to add it; `HostBridge` defaults it to `Unsupported`.
- 10a48ea: A Web Worker host booted with `role: 'signing'` serves the same host surface as a pairing host:
  - `getPermissionAuthorizationStatus`, `getPermissionAuthorizationStatuses` and `setPermissionAuthorizationStatus`
    answer, so a signing host can read stored device permissions when it mounts a product. `WasmSigningHostRuntime`
    exposes `permissionAuthorizationStatus`, `permissionAuthorizationStatuses`, `setPermissionAuthorizationStatus` and
    `notifyContactsChanged` with the same signatures as `WasmPairingHostRuntime`.
  - The optional `chat`, `contacts` and `permissionStatus` callback groups reach the core. A device capability the
    browser blocks reads as `Denied` whatever is stored, and on the test host a Worker product's chat calls reach the
    mock, so the Playwright fixture's `getChatRooms`, `getChatBots` and `getChatMessageLog` record them.
  - A request only a pairing host can answer, such as `getSessionChatIdentityKey` or `activateStoredSession`, rejects
    with an error naming the request. `cancelPairing` and `notifySessionStoreChanged` do nothing, since a signing host
    has no pairing and no stored session.

- 59ea7aa: Zeroize SSO session and pairing secrets on drop and redact responder and handshake secrets from debug output.
- 92f7032: An SSO request waiting on the paired signing host skips a peer message that does not decode, with a debug
  log, instead of failing. A stale reply left on the session channel, such as an AutoSigning allocation without
  `ring_vrf_domain_entropy`, is skipped, so later backups, identity publishing and `getProductAccount` calls complete,
  and the idle peer-disconnect monitor keeps watching past it.
- d512037: The core uses subxt 0.51.1 and jsonrpsee 0.26.
- Updated dependencies [c75de1b]
- Updated dependencies [fd7926a]
- Updated dependencies [9fece5c]
- Updated dependencies [1c4a63e]
- Updated dependencies [84282d0]
  - @parity/truapi@0.25.0

## 0.24.0

### Minor Changes

- 96c002c: Give native signing hosts a core-owned SQLite database. `HostRuntimeConfig.database_directory`
  (`databaseDirectory` in Swift and Kotlin) is required and names an existing, writable directory kept out of backups.
  The runtime opens `core.sqlite3` there at startup and refuses to start when it cannot. `coreDatabaseStatus()` reports
  the SQLite version, schema version and path.
- 2c7efee: Serve the `game` service from the host runtime. A host supplies the optional `game` callbacks,
  `scheduleGameReminder` and `cancelGameReminder`, to hold the calling product's next-game reminder.
  `scheduleGameReminder` receives the product and the start time (Unix milliseconds, as a `bigint`); the core asks for
  no per-product consent, so the host asks the platform for what the reminder needs. A host that supplies none answers
  both `Unsupported`. The core serves `game` to the game product, `dim2`, alone, so the mock test host answers
  `Unsupported` to its default `mock.dot` product; a suite that exercises `game` passes `productId: "dim2.dot"`.
- d8c83f5: Add the `scanner` service. `scan` asks the host to open its own QR and barcode viewfinder and returns the
  scanned code's text and format. No host serves it yet, so the runtime answers `Unsupported`.
- a0cd409: The test host answers a product account's address from the fixture, derived from the active session's root,
  so a suite can fund or assert on that account without reading it out of the product's own UI. `productAccountAddress`
  works the same address out with no host running, which is what a suite funding that account once, in setup, reaches
  for.
- 7747430: The test host's statement store reads the field vector the core sends, so a topic filter matches what a
  product submitted, and a suite reads statements back as decoded entries. `behaviors.resourceAllocation` withholds a
  named resource across every way a product reaches it, including the allowance keys the statement-proof and preimage
  paths ask for without requesting an allocation. A changed permission answer reaches the core, and product storage is
  readable under the name `@parity/host-api-test-sdk` gives it.

  Surface a migrating suite has to match:
  - `PermissionLogEntry` carries `decision` and `timestamp` as required fields, so an assertion comparing a whole entry
    names both.
  - `injectStatement` answers the `StatementEntry` the store retained, and takes `{topics, data}` as well as the SCALE
    wire bytes.
  - `getSubmittedStatements` answers `StatementEntry[]`, so a read of a statement's payload goes through `entry.data`
    rather than the `0x` hex.
  - The loopback statement store rides on the People chain's proxy, or on the single proxy of a one-chain suite. Two or
    more chains with no People among them carry no store: a suite that passed `loopbackStatements: true` is refused and
    told to declare the People chain or drop to one chain, and a suite that only took the default gets no store and
    builds.

### Patch Changes

- b1105f5: Native hosts read and screen a Pocket card's fields through the core rather than reimplementing them.
  `parse_renderer_node_json` reads a product-declared face from the JSON shape the generated client describes, bounded
  at the same nesting the renderer subscription carries, and `encode_renderer_node` / `decode_renderer_node` keep one
  under the SCALE encoding it already travels in, so a face kept at one version reads back at the next.
  `screen_pocket_card_id` and `screen_pocket_card_title` apply the rules every Pocket call already applies, so a card is
  refused where it is declared rather than at its first wire call, and a title keeps the display rules rather than the
  stricter identifier ones. Both raise `NativeRendererError` or `NativeChatFieldError`.
- b89e96e: `parse_renderer_node_json` reads a card face on a thread of its own with an 8 MiB stack, so a face nested as
  deep as the reader admits is refused instead of overflowing the stack of the thread a host calls it from, which took
  the app down. A face at that bound needs between 1 and 2 MiB, more than an Android background thread or an iOS
  secondary thread carries. A host that cannot start that thread gets `NativeRendererError::ReaderUnavailable`.
  `decode_renderer_node` refuses bytes past the end of the kept tree, as `Malformed`.
- 254aa63: Document that `ProductStorage.read` can be handed another product's key. On a granted cross-product read the
  key names the owner, not the caller, so a host that keeps a separate store per product must read from the owner the
  key names; one that keys a single store by the whole key needs no change.
- 3281e17: The local signing host caches a product's statement-store allowance key for the current allowance period,
  including a key allocated by an explicit resource allocation request, so proofs after it in a period skip the on-chain
  slot scan. The key is looked up again when the period changes, the local session is cleared or replaced, the product's
  state is cleared, or the statement store still rejects a statement signed with it for having no allowance after the
  submit retries. Statement submissions retry a `noAllowance` rejection up to 10 times, 2 seconds apart, as the native
  iOS and Android hosts do.
- 3281e17: Statement-store allowance lookups read a period's slot row in one request per collection, and read the People
  and LitePeople rows at the same time, instead of one request per slot.
- 5c8914d: A test host can keep preimage submissions in the core instead of sending them to the Bulletin chain, where a
  `store` signed with an allowance that was never authorized on chain is always refused at dry-run. Pairing and signing
  runtimes built with `test-host` take `setSubmitPreimagesLocally(true)`, and a signing host that grants allowances
  unchecked (`setGrantAllowancesUnchecked`) does it without being asked. The product gets the content key back and reads
  the value through the same lookup, from a store the core keeps for the rest of the run, and a refused
  `BulletinAllowance` still refuses the submission. Real hosts, which never set either, are unchanged.
- Updated dependencies [1481c42]
- Updated dependencies [aa6ae62]
- Updated dependencies [711d030]
- Updated dependencies [96c002c]
- Updated dependencies [2c7efee]
- Updated dependencies [d8c83f5]
- Updated dependencies [3281e17]
- Updated dependencies [3281e17]
  - @parity/truapi@0.24.0

## 0.23.0

### Minor Changes

- 7663ece: `create_transaction` and `create_transaction_with_legacy_account` read `txExtVersion` as the version of the
  transaction extensions in `extensions`, as the runtime numbers them. With `0` the host builds a V5 general transaction
  when transaction extension version 0 includes `VerifyMultiSignature`, and a signed V4 transaction otherwise. A
  non-zero value builds V5 with that version. A version the runtime does not declare returns `NotSupported` naming the
  declared versions.

### Patch Changes

- ca44c7f: Native host storage and Pocket card removal are asynchronous. The core awaits `core_storage_read`,
  `core_storage_write`, `core_storage_clear`, `local_storage_read`, `local_storage_write`, `local_storage_clear` and
  `NativePocketCallbacks::remove_card`, so a host backend that waits on disk, a keystore or a database no longer holds a
  core thread. On Android, `HostStorage`, `HostCoreStorage` and `PocketHostBridge.removeCard` are `suspend` functions,
  which is a breaking change for `@parity/android-host` implementers. On iOS the protocols are unchanged, since
  synchronous implementations satisfy the async requirements. `chain_send` and `chain_close` stay synchronous so
  requests keep their order, and must only enqueue work.
- 57475ce: Native hosts run the whole core on one process-wide tokio runtime. Subscriptions and background loops spawned
  by the core and the localhost WebSocket bridge's connections share its workers, so a bridged product's request and the
  subscriptions it opens run on the same executor. The runtime constructor fails with `RuntimeUnavailable` when that
  runtime cannot start.
- Updated dependencies [7663ece]
  - @parity/truapi@0.23.0

## 0.22.0

### Patch Changes

- d3d3312: Every native build of the core includes the localhost WebSocket bridge and the debug sink. There are no
  `ws-bridge` or `debug-sink` Cargo features: native targets compile both with the default `runtime` feature, and wasm32
  builds never include them.
- 336be6e: The shared Rust core asks blessed products only for device permissions and legacy-account signing. Other
  product operations bypass permission prompts and recorded decisions.
- 4ef4efc: Build the core WASM without wasm-opt's one-caller inlining, which merges functions into bodies that compress
  poorly. The `web` core is 719.5 KiB brotli and 952.5 KiB gzip, down from 775.4 KiB and 1.02 MiB; the raw size is
  unchanged at 2.66 MiB.
- Updated dependencies [a285523]
- Updated dependencies [60940ff]
- Updated dependencies [de343d4]
- Updated dependencies [3ef2191]
  - @parity/truapi@0.22.0
## 0.21.0

### Minor Changes

- 579f450: Load `verifiable` on demand in the browser. The core WASM is 2.64 MiB raw and 775 KiB brotli, down from 7.76
  MiB and 5.40 MiB: `verifiable` and its 4.5 MiB of powers of tau live in a separate module, `truapi_verifiable.js` and
  `truapi_verifiable_bg.wasm` beside the core's files in each bundle, fetched in the background once a pairing session
  connects, or when a ring-VRF operation first runs. Bundlers that follow `new URL(…, import.meta.url)`, such as Vite,
  emit both files, and a host serving a bundle directory as a whole needs no change; a host that copies individual files
  out of it must copy both too.
- db004aa: SSO request cancellation. A pairing host whose caller withdraws a request it has published sends a `Cancel`
  naming it, when that request is still the newest one on the session; a host timeout sends nothing. The core's
  signing-host responder reads `Cancel` while it is still serving earlier requests: a running request stops at its
  confirmation prompt or before its next allocation step and posts no response, and one not yet started never runs.
  `Cancel` is appended to the SSO catalog at the next index, so a peer that predates it logs the message and serves the
  request as before.
- 0e56d37: Take the wire debugger's dial from the embedding host instead of `localStorage`.

  `createWebWorkerPairingHostRuntime` accepts a `debugger` option; a dev build may carry a default in
  `VITE_TRUAPI_DEBUGGER_URL`. The host's own value wins, and `null` or `""` refuses the dial outright. The dial is
  resolved once at construction and cannot be changed from the page afterwards, so whether a session is observed is a
  property of the build and the host rather than of anything typed into a console later.

  While a dial is live the host shows a small dev-only badge naming every endpoint frames are going to, suppressible
  with `debuggerIndicator: false` for a host that renders its own. The badge belongs to the runtimes that are dialling,
  so an embedder with one worker runtime per product surface can give a dial to some of them without the rest taking the
  badge down.

  A dial URL must be `ws://` on `localhost`, 127.0.0.0/8 or `[::1]`, the same set the native sink accepts. An
  IPv4-mapped literal such as `ws://[::ffff:127.0.0.1]` is refused.

  **Breaking for anyone enabling the debugger today:** the `truapi:debugger` `localStorage` key is no longer read, and
  setting it has no effect. Pass the `debugger` option, or build with `VITE_TRUAPI_DEBUGGER_URL`.

- 5a9f4b9: The `Permissions` host callbacks name the product that asked: `devicePermission(product, request)` and
  `remotePermission(product, request)` take the requesting `ProductContext` first, like the other product-scoped
  callbacks, so a host can title the prompt with the product and key any grant it keeps itself by the product. Stored
  decisions stay keyed by `productId` alone.

  The `truapi-host` CLI names the requesting product in its permission approvals.

### Patch Changes

- cf1702f: Initialize built-in personhood ring keys when an authorized product lists the personhood owner's keys, so
  full and lite handles are available without prior registration on the device.
- dadcabd: A withdrawn request stops on the host, not only at the product. A call cancelled while its confirmation
  prompt is open stops waiting, and an answer given afterwards authorizes nothing. A withdrawn call never publishes its
  paired-host request, never sends a broadcast, statement, notification or navigation it had not yet sent, and a
  broadcast already sent is stopped when the node gave it an operation id. Permission prompts still finish and record
  their answer. Every stop reaches the product as `CallError.Cancelled`.
- Updated dependencies [ffdd9b4]
- Updated dependencies [5a9f4b9]
- Updated dependencies [cf1702f]
  - @parity/truapi@0.21.0
## 0.20.0

### Patch Changes

- Updated dependencies [5f3dc71]
- Updated dependencies
  - @parity/truapi@0.20.0

## 0.19.0

### Minor Changes

- 5709e2b: `@parity/truapi-host/testing` exposes a mock host products can be tested against. `createMockHost` answers
  the host callbacks from memory and records what the core asked for, so a test asserts on the confirmation reviews,
  permission answers, navigations and storage writes the core produced rather than on a host's internals.
  `./testing/playwright` provides a fixture that runs the real core in a Web Worker with the product in an iframe,
  `./testing/server` the node server behind it, `./testing/client` a no-iframe variant for unit tests, and
  `./testing/dev-accounts` named accounts that sign with real sr25519 from fixed entropy.

  A second WASM bundle at `./wasm/testing` carries the `wasm-signing-host` and `test-host` Cargo features, which is what
  lets the test host own keys and answer resource allocation as granted without allocating anything. Neither feature is
  on in the `./wasm/web` production bundle, so no shipping browser host has an entry point to either.

  Statement Store and Bulletin allowance allocation compiles for `wasm32` as well as native, so a browser signing host
  reaches the same on-chain allocation path a native one does. That adds about 1.7 KB to the `./wasm/web` bundle.

  Statement-store controls are served through the chain connection the host owns: `injectStatement` publishes a
  SCALE-encoded statement into the product's subscriptions, `getSubmittedStatements` reads submissions back off the
  transport, and `injectChatAction` publishes a host-authored Chat action into the product's action stream.

  Payments throw with the reason rather than returning a plausible value: the protocol declares them but no host
  implements them, so a test reaching that path learns why instead of passing against a fake. `setLoginBehavior` throws
  too, pointing at the `loginBehavior` fixture option, which is where the test host takes it.

### Patch Changes

- Updated dependencies [a78d73c]
- Updated dependencies [303b163]
- Updated dependencies [5d5fd1c]
  - @parity/truapi@0.19.0

## 0.18.0

### Major Changes

- 26b957f: `navigate_to` hands a host a dotNS product destination as `polkadot://<product_id>.<tld>/<path>` rather than
  rewriting it to `https://`. That is the form the Pocket deeplink grammar already defines for a product URL, and the
  one a Pocket target already arrives as, so a host routes on the scheme instead of guessing from the domain. An
  `http(s)` destination is unchanged and still gated on a per-host grant.

  A host that recognised `https://<name>.<tld>` and converted it back should match `polkadot://` instead.

### Minor Changes

- 9b54ceb: A `context` grant admits the grantee acting in the granting product's own proof context as well as in its
  own. Both are matched by product label within one network, so a product's other executables count and a namesake on
  another network does not.

  Refusing the granting product's context left the scope unusable: `PeopleLite.set_alias_account` verifies against
  `Score.score_context`, which names the personhood product for every prover, so a grantee held to its own context alone
  can produce no proof such a chain accepts. A context naming a third product is still refused, as is the `raw:`
  development context. A grantee's own namesake on another network is refused too, which is new. Both the ring-VRF proof
  and the contextual alias read follow the same rule, because they come out of one VRF evaluation.

- 448c1d4: - Host `device_permission` and `remote_permission` callbacks return `PermissionDecision` (`AllowOnce`,
  `AllowAlways`, or `Deny`). Native callbacks leave grant storage and consumption to Rust. Embedders must update their
  callbacks; product-facing responses remain boolean.
  - Keep one-use grants in memory. Internal `authorize_remote_permission` and `authorize_device_permission` methods
    consume them using the public request types, without exposing the methods in the public SDK or API documentation.
  - Normalize remote domains, match legacy wildcard coverage, and keep a shared blessed-domain list.
  - Require `OpenUrl` for external navigation, including allowed application schemes. A lasting grant covers all
    external destinations; domain permissions govern outbound network requests.
  - Require `Notifications` before `send_push_notification`, prompting when undecided and rejecting delivery when
    denied.
  - Present per-action confirmations without misleading persistent-permission choices.
- e9c45b8: Authorize browser fetch, asynchronous XHR, WebSocket connections, media capture and WebRTC through the
  internal `authorize_remote_permission` and `authorize_device_permission` APIs. Install the shared sandbox in native
  product views. Synchronous XHR, `Worker`, `WebTransport` and `getDisplayMedia` screen capture are unavailable.

  Camera and microphone grants are consumed per capture attempt, camera first. A later microphone denial or native
  capture failure does not restore an already consumed grant. Product consent is enforced by the container; native media
  delegates enforce OS permission separately.

  Update native integrations: Swift `installProductScripts(into:endpoint:)` now takes a `WKWebView` and is synchronous,
  without an execution argument. Swift and Kotlin `LocalhostBridgeBootstrap.script` no longer take `webRtcAllowed`.

- ea5e2f9: Add `localStorage.subscribe` and worker pending operations.

  `localStorage.subscribe(key)` streams a key's value within the product's own namespace, emitting the current value
  immediately and then one item per later write or clear from any of the product's runtimes. A write that leaves the
  stored bytes unchanged emits nothing.

  `worker.beginOperation` / `worker.endOperation` keep a product's worker runtime alive while it holds at least one open
  operation. Both are gated to the Worker execution kind. `endOperation` is idempotent. An open operation counts as
  demand on the product's worker, so it reaches a host through the same worker-demand signal an on-screen surface
  produces.

  Hosts implement `ProductOperations` and `ProductStorage.subscribeStorage` to back these.

### Patch Changes

- 27b8f07: A pairing attempt is bounded. Reading the stored pairing identity, connecting to the statement store,
  subscribing to the pairing topic and waiting for the wallet's handshake are each raced against a single 300s deadline,
  beside the cancellation they already honoured. Resolving the session and persisting it carry their own budgets and are
  not covered by it.

  A peer answering on a different SSO envelope publishes statements this host cannot open, which is indistinguishable
  from a peer that has not answered yet: both are silence on the topic. The attempt now ends with a reason naming that
  as the likely cause.

- b7b2c94: Product executions under one host runtime share a single localhost WebSocket listener, each with its own
  token. Closing a connection disposes the runtime that served it, so its host-core subscriptions and chat state are
  released rather than held for the life of the listener. Admitted connections are bounded per execution and
  listener-wide, with the per-execution cap a share of the listener-wide one; handshakes in flight are bounded
  separately, and a full backlog evicts its oldest entry so a stalled peer cannot lock out other executions.
- Updated dependencies [d9eaece]
- Updated dependencies [9b54ceb]
- Updated dependencies [33f9222]
- Updated dependencies [c2e5674]
- Updated dependencies [a63b0e8]
- Updated dependencies [448c1d4]
- Updated dependencies [d3ec891]
- Updated dependencies [e9c45b8]
- Updated dependencies [ea5e2f9]
  - @parity/truapi@0.18.0

## 0.17.0

### Minor Changes

- 221d972: Make the `context` scope effective. A `trustedProducts` grant of `context` now admits a cross-product
  ring-VRF proof or signature against the granting product's key, where before the runtime admitted the caller and the
  authority holding the keys refused it again with the same error a product granting nothing would produce. Each
  authority resolves the grant from the owner's published manifest itself rather than accepting a verdict relayed by the
  caller, because on a paired host the calling product id arrives over the wire as a self-asserted field.

  The authority derives the key from the identity it authorised rather than the spelling it was handed, so authorisation
  and derivation cannot diverge. A granted call is held to the caller's own proof context: the contextual alias is a
  function of the owner's key and the context, so an unconstrained context would let a grantee produce the alias the
  owner presents to a third product that granted nothing and cannot consent.

  The identity read `context` names is covered by the grant rather than prompted for again. The contextual alias and the
  ring-VRF proof come out of one VRF evaluation, so a grantee that may `create_account_proof` already holds the alias
  that proof attests; `get_account_alias` accepting the same grant makes the two calls agree about what the scope means.
  A product without a grant still takes the prompt.

  A stored account-access refusal still overrides a grant, and is now recorded against the product on both sides rather
  than one spelling of it, matching the granularity a manifest grant uses: a refusal for `peopl.dot` also covers
  `app.peopl.dot`. Decisions written by earlier releases under the full product id are still honoured, so upgrading does
  not discard a refusal a user has already given.

  `create_account_proof` with a foreign key handle and no active session now answers `Rejected` where it previously
  answered `NotAllowlisted`. The session is consulted before the grant so that the pair of refusals cannot be used to
  probe which product granted which; a product branching on the old tag for that case sees a different one.

  Product identifiers are rejected when they carry no name: an empty label, control characters, invisible bidirectional
  or zero-width formatting, whitespace, or path separators. Each of these reached the grant key, the manifest cache key,
  the account-access prompt and the logs. Internationalised names are unaffected.

  A granted cross-product access is logged. It raises no prompt and writes no stored decision, so previously only the
  refusal was audible: a publisher's grant could let one product act with another's keys leaving no trace on the device.
  This does not make the access revocable, which needs a surface for the user to record a decision about a pair they
  were never asked about.

  Resolving a grant can require reading a product manifest from dotNS, so the lookup is bounded by the caller's timeout
  and cancellation rather than running outside both. A manifest is cached under the label it resolves by, so every
  executable of one product shares one entry, and an entry stamped in the future is re-read rather than treated as fresh
  forever. Entries written by earlier releases under the full product id are no longer read and nothing evicts them, so
  they sit in core storage until the cache is cleared.

- b0d95f0: Serve the `pocket` service from the host runtime. A host supplies the optional `pocket` callbacks to back
  `listSubscribe` and `removeCard` over the calling product's cards; a host that supplies none answers both with
  `Unsupported`.
- 221d972: Cap product identifiers at 256 bytes. `has_dotns_tld` only inspects the suffix after the last `.`, so every
  length of `aaa...aaa.dot` was a distinct valid id, and a cross-product call carries that string from the wire where it
  is self-asserted. An identifier longer than the cap after NFC normalisation is now rejected, reported by length rather
  than by echoing the value back into an error string and a log line. This bounds the size of one identifier, not how
  many exist.

  Signing hosts also require an Asset Hub genesis hash. Product manifests are read from the dotNS contracts deployed
  there, so without one no manifest resolves and every cross-product `trustedProducts` grant not already cached is
  refused, indistinguishably from the other product having granted nothing. A custom build enabling the Rust
  `wasm-signing-host` feature must supply `runtimeConfig.assetHub` alongside `runtimeConfig.networkSuffix`; the shipped
  bundle is built `--no-default-features` and carries no signing constructor.

### Patch Changes

- Updated dependencies [4034118]
- Updated dependencies [221d972]
- Updated dependencies [befde58]
- Updated dependencies [75a9f2e]
- Updated dependencies [cc1823d]
- Updated dependencies [0e86a3a]
- Updated dependencies [a9731b1]
- Updated dependencies [a9731b1]
- Updated dependencies [a9731b1]
  - @parity/truapi@0.17.0

## 0.16.0

### Minor Changes

- 4c20296: Subscriptions can fail at any point, not only at start. A stream that breaks ends with a typed reason that
  reaches the product's `error` handler, so a platform failure surfaces instead of freezing the last value or passing
  for a clean finish; a method the host has not implemented, and a chain follow that cannot be opened, say so rather
  than completing quietly. A product that serves a host-initiated subscription, today only the chat custom renderer, now
  takes a handler of the request plus `send` and `interrupt` callbacks instead of returning an observable, which retires
  `ObservableSource`. Subscription consumers keep the shapes they had, and the wire bytes are unchanged.
- 4a93ac4: Add temporary deprecated unwatermarked signing for product and legacy accounts to unblock runtime ownership
  proofs while runtimes adopt watermarked verification (#612). Existing signing APIs retain their names and wrapping
  behavior. The temporary implementations log a deprecation warning when called. Raw signing reviews now include a
  `watermarked` flag; host confirmation UIs must display the matching bytes and warn that unwatermarked signatures may
  authorize transactions.
- 9252985: `Renderer` is the one service through which a product draws a body inside a host surface. The host starts
  `renderer.onRender` with a `RenderContext` (`ChatMessage`, `InputWidget`, `PocketCard`) and an opaque payload; the
  product streams `RendererNode` trees, and a press inside a tree reaches `renderer.actionSubscribe` as
  `{ context, actionId, payload }`. `Chat` has no `custom_message_render`; a `Custom` chat message renders through
  `Renderer` with a `ChatMessage` context, and `ChatActionPayload.ActionTriggered` carries only host-drawn `Actions`
  button presses.

  `RendererNode` replaces `CustomRendererNode` with `Image` (`ImageSource`, `ImageFit`), `Effect`, `Shape.Square`,
  `Modifier.Opacity` and `Modifier.BlendingMode`; `Spacer`, `TextField` and `Image` carry no `children`, and the
  single-field `Modifier` and `Shape` variants are tuple variants.

  Hosts call `provider.render(request, sink)` and `provider.publishRendererAction(item)`; `publishChatAction` is the
  path for posted messages, commands and host-drawn `Actions` buttons.

- fa67882: The core counts references on each product's worker and tells the host when that count crosses zero, so a
  worker runs only while something needs it.

  `acquireWorker(productId)` takes one reference for a modality holder that is on screen or in flight, and
  `releaseWorker(productId)` gives it back; releasing with none held is a no-op. The first reference and the last
  release are the only ones that report anything. `subscribeWorkerDemand(listener)` is where that report arrives: the
  listener receives every product wanted right now, then each change as it happens, and `wanted: false` for everything
  still wanted when the runtime is disposed. Starting and stopping the worker executable stays with the host, and a
  `wanted: false` is permission to stop rather than an order, so a host may keep one warm. The core keeps no clock and
  runs no timers.

### Patch Changes

- Updated dependencies [4c20296]
- Updated dependencies [4a93ac4]
- Updated dependencies [9252985]
  - @parity/truapi@0.16.0

## 0.12.0

### Minor Changes

- e8ee375: Address every frame with a two-byte `(trait, method)` wire discriminant. The trait byte names the API trait
  and the method byte addresses a method within it, so each trait owns a full 256-slot method space and method ids
  restart at 0 in every trait.

  A third envelope byte, `message_type`, names which leg of a method's exchange a frame carries, so a method costs one
  id whatever its shape. The payload is the plain SCALE encoding of that leg's type and carries its own version.

  `TrUApiTransport.codecVersion`, `CreateTransportOptions.codecVersion` and `GeneratedClientTransport` are removed.
  Generated handshake calls read `TRUAPI_CODEC_VERSION` directly, so there is no longer a way to advertise a codec
  version that differs from the one the envelope is actually framed in. `CreateTransportOptions` itself remains,
  carrying `requestTimeoutMs` alone, and `createClient` takes a `TrUApiTransport` (every value that satisfied
  `GeneratedClientTransport` satisfies it unchanged).

  This is wire codec version 2. A codec version 1 peer cannot exchange frames with a codec version 2 peer in either
  direction: the handshake itself rides the changed envelope, so the mismatch cannot be negotiated in band. Hosts and
  products must move together.

### Patch Changes

- Updated dependencies [d36911f]
- Updated dependencies [e8ee375]
  - @parity/truapi@0.15.0

## 0.11.0

### Minor Changes

- Reserved person and identity keys derive under the network's dotNS suffix. `SigningHostConfig` carries that suffix,
  and every reserved derivation (`uid.<suffix>`, `peopl.<suffix>`) scopes to it, so one seed resolves to the same person
  across the WASM, native and CLI hosts on a given network. Derivation vectors for `.paseo` and `.testnet` are pinned
  against an independent RFC-0022 implementation.

  One seed therefore resolves to a different person than it did under the unsuffixed derivation, and the CLI requires
  version 2 account and pairing stores: existing signer state must be discarded and devices paired again.

### Patch Changes

- Updated dependencies
  - @parity/truapi@0.14.0

## 0.10.1

### Patch Changes

- Preserve buffered subscription event order.
- Resolve the dotNS controller whether the gateway stores a dispatcher or the controller.
- Page dotNS `pendingClaims` through its `(address,uint256,uint256)` view, and retain claims from complete earlier pages
  when a later page reverts.
- Read Resources parameters through runtime view functions.
- Updated dependencies
  - @parity/truapi@0.13.1

## 0.10.0

### Minor Changes

- Rename the PreviewNet dotNS top-level domain from `.test` to `.testnet`.

### Patch Changes

- Updated dependencies
- Updated dependencies
  - @parity/truapi@0.13.0

## 0.9.0

### Minor Changes

- 8983638: Support the development-only raw proof context used by `development_createAccountProof`.
- 654c0cf: Expose the host's selected language through `locale.subscribe()`.

### Patch Changes

- Updated dependencies [654c0cf]
  - @parity/truapi@0.12.0

## 0.8.0

### Minor Changes

- fa7d8db: Expose the current canonical product identifier through `system.getProductContext()`.

### Patch Changes

- Updated dependencies [fa7d8db]
  - @parity/truapi@0.11.0

## 0.7.0

### Minor Changes

- Host runtime over the current Rust core. A JS host can serve Chat as an optional capability: bot registration, every
  message variant forwarded, manifest execution-kind matching, and custom chat rendering. The runtime retains and
  exposes session identity material, emits the opening auth state with a typed `LoginFailed` kind, forwards session
  activation, yields the named theme from `subscribe_theme`, and reads person usernames from Asset Hub dotNS. External
  navigation is gated on a per-host remote grant, own-account subtree consent is gated with a bounded deadline, and
  statement-store allowance renewal pools PGAS slots and reports what the last pass achieved. Fixes: workers are
  disposed cleanly, a misbehaving product or host no longer aborts the process, and the wasm glue is imported by a
  literal specifier.

### Patch Changes

- Updated dependencies [d872d64]
- Updated dependencies [d49f253]
  - @parity/truapi@0.10.0

## 0.6.0

### Minor Changes

- The host runtime backs the ring-VRF registry with a product-scoped key store, so registration, listing, and direct
  signing resolve against registered member keys, and a foreign key is refused unless its owner allowlisted the caller.

  Statement-store allowances renew themselves as they approach expiry and replace the oldest slot once a period is full,
  so long-lived products keep a usable slot without a manual top-up. Allowance operations reuse cached chain metadata,
  rings, and a single shared extension-info resolver instead of re-reading them per call.

  Product identifiers accept per-network dotNS TLDs, so a product name resolves against the host's configured network
  rather than a single hard-coded suffix.

### Patch Changes

- Updated dependencies
  - @parity/truapi@0.9.0

## 0.5.0

### Minor Changes

- Host callbacks gain `supportedChains()`, returning the host's environment plus one `(ChainIdentifier, genesisHash)`
  entry per chain role. The core answers `chain.getChainInfo` (RFC 0026) from this single callback; web hosts implement
  it on the `features` callback group.

### Patch Changes

- Updated dependencies
  - @parity/truapi@0.8.0

## 0.4.0

### Minor Changes

- Publish the RFC-0022 mobile host cutover and completed RFC-0023 account VRF signing runtime. Pairing hosts persist
  product-scoped AutoSigning keys, sign matching same-product requests locally, and require structured host and Account
  Holder confirmations before forwarding every other request.

### Patch Changes

- Updated dependencies
  - @parity/truapi@0.7.0

## 0.3.0

### Minor Changes

- Update the WASM host runtime and generated callbacks for tagged 32-byte product-account derivation indexes. Implement
  sr25519 VRF signing through both local AutoSigning authorization and account-holder confirmation flows.

### Patch Changes

- Updated dependencies
  - @parity/truapi@0.6.0

## 0.2.1

### Patch Changes

- Update the WASM host runtime so Bulletin preimage submission survives `chainHead_follow` interruptions without
  double-storing: an interrupted watch re-checks finalized blocks for the already-broadcast transaction before any
  retry, retries re-broadcast the identical signed bytes instead of re-signing with a fresh nonce, and a bounced
  re-broadcast surfaces as inclusion-unverified rather than a failure. Allowance propagation waits are now bounded by
  wall-clock time instead of a best-block count, keeping the budget stable across changes in Bulletin's block cadence.

## 0.2.0

### Minor Changes

- Update the WASM host runtime for junction-based ring locations and contextual alias/proof reviews. The runtime also
  exposes login progress after wallet approval, routes product and DotNS identity raw signing through their matching
  account-holder messages, and retries transient preimage inclusion lookups.

### Patch Changes

- Updated dependencies
  - @parity/truapi@0.5.0

## 0.1.0

### Minor Changes

- Initial public release of `@parity/truapi-host`: a WASM-backed TrUAPI host runtime that embeds the Rust core. Subpath
  entries expose the shared host types (`.`), the browser iframe + Web Worker runtime (`/web`), the Worker entry
  (`/worker-runtime`), and the packaged WASM bundle (`/wasm/web`).
