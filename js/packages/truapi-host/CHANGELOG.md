# @parity/truapi-host

## 0.36.0

### Major Changes

- 402bb10: The pairing handshake names the pairing host's stack in a custom `stack` metadata entry: the stack's key in
  hex, or its normalised URL when opened by a link without a key. A stack with no link adds no entry. Signing hosts on
  older cores and the released Polkadot apps ignore the entry. A signed stack makes the deeplink 150 characters longer.

  Before it sends anything, a signing host on this core refuses a handshake that names another stack, or its own signed
  stack when only one host opened it by a link with the key. If its own stack has no link, it refuses every handshake
  that names a stack.

  `NativePairingError` is now `PairingError` (`PairingException` in Kotlin). `establishPairing` and
  `notifyPairingAllowanceAllocation` throw its new case, `StackRefused`, with the name and link of the stack to open on
  the pairing host. `Stack.checkPairingDeeplink` replaces `parsePairingDeeplink`: it returns the same proposal after
  checking the stack. Rust hosts call `PairingProposal::answerable_on` instead of `from_deeplink`, and
  `establish_pairing` then `resume_pairing` instead of `respond_to_pairing`. `HostRuntime::establish_pairing` and
  `HostRuntime::notify_pairing_allowance_allocation` fail with `PairingError`.

  `truapi-host signing-host` run from a local descriptor file needs `--stack <link>` to pair with a host that names its
  stack. The CLI draws pairing and `stack link` QR codes with less error correction and stops sending its platform
  version, so a signed stack's pairing code fits an 80x40 terminal and an iPhone shows only `(cli)` under the CLI's
  name. An unsigned stack with a long URL gets only the link there.

- 43e25b3: A host can run a Trinity stack from a link, even if the app wasn't built with that stack. This is for testers
  who want to try a test network created after their build was made. The build config has to set the new optional
  `imports`, as Parity's nightly and preview configs do, and `truapi-host stack verify --config` accepts it.

  The host sets the link in `BundledStack.imported` and calls `importStack` before the stack's first run. The core
  fetches the stack's descriptor, checks it and saves it, then returns what to show in the confirmation prompt. If the
  import fails, the `StackImportError` says why. Once the person confirms, the host starts the core with the same
  `BundledStack`.

  On native, `importStack` is a method on `BundledStack`. It takes a database directory for that stack, which
  `BundledStack.storageName()` names, and a `NativeStackFetcher` that downloads the descriptor. `Stack.openBundled`
  needs the same directory to open an imported stack. On the web, `importStack` is in `@parity/truapi-host/wasm/web`,
  and the `/web` entry cannot import a stack yet.

  The details `parsePairingDeeplink` returns about another device, such as its name, now also lose zero-width spaces,
  line and paragraph separators and tag characters. A detail with nothing visible left is dropped.

  Breaking: `NativeRuntimeConfigError` has two more cases, so a native host that handles every case has to add them. The
  core fails with `NotImported` when it has no stored copy of the stack it can run, and with `ImportsNotAccepted` when
  the build does not accept imports. `HostChain` has a new `stackId`, so an app that builds one, for instance in its
  tests, has to pass it.

### Patch Changes

- Updated dependencies [402bb10]
- Updated dependencies [43e25b3]
  - @parity/truapi@0.36.0

## 0.35.0

### Major Changes

- ce1b739: The core declares every Remote Config key the core and the apps read as `CoreRemoteConfig`, each named in
  Remote Config by its variant name in snake case (`materials_enabled`, `app_update_minimum_build_ios`,
  `funding_config`) and holding a `CoreRemoteConfigValue`: on/off, a whole number or text. A key reads its debug-menu
  override, else the value Firebase holds, else its fallback: off, 0 or empty text.

  Native hosts open one `CoreRemoteConfigStore` before runtime startup and pass it to `TrUAPIHostRuntime` as
  `remoteConfig`. Debug builds pass their host-global storage to `CoreRemoteConfigStore.open` to restore device
  overrides. Builds without a debug menu pass no backend. Forward activated Firebase values with `setRemoteValues` and
  read the effective value synchronously with `value`.

  On iOS, use `HostCoreStorage` for `HostBridge.coreStorage`. On Android, import `uniffi.truapi.HostCoreStorage` and
  remove `suspend` from `read`, `write` and `clear`. Product-scoped `HostStorage` remains asynchronous. Implementers of
  the raw UniFFI `HostCallbacks` interface return the backend from `coreStorage()`.

  Use `materials_enabled` in place of `HostRuntimeConfig.materialsEnabled`. Keep passing
  `HostRuntimeConfig.databaseDirectory` to the runtime. Other embedders fill a `CoreRemoteConfigTable` and install it
  with `HostRuntime::set_remote_config` in place of `SigningHostConfig.materials_enabled`.

- 313363c: The core picks a transaction's extension version from the chain's metadata. It takes the newest V5 pipeline
  that lists every extension the transaction supplies and can fill in the rest. A signed transaction that no V5 pipeline
  can carry goes out as V4, and one that no version can carry fails with `NoFitVersion`. On Polkadot, Paseo Next v2 and
  previewnet, signed transactions use pipeline 1 on People and Asset Hub, and V4 on Bulletin.

  A Swift or Kotlin host that builds its own transactions can ask the core for the version. It picks the kind of
  transaction, a `HostTransaction` such as a PGAS claim, and passes the chain's metadata to its `extrinsicVersion`
  method.

  Breaking: web and Node hosts remove `extrinsicVersion` from their callbacks. Swift and Kotlin hosts remove
  `transactionExtensionVersions()` from their `HostBridge`. The types `ExtensionVersionMap` and `ChainExtensionVersion`
  are gone on every host, and so is `ExtrinsicVersionHost` on web and Node.

- dbf91b6: Native hosts implement `WorkerEngine.start(attempt)` and return a `WorkerLaunch` as soon as they schedule
  startup. Use `attempt.productId()` to select the product and `attempt.openExecution` with the native bridge callbacks
  to connect its WebView. Report module startup and failure on the attempt. When Rust retires the launch it calls
  `launch.stop()` to cancel startup or dispose the WebView. This replaces `requestWorkerTransition`,
  `openProductExecution` with `Worker`, and `workerExited(productId)`. Supply the engine when constructing the runtime.
  Ship the library with Swift and Kotlin bindings regenerated for it. UniFFI checks the native observation, reload and
  shutdown method checksums at startup. When the stack serves the product, `claimWorker` returns a `WorkerHold` through
  UniFFI and a `WorkerClaim` through the Swift and Kotlin SDKs. Handle `nil` in Swift and `null` in Kotlin when the
  stack declines the claim.

  Open apps with `openAppExecution` and widgets with `openWidgetExecution`. Each open operation accepts an
  `ExecutionCallbacks` value with the host callbacks and optional Chat and game callbacks.

  On web, `ProductRuntimeConfig.executionKind` and `createProvider` accept only `App` and `Widget`. To run a worker,
  implement `workerEngine.start(attempt)` and return a `WorkerLaunch` with `stop()` immediately. Use `attempt.productId`
  to select the product and `await attempt.openExecution()` to connect it. Report module startup and failure through
  `attempt.moduleStarted()` and `attempt.failed(reason)`. For direct Wasm use, return a launch handle from
  `startWorker(attempt)` and open the frame channel with `attempt.openExecution(callbacks)`. The module-start report and
  the product handshake make that attempt ready.

  On web, await `runtime.claimWorker(productId)` and handle `undefined` when the stack declines the claim. Use
  `await claim.waitForExecution()` or collect `runtime.workerExecutionState(productId)` with `for await` to get a
  running execution. Call render and publish Chat or renderer actions on that execution. The observation ends when its
  host closes or the consumer exits the loop. Reload preserves the claim and closes the old execution.

  Rust hosts get their shared `WorkerManager` through `host.workers()` in place of `WorkerLedger`,
  `HostRuntime::worker_ledger()` and `RuntimeServices::worker_ledger`. Replace manual acquire and release calls with
  `host.hold_worker(&product_id)`. Dropping its `WorkerHold` releases that claim.

  Implement `truapi::WorkerEngine` and install it with `host.workers().install_engine(...)` in place of
  `host_logic::worker::WorkerController`. In `start(attempt)`, use `host.workers().open_execution(&attempt, factory)`.
  The factory receives `execution` and returns the value needed by the engine and its `WorkerTransport`. Use
  `host.worker_product_runtime(execution, sink)?` for each product connection. It returns `WorkerOpenError::WrongHost`
  for another host’s execution and `WorkerOpenError::Closed` for a retired one. Its handshake marks that connection live
  and disposing it reports the disconnect. When the attempt retires, the manager closes its transport and calls `stop()`
  on the launch returned by `start`.

  Rust hosts can register a `WorkerCrashObserver` with `host.workers().set_crash_observer(...)` before installing the
  engine. The third consecutive failure in a streak reaches the host through `HostCallbacks.workerCrashing` on mobile or
  the optional `workerCrashing` host callback on web.

- 6c5b582: Native hosts get the stack's chains along with their launch services. `StackServices` has `chains`, one
  `HostChain` for each chain of the copy a runtime starts from, and `hopNodes`, the stack's HOP nodes. A `HostChain`
  carries the chain's role, the id the host keeps it under, its genesis hash, its RPC endpoints and a cache key. The id
  comes from the build config's `chainIds` for that role, or else is the stack's id and the role joined by `/`.

  `staleChainCaches(chains, record)` names the chains whose cached data a host drops, because their cache key moved or
  the host has no key for them, and gives the record to store once it has. `BundledStack.chainId(role)` gives the id of
  a role's chain without reading the launch services.

  A native host that passed `launchServices` gets `restartRequired` once the core stores a copy that drops or restarts a
  chain the host launched with, or lists none of the endpoints the host launched with for it. That includes a copy the
  core itself runs at once. Any other change to the chains, such as an endpoint added or reordered, reaches the host at
  its next start. `truapi-host stack bundle --skip-same-projection` rewrites the bundled copy when a published copy
  moves any chain's endpoints, the relay's included, or the HOP nodes, so a fresh install launches with the ones the
  stack serves.

- 30dd946: A host's `fetchStackDescriptor` (`fetch_stack_descriptor` in Rust) returns a `StackFetchAnswer` on native and
  browser hosts: the HTTP status, the `ETag` and `Location` headers and, for a `200`, the body. The host sends the `GET`
  without following redirects and fails only when no answer came. The core decides what each status means.
  `StackFetchResponse` is removed, along with the browser's `document` and `notModified` answers. The method's docs
  cover the rest of what a host must do, such as `If-None-Match` and the `maxBytes` limit.
- 75904f0: Native hosts get the stack's payment asset. `StackServices.paymentAsset` names it, or is `nil` when the stack
  has none the core can use. The id an app keeps the asset under on the chain that runs Coinage comes from the build
  config's new optional `paymentAssetIds`, which maps a chain's role to an `assetId`. Parity's configs in `stacks/` list
  People, and `truapi-host stack verify --config` refuses a config whose `paymentAssetIds` names a role the stack has no
  chain for or leaves the core no payment asset to give.

  `StackServices.chainFacts(databaseDirectory:bundled:)` gives what the core knows of the stack's chains from the chains
  themselves, by chain id: the asset's symbol, decimals, pallet and id on the chain that runs Coinage, once the core has
  read its metadata on the chain that issues it. The core keeps the asset's values only when its symbol is 1 to 50 bytes
  long and it has at most 38 decimals. When the values change, the stack callbacks get `chainFactsChanged()`, which
  `StackHostBridge` gives an empty default. `NativeStackCallbacks` requires it, so a Kotlin host that implements that
  interface has to add it.

  When a new copy of the stack changes only the payment asset, a host that passed `launchServices` gets
  `restartRequired`. If the stack is allowed reserved values, the core refuses that copy instead.

- c768500: Product share links follow the stack's `web-gateway`. `Stack.productShareUrl(productId:)` gives
  `https://browse.dot.li/` for `browse.dot` and `https://dot.li/app.dim2` for `app.dim2.dot`, because the gateway's
  certificate covers one label only. A development product, a stack without a gateway, and a product whose link the
  gateway would open as another one, such as `app.dot.paseo`, get no link. `Stack.parseProductLink(input:)` reads both
  forms, and only on the stack's own gateway.

  `productIdShareHost` and `Stack.parseProductShareHost` are removed, and `Stack.productShareHosts()` is now
  `productShareHost()`. In Rust, `trinity_stack::WebGateway` builds and reads these URLs. `webUrl` refuses a name with a
  label no URL host takes, such as `xn--a`, in the path form too.

- d1828ce: At protocol v0.3, each failed item of an NFT purse operation's `Incomplete` status carries why it failed:
  `MovedByOtherParty`, `TimedOut`, `Unfunded`, `MovesExhausted` or `Other`. A product reads `MovedByOtherParty` to learn
  that the other side of a cheque took the item, without waiting for a timeout. `Incomplete.failed` holds
  `{ key, reason }` items in the v0.3 types, so code that reads it as keys has to change. A v0.1 or v0.2 product still
  receives the keys alone.
- dced66b: Native hosts tell the core whether this phone is the user's active installation.
  `HostRuntimeConfig.installationStatus` is required: pass the status the app last saved, or `Unknown`. Report each
  change with `notifyInstallationStatusChanged`. A host that has no device transfer passes `Active`.

  Product calls to NFT purses wait until this phone is the active one and NFT recovery has finished. If the user signs
  out during the wait, the call returns `Denied`. Recovery runs only on the active phone. A phone that becomes active
  again scans the user's other installations again.

  `exportDeviceTransferData` returns the NFT purse data of a phone that is handing over. The data has each purse with
  its name, owner and highest item index per installation, the items handed off, and the cheques.
  `applyDeviceTransferData` stores the data on the new phone. `nftMovesInFlight` counts the moves that a transfer does
  not carry.

  Rust hosts implement `InstallationProvider` in place of `InstallationIdProvider`. It adds `current_status` and
  `active_installation_status`. `start_core_services` is now async, so hosts must await it.

- da9ff00: Product storage is kept per wallet, so the next wallet to sign in on a device does not read what the previous
  one stored. While nobody is signed in, products read and write separate signed-out values. A `localStorage.subscribe`
  subscription follows sign-ins, sign-outs and wallet switches, and on a pairing host storage calls wait until the core
  has restored the stored session.

  Values under the old `truapi:product-storage:v1:` keys go to the first wallet a pairing host's core restores or signs
  in after the update, or to a signing host's own wallet. They move the next time the product uses its storage while
  that wallet is signed in. `UnscopedProductStorageOwner` documents the other cases.

  Breaking: hosts implement `ProductStorage.keys(prefix)`, and so do the iOS `HostStorageBackend` and the Android
  `HostStorage`. A host with one shared store clears a product in `clearProduct` by removing the keys that start with
  `truapi:product-storage:v2:<length>:<product id>:`. Native apps find the product a key belongs to with
  `productStorageKeyOwner`. The test host stores `productStorage` and `seedProductStorage` values for the wallet signed
  in at the time. The `truapi-host` CLI writes version 2 storage documents, which earlier releases skip and overwrite.

- ff57cc9: The native exports `privileged_product_id`, `privileged_product_label`, `pinned_pocket_cards`,
  `host_placed_chats` and `product_id_is_game` are removed, with the `HostPlacedChat`, `PinnedPocketCard` and
  `PrivilegedProduct` binding types. A host reads its privileged products from `Stack.privileged_products()` and the
  personhood product from `Stack.personhood_product_id()`.
- dbf91b6: Native hosts implementing render callbacks must switch from `NativeRendererObserver` to `RendererObserver`.
  To observe a worker from Rust or UniFFI, implement `WorkerObserver`. Its `changed` callback receives the execution
  handle in the `Running` state, and `finished` signals the end of the observation.

### Minor Changes

- 8aa9084: Native apps can ship a file with what their stack's chains say of themselves, so a new install knows each
  chain's native token and the payment asset before the core has read the chains. Pass the file to
  `StackServices.chainFacts` as `bundled`. What the core has read comes before what the file says.

  The file also gives each chain's `addressPrefix`. The core doesn't read that one, so it is `nil` without the file.
  When the core's database does not open, everything comes from the file, and the call throws if there is no file for
  this stack and its payment asset. A file that is not in the expected format also makes the call throw.

  `truapi-host stack chain-facts --config <build config> --out <file>` writes the file, and leaves it as it was when a
  chain cannot be read.

- f6cacba: Native hosts get each stack chain's native token. Once per launch, the core reads `tokenSymbol` and
  `tokenDecimals` from the spec of each of the stack's chains and keeps them in its database.
  `StackServices.chainFacts(databaseDirectory:bundled:)` gives them as each chain's `nativeToken`, which is `nil` for a
  chain whose spec names no token. When a token the core keeps changes, the stack callbacks get `chainFactsChanged()`. A
  token read under one generation of a stack is not used for the next, so after a new generation a chain has the one the
  build ships, if any, until the core reads it again. A build config's `paymentAssetIds` may not give a chain `assetId`
  0, since the apps keep the native token there.
- 910fa8e: Native hosts can let the core decide what their stack banner shows. A host makes one `StackNoticeTracker` in
  Swift or Kotlin for its audience, users or testers, and passes it each `StackStatus` and each notice the user closes.
  The tracker answers with a `StackNoticeChange`: show a notice, hide the banner or leave it as it is. A notice the user
  closed stays hidden for as long as the tracker lives. Testers see every state of the stack. Users see notices only for
  a stale copy and for a newer copy that waits for the next start, because only the stack's operator can fix the others.
  Browser hosts get no tracker. The core in every host, the browser's included, logs each status under
  `truapi.stack.status`, a marker that `CORE_MARKERS` in `@parity/truapi-host/markers` keeps on the device.
- f62f513: Native hosts can take the services and contracts their own features use from the stack the core runs.
  `BundledStack.launchServices(databaseDirectory)` in Swift and Kotlin gives the DUB, TURN and IPFS gateway URLs, the
  dotNS contracts, the `AccountDataStore` contract and the Coinage instance of the copy a runtime on that directory
  starts from. What that copy lacks, except the `AccountDataStore` contract, comes from the bundled copy. With no
  directory, or one whose database does not open, everything comes from the bundled copy. The call fails when neither
  copy names a service the host needs. A host reads them before it builds the runtime and passes them in as
  `HostRuntimeConfig.launchServices`.

  A newer copy that changes any of them runs from the next start, and `StackStatus` sets `restartRequired` once that
  copy is stored. Web hosts get `restartRequired` for such a copy too. When the copy a runtime starts from gives other
  services than the ones passed in, the runtime sets `restartRequired` from its first status.

  `truapi-host stack verify --config` refuses a copy that lacks a service a native app launches with, since a fresh
  install of that app would stop at launch. `truapi-host stack bundle --skip-same-projection` rewrites the bundled copy
  when a published copy moves the TURN or IPFS gateway URL, as it does for the DUB.

- 7947b7d: The native `Stack` has a new method in Swift and Kotlin, `networkSuffix()`, which returns the bytes that
  personhood proof contexts are built from: the stack's dotNS TLD, such as `paseo`. A host can call it on the bundled
  stack before the runtime starts, for example to build the proof contexts of its allowances. The core refuses any newer
  copy of the stack with a different TLD, so every runtime built on that stack gets the same value. The browser host API
  doesn't change.

  `Stack` also gets `parseProductLink(input:)` and `productIdFromName(name:)`. They read a product link the way the core
  reads navigation: a link under any TLD the stack accepts names the product by the id the stack serves it under. On a
  stack whose TLD is not `dot`, they read a `dot` link as the stack's own product, so `game.dot` on a `paseo` stack
  opens `game.paseo`. The free functions of the same name still take an explicit TLD and match only that one.

- 320d14e: `statementStore.submit` version 2 answers with how far the statement got: `Stored` when a Statement Store
  node accepted it, `Broadcast` when a host on the light client handed it to the network and no store confirmed holding
  it. A store can still drop a broadcast statement, for instance when the signer's account is full, and the product is
  not told. A version 1 caller still gets an empty success. A product built against this version needs a host that
  serves version 2 of `statementStore.submit`. Hosts from 0.27 refuse it with `UnsupportedVersion`, which products see
  as `Unsupported`, and earlier ones answer with `MalformedFrame`. A web host on the light client updates
  `@parity/truapi-host` and `@parity/truapi-provider` together: with an older provider, a statement that was only
  broadcast is reported as `Stored`.

### Patch Changes

- 320d14e: On the light client, `statement_submit` reads the signer's Statement Store allowance at the verified best
  People-chain block before it broadcasts. A missing or depleted allowance answers `rejected` / `noAllowance` and data
  larger than the allowance answers `rejected` / `dataTooLarge`, as a node does. An allowance that cannot be read within
  15 seconds answers `unknown` / `allowanceUnavailable`, which the core treats as unsent and the SSO paths send again.
  Nothing is broadcast in those cases. A statement that is broadcast answers `new` with `"retention":"unverified"`,
  since no store confirmed holding it.
- e5b06e1: A signing host's own session that started before its user's username was registered gets the username once
  the dotNS gateway registers it, without a restart. Until then the core watches the gateway's `AccountNames` record of
  the session's accounts at finalized blocks. It then reports the session's usernames to the host through
  `authStateChanged`, and a product's `getUserId` answers with the username.
- d475142: Ring-VRF membership proofs find the member's ring through `Members.Members` and read it at the best head. A
  suspended member is refused as soon as the pallet marks the suspension, for the statement allowance, Bulletin storage,
  allowance renewal, PGAS claims, Honour votes and product key proofs alike. A member whose ring root does not include
  their key yet gets an error that PGAS claims retry, instead of being treated as having no personhood.

  The `truapi-host` CLI's `alloc-check` and `pgas-check` no longer take `--lookback`, and no longer print
  `current_ring_index`. `register-name` proves with the People ring's exponent.

- 527e33f: Native hosts can replace the device encryption key while they run, with `replace_device_encryption_key`. A
  device that takes over another device's key in a device transfer then reads what contacts encrypt to that key. An
  active session announces `AuthState::Connected` again with the new public key.
- 30dd946: A `StackMismatch` in the Swift and Kotlin bindings prints the core's own description of the mismatch, such as
  `the relay chain gave genesis hash 0x…, not 0x…`, through `description` in Swift and `toString()` in Kotlin. A native
  host can log or show a mismatch without formatting each variant itself, and the text stays the one the core writes to
  its own log.
- 0e12c0e: NFT recovery on native hosts finds the user's other installations. The core decrypts their records with the
  same key as the Android and iOS apps, so NFTs from before a reinstall are recovered.
- 9f10899: Native hosts read every privileged product of their stack from `Stack.privileged_products()`. Each entry
  carries the product id and what a host uses the product for: the chat it places (`Chat`, with the room id and name),
  the Pocket card it pins (`Pocket`, with the card id and title) and the Collectibles slot (`Collectibles`).
  `Stack.personhood_product_id()` names the product a host derives the person keys and the identity account under, and
  `product_id_is_game` tells whether a product id is the game product.

  `privileged_product_id`, `privileged_product_label`, `pinned_pocket_cards` and `host_placed_chats` are deprecated.
  They stay exported and return what they returned before, now read from the same list.

- Updated dependencies [6c5b582]
- Updated dependencies [5b985bf]
- Updated dependencies [6e91fa2]
- Updated dependencies [5f04002]
- Updated dependencies [855f4fc]
- Updated dependencies [d475142]
- Updated dependencies [8aa9084]
- Updated dependencies [6c5b582]
- Updated dependencies [f6cacba]
- Updated dependencies [75904f0]
- Updated dependencies [f62f513]
- Updated dependencies [0d76980]
- Updated dependencies [d1828ce]
- Updated dependencies [07bbc56]
- Updated dependencies [da9ff00]
- Updated dependencies [ec6d88d]
- Updated dependencies [3d6b002]
- Updated dependencies [4b25213]
- Updated dependencies [1c9d327]
- Updated dependencies [320d14e]
  - @parity/truapi@0.35.0

## 0.34.0

### Major Changes

- fb0d492: The core serves the Chat Extension v2 requests of `chat`: `setRoomMetadata`, `setRoomPreview`, `deleteRoom`
  and `updateFeed`, and the configuration that each `createRoom` declares. It screens every field and checks that the
  product hosts the room. A field of these requests that fails the screen fails the call with `MalformedFrame`, except
  an oversized text or custom payload in `updateFeed`, which fails it with `MessageTooLarge`. The node of a HOP media
  item must be one of the HOP nodes the stack lists, written as the stack writes it. Any other node fails the screen,
  also on a stack that lists none. An id of these requests and of a version 2 `createRoom` passes byte for byte or fails
  the screen: one with surrounding whitespace or not in Unicode NFC is refused, never rewritten. A display name is
  trimmed but keeps the spelling the product wrote.

  `deleteRoom` refuses only a room that the product takes part in as a bot, and passes every other room to the host,
  which deletes a room that does not exist without an error. A host that does not serve `setRoomMetadata`,
  `setRoomPreview`, `deleteRoom` or `updateFeed` answers `Unsupported`, and any other failure of the host fails the call
  with `HostFailure`. A room with the default configuration is a room the host stores, and the host stores its feed
  updates; a room with `productSource` only shows them.

  In a room the host stores, the user writes and reacts only through the host: a feed update or a preview that names the
  user as the author of a message, of the message a reply quotes, or of a reaction fails with `NotOwner`.

  The icon of a version 2 `createRoom` (`icon?: ImageSource`), the icon change of `setRoomMetadata` (`Keep`, `Remove` or
  `Set(ImageSource)`) and an image badge of `setRoomPreview` (`ImageSource`) are the image sources of the renderer:
  inline PNG, JPEG or WebP bytes of at most 64 KiB, the CID of a Bulletin preimage, or a path in the product's archive.
  Any other value fails the screen and fails `createRoom` with `Unknown`.

  Version 1 room creation keeps its wire and its icon rules: an icon those rules refuse still fails `createRoom`. Of the
  icons they accept, an inline PNG, JPEG or WebP image sent as a `data:` URL with a Base64 payload is preserved and
  reaches the host as an `ImageSource` with the same bytes. Any other accepted icon, such as an `https` URL, an inline
  GIF or AVIF image, or an image `data:` URL without a Base64 payload, creates the room without a custom icon.

  A message body, a room description and an empty-room text may carry U+200B (zero width space) and the tag characters
  of subdivision flags, as text a person writes, also in the text of `postMessage`. The other bidi and control
  characters stay refused.

  A version 2 reaction, in a feed update, a message's reaction summaries or a preview, is one emoji or emoji sequence of
  the Unicode emoji data, not text. The host receives its fully qualified form, so a bare U+2764 and U+2764 U+FE0F are
  the same reaction, and two summaries of one message that name the same emoji fail the screen. A skin tone makes a
  different emoji. The reaction of `postMessage` keeps its rules.

  `createRoom` is one call to the host. The host keeps the configuration of the request with the room, for a new room
  and for a room that exists, or refuses it before it creates anything. A change of `productSource` discards the stored
  messages or the cached pages of the room, and its preview.

  Breaking for a v2 product: the configuration has `productSource` and `reactionDetails`. A room with `productSource`
  also gets the `Seen` user action when the user sees its newest message, because RFC 0002 makes seen reports part of
  the message source. `setRoomPreview` and `updateFeed` have no `RateLimited` error. The version 2 `createRoom` request
  of 0.33.0 and of this release do not decode each other: a product built against 0.33.0 gets `MalformedFrame` from a
  host with this release, and a product built against this release gets it from a 0.33.0 host. The same holds for a
  `setRoomMetadata` that changes the icon and a `setRoomPreview` with an image badge, whose icons are image sources now.
  The version 1 `createRoom` wire is not affected.

  Breaking for a web host that serves chat: its `chat` callbacks must now also implement `chatRoom`,
  `setChatRoomMetadata`, `setChatRoomPreview`, `deleteChatRoom` and `updateChatFeed`, and its `createChatRoom` keeps
  `request.config` with the room. The `request.icon` of `createChatRoom` is an `ImageSource` or `undefined`, not text,
  for a room of either version. `chatRoom` answers how the product takes part in a room: the tag `Unknown` for a room
  the product never created, `Bot` for a room it takes part in as a bot, or `Hosted` with the configuration of a room it
  hosts, and the core calls it once before each change to a room. `setChatRoomMetadata`, `setChatRoomPreview`,
  `deleteChatRoom` and `updateChatFeed` answer `"Applied"`, or `"Unsupported"` for a request the host does not serve. A
  typed host that leaves out a callback does not compile, and a raw callback set without one serves no chat at all. A
  callback that throws fails the request with `HostFailure`, with two exceptions: a throwing `createChatRoom` fails
  `createRoom` with `Unknown`, and a throwing `chatRoom` fails `setRoomFooter` with `Unknown`.

  Breaking for a Rust `ChatPlatform` host: `create_chat_room` keeps `request.config` with the room, or refuses it before
  it creates anything, and its `request.icon` is an `Option<ImageSource>`. It has no default, so a host that keeps only
  the default configuration refuses any other itself. `ChatPlatform` has a required `chat_room`, which answers a
  `ChatRoomState`, how the product takes part in the room: `Unknown` for a room the product never created, `Bot` for a
  room it takes part in as a bot, or `Hosted` with the configuration of a room it hosts. The core calls it once before
  each change to a room, and a host that cannot read its rooms returns an error. `ChatPlatform` also has
  `set_chat_room_metadata`, `set_chat_room_preview`, `delete_chat_room` and `update_chat_feed`. Each answers a
  `ChatRoomChangeOutcome`, and each has a default that answers `Unsupported`. A Rust host that builds its stack from
  parts passes `Stack::new` the URLs of the HOP nodes it lists, as a descriptor's `hop` service writes them, before the
  reserved values. An empty list lists none, and the core then refuses every HOP media item.

  The chat host of the `truapi-host` CLI keeps only the default configuration and refuses any other, and it answers
  `Unsupported` to `setRoomMetadata`, `setRoomPreview`, `deleteRoom` and `updateFeed`.

- 2803bf7: `truapi.signing.createAndSubmitTransaction` takes a SCALE-encoded call for one of the caller's accounts. The
  host decodes it against the chain's metadata and asks the user to confirm it, unless the account is the caller's own.
  The host does not register, sign, broadcast or retry the call yet. An approved call answers `Ok`, and nothing reaches
  the chain. Only native signing hosts serve the call, and the browser and pairing hosts answer `Unsupported`.

  `confirmUserAction` receives a new review, `Content`, whose contents the core renders in full. It names the asking
  product with the name and icon its manifest gives it, the account that signs, the call's pallet and call name, and the
  whole call as text. A host shows these as given and answers approved or rejected. Hosts that match on the review's tag
  must handle `Content`.

- e6569f1: A `tracing` warning or error raised anywhere in the crate stays on the device. `truapi.tracing.warn` and
  `truapi.tracing.error` are `Local`, so what leaves the core is a named condition rather than whatever free text a call
  site wrote.

  Fourteen markers carry the conditions worth exporting. At warn there are `truapi.chain.call_failed`,
  `truapi.chain.follow_interrupted` and `truapi.funding_provider.cancel_answer_unfit`. At error there are six
  `truapi.wire.*` frames the core could not act on, two `truapi.durable.*` faults and three `truapi.funding_store.*`
  faults. Each carries counts and labels drawn from the core's own types, never a message.

  The bridge's own markers stop carrying an error's own sentence. A `truapi.ws_bridge.` detail is now a socket error's
  kind, a WebSocket error's variant, a product runtime error's variant, or a connection's port, so the fifteen of them
  that leave the device carry neither a peer's address nor whatever text an error wrote about one.

  The follow budget marker stops carrying a sentence. `truapi.chain.follow_budget_reached` carries the chain, how many
  follows hold a slot and the budget, then counts over those follows: how long the longest has held one, how long any
  has gone without a call, how many have never had one, how many have lost their receiver, and the calls they have taken
  between them. A slot nobody is reading can be told from honest load without reading a line. The line that names each
  follow stays on the device.

  Every `error!` in this crate has a marker. The catch-all also carried every untargeted warning here, and every warning
  and error a sibling crate raised, since the prefix it matched covers `truapi_provider` and `truapi_server` as well.
  Those all stay on the device now.

  A condition that can repeat reports once over a connection, or once a table, rather than once an occurrence, so a
  product framing every call wrongly and a store left behind by a format bump each cost one event and a count.

  A host gives every marker its own rate budget. The two catch-alls become fourteen named markers, so the core holds
  thirty-one budgets where it held nineteen.

  The table holds 75 markers, 31 of them exported.

- 72552b8: `createTransaction` moves to v0.3 and drops the `contacts` parameter. The host no longer replaces declared
  contact handles with the accounts they resolve to: it signs the call exactly as given, so a handle left in the call is
  signed as the 32 bytes it is and pays nobody. v0.1 and v0.2 callers still fill the field, and the host ignores it and
  logs a warning. `UnknownContact` is deprecated, since no call fails with it. The parameter did not keep the recipient
  private, because the signed transaction carried the resolved account back to the product. A product built against this
  version needs a host that serves v0.3 of `createTransaction`; an older host refuses it with `UnsupportedVersion`,
  which products see as `Unsupported`, and earlier ones answer with `MalformedFrame`.

  The handle cache, the `ContactsPlatform::contacts` lookup callback (`HostContactLookup` / `HostContactMatches`), and
  `notifyContactsChanged` / `notify_contacts_changed` are removed from the core, the wasm and UniFFI surfaces, the
  `@parity/truapi-host` worker protocol, and the Swift and Kotlin host packages. Nothing calls them once substitution is
  gone. A host implementing `ContactsHostBridge` drops its `contacts` method; `contacts.pick` and `contactUsernames`
  stay, and `contacts.pick` still mints and returns a handle.

- d87f170: The expanded card calls are named after what they do. `expandedCard.setFaceShown({ shown })` is
  `expandedCard.setCardCovered({ covered })`, and `covered` is the opposite of `shown`:
  `setCardCovered({ covered: true })` sends touches over the card to the page. `expandedCard.setBackShown({ shown })` is
  `expandedCard.turnCard({ side })`, with `side` set to `"Front"` or `"Back"`. Products rename the calls and invert the
  flag they passed to `setFaceShown`.

  A Pocket card definition's `faceShown` is `startsCovered`, again inverted, and defaults to `false`. Hosts no longer
  read `faceShown`, so a manifest that still sets it opens the card uncovered.

  Until a product updates, its cover calls do the reverse of what it asks: the requests keep their method ids and
  encoding, so the old `setFaceShown` arrives as `setCardCovered` with the opposite meaning. Its `setBackShown` still
  turns the card as before.

  Hosts implement `setExpandedCardCovered(covered)`, which answers an `ExpandedCardCoverOutcome`, and
  `turnExpandedCard(side)`, which takes a `PocketCardSide`. `PocketCardSide` is now a protocol type, so TypeScript hosts
  get it from `@parity/truapi`.

- deca931: `game.remindNextGame` version 2 answers with the `alarm`, `notifications` and `calendar` permissions the host
  consulted, each `Granted`, `Refused` or `NotAsked`, and a version 1 caller still gets an empty success.
  `GameHostBridge.scheduleReminder` returns that `HostRemindNextGameResponse` on iOS and Android, and
  `GamePlatform.scheduleGameReminder` in `@parity/truapi-host` resolves it. A host fails the call as a host failure, and
  drops the reminder the product held, when the OS refuses the calendar or the permission that delivers the reminder.
- 37487a9: Remove the guest methods `worker.beginOperation` and `worker.endOperation`. Products should remove these
  calls. The host feature that needs a worker owns its lifetime. An assigned funding session already holds its provider
  through an outstanding payout or refund.

  Calls from older guests to retired wire methods `(19, 0)` and `(19, 1)` receive `UnsupportedMessage`. Hosts can remove
  their product-operation callbacks. Disposing a browser or Node host ends its session immediately.

  On Android and iOS, this applies to the Rust TrUAPI runtime. The separate Nova bridge continues to handle its legacy
  operation records.

- 5f3efd5: A renderer `Text` node can name the four typography styles between `HeadlineLarge` and `TitleMediumRegular`:
  `HeadlineMedium`, `HeadlineSmall`, `TitleExtraLarge` and `TitleLarge`. They take the next SCALE indexes, so trees that
  name only the existing styles encode as before.

  A host that maps every `TypographyStyle` handles the four new cases. The iOS and Android hosts draw them with the
  design system tokens of the same names. A host built before this release cannot decode a tree that names one of them.
  The first such tree fails the render stream it arrived on, and the iOS and Android hosts keep what they last drew for
  that body, or nothing if they never drew one. They open the stream again, which fails the same way for as long as the
  product sends that tree, and on iOS a chat or footer card stops after three streams in a row that drew nothing. Other
  render streams of the same product keep running.

- d412830: Every exported marker declares what it carries. The marker table names each attribute a marker may be given
  and the kind it is given as, and an exported marker carries nothing else. A key written at a call site but not
  declared in the table is refused on its way in, so a host only ever indexes keys the table named.

  The kinds say where a value came from. A label is one of a closed set written in the core's own source, so it cannot
  be a string the core was handed. Text is a runtime string, bounded rather than closed. The rest are counts and
  conditions. A label and a runtime string look the same once built, so the table is what tells them apart, and a key
  declared as a label cannot be filled from text.

  The WebSocket bridge carries events rather than lines. Each of its fifteen exported markers reaches a host as the
  typed attributes every other marker uses, so a refused connection's port is a count and a socket error's kind is a
  label rather than a sentence the bridge composed. Each connection's events go to the execution that opened it, and the
  peer address a local marker names stays on the device.

  A chain call failure names its kind in the same lowercase form as every other label, so `truapi.chain.call_failed`
  carries `unavailable` and `host_failure` rather than their Rust spellings.

- 9aba445: A marker that records something going normally stays on the device. `Severity` carries `Warn` and `Error`, so
  a marker recording normal progress cannot be declared exportable at all, and the twenty that were are `Local`:
  `truapi.core.started`, five `truapi.ws_bridge.*` and fourteen `truapi.funding.*` facts.
  `truapi.funding.ended_unexpectedly` stays `Export(Error)` so a fault can still be alerted on. Nineteen markers are
  exported, seventeen at warn and two at error.

  The marker table `@parity/truapi-host` publishes under `./markers` narrows with it. `MarkerSeverity` is
  `"warn" | "error"`, so a host matching on `"info"` drops that branch.

- 1e1954e: A product that signs with its own account gets no confirmation prompt from the host it runs on, whichever
  call it uses: `createTransaction`, `signPayload`, `signRaw`, `signVrf`, their legacy-account forms, and the deprecated
  unwatermarked `signRaw`. Signing with another product's account still asks, and so does signing with the wallet's
  identity account. A pairing host sends the request to the phone, which still reviews every request a paired host
  relays.

  The test host records no review for these calls, so `getSigningLog()` and `reviews()` no longer list them, and a
  refused confirmation no longer fails them.

- c96bc69: A pairing host asks its signing host to move the paired session to new keys once its keys are more than a day
  old, checking after each restore and once an hour while a session is selected. A session whose `SessionTimes` slot
  cannot be read is not checked. The core sends the signing host a `RotateSessionRequest`, SSO message 25, signed by the
  new statement key, and the signing host answers with `RotateSessionResponse`, message 26, which is `Ok` or a
  `RotateSessionError`: `Unsupported`, `Replaced` or `Rejected`. The new keys wait in the new `PendingSessionRotation`
  core storage slot until the answer arrives, so a lost answer or a restart sends the same request again. Once answered,
  the core stores the session on the new keys with its pairing time and its allowance and automatic-signing grants. That
  store change restores the session, so the restore also applies the 30-day limit. A signing host that refuses the
  change, or acknowledges the request as undecodable, leaves the session on its keys, and the next restore asks again.
  `Replaced` means the signing host served another change of the same keys, usually one another instance sharing the
  store started at the same moment, so the core waits up to a minute for the store to hold the session on other keys and
  ends the session only if it still holds the old ones. A signing host that neither answers nor acknowledges the request
  leaves it pending, and later checks send it again, up to three requests in all, counted in `PendingSessionRotation`
  across restarts. After the third, the core gives the change up as it does a refusal. The Android app's signing host
  needs this, because it drops a message it cannot decode without answering. A signing host's `Disconnected` for keys
  with an unanswered change sends the change again and waits up to 15 seconds for the answer. With no answer, the
  session ends then. A refusal or `Replaced` waits for another instance's store as `Replaced` does, and a session that
  wait ends raises the `truapi.session.replaced` core event, which stays on the device. Hosts back
  `PendingSessionRotation` with the same store as `AuthSession`, shared the same way: a host that routes core storage
  slots by key, as dot.li does, routes it with `AuthSession`.

  The core's own signing host answers `Unsupported`. The `truapi-host` CLI's signing host and the iOS app's run it, so a
  session paired with either stays on its keys. The `truapi-host` CLI's pairing host changes its keys the same way and
  clears `PendingSessionRotation` with the auth session on logout.

- e6c1084: A pairing host drops a paired session once it is 30 days past pairing. The core records the time a session
  was paired in the new `SessionTimes` core storage slot, and when it restores the session in the `AuthSession` slot, at
  boot or after a store change, it clears a session paired 30 days ago or more, with its automatic-signing and allowance
  grants. Its `ProductSubtree` slots for products not opened since launch stay, as for any session the core clears, and
  removing them is the host's job, so a session that expires at boot leaves all of them. The check runs only on those
  restores, so a host that keeps running past the 30 days without a store change keeps the session until its next
  restore. A session given to `activateExternalSession` is the host's to expire. A session stored without times keeps
  working, and its 30 days start at the first restore that sees it. Hosts back `SessionTimes` with the same store as
  `AuthSession`, shared the same way: a host that routes core storage slots by key, as dot.li does, routes
  `SessionTimes` with `AuthSession`. The core deletes `PairingDeviceIdentity` once a login commits or a stored session
  is restored, since the session holds the same keys.

  The `truapi-host` CLI's pairing host ends its sessions the same way, and clears `SessionTimes` with the auth session.

- d670e71: The core names the privileged products, Humanity (`peopl`), Jollity (`dim2`) and Collectibles (`stash`), on
  every network. Native hosts get them from `PrivilegedProduct`, `privilegedProductId` and `privilegedProductLabel`
  rather than writing the labels themselves.

  The native runtime pins the Humanity card in the Pocket on its stack's network by itself, so `HostRuntimeConfig` has
  no `pinnedPocketCards` field. A host that draws a pinned card before the runtime lists it reads
  `pinnedPocketCards(networkSuffix)`, and `hostPlacedChats(networkSuffix)` lists the chats every host places. Web hosts
  are unchanged.

- 9686b7f: `ProductRuntimeConfig.stack` is `{ config, descriptor }`, the bytes of the host build's config and of the
  descriptor copy that config names, in place of `{ pointer, descriptor, allowsReservedValues }`. The config is a
  `*.build.json` file in the format `truapi-host stack verify --config` checks, and the core reads the stack's link and
  the build's policy on reserved values from it. The core refuses a config it cannot read, and any other field on
  `stack`, such as `pointer` or `allowsReservedValues`, with an error that names the field. A config that does not allow
  reserved values may name an unsigned stack, such as a local previewnet-engine network. The core then trusts whoever
  serves its descriptor, and takes a fetched copy even when its `sequence` is lower than the one it holds. Later starts
  keep that copy while builds bundle the same copy or one with a lower `sequence`.
- 8cfbcdb: The core serves products under the stack's own TLD. A stack may use any TLD that is a DNS label except `li`
  and `localhost`, and `dot` only in a build that allows Polkadot's reserved values, so a fork with its own TLD can run
  products. A host on `paseo` no longer runs `.testnet` products, and a host on `testnet` no longer runs `.paseo` ones.
  `productRuntime` throws for an id the stack does not serve, and a call that names a product it does not serve answers
  `MalformedFrame`.

  A name can still be written under `dot` on any stack. On a stack with another TLD it names the stack's own product,
  because the stack's dotNS registry resolves it: on a `paseo` host `game.dot` is the product `game.paseo`, with that
  product's accounts, entropy, ring-VRF aliases, storage and everything else the core keys by the product id. The core
  reads a name this way in a call or a paired host's request that names a product, and in a link, share host or Pocket
  deeplink, and it answers with the id it serves. The wallet and a pairing host derive nothing under a `dot` id unless
  their stack's TLD is `dot`.

  A host passes the core ids its stack serves, so the two never hold different ids for one product. A runtime's
  `parseProductId` gives that id for a name: it answers the id the host's stack serves the name under and rejects a name
  the stack does not serve. The wasm module's own `parseProductId` checks syntax only and accepts any TLD. With
  `game.dot` on a `paseo` stack, `productRuntime` and `createProvider` throw an error that names `game.paseo`,
  `claimWorker` holds nothing, which the core logs at `warn`, and the permission status calls reject, because a status
  stored under that name is one no product reads. They reject the same way when a request names `game.dot`, as the
  target of an account access for example. `clearProductState` clears the grants and the product storage kept under
  exactly the id it is given.

  A product that an earlier release ran as `name.dot` on such a stack runs as `name.<tld>`, with new accounts and none
  of what was stored under the `dot` id: its storage, Pocket cards, chat rooms, ring-VRF registrations and stored
  permission statuses. `clearProductState("name.dot")` drops its grants and its storage. The rest stays in the host's
  store, where no product reads it. The CLI reads `--product-id name.dot` as `name.<tld>`, so its default product and
  any product a user selected under `.dot` get new accounts too.

  The test host follows the same rule. Its test stack is on `paseo` and its default product is `mock.paseo`. The
  Playwright fixture, `createMockClient`, `productAccountAddress`, `getProductAccountAddress` and `seedProductStorage`
  read `tx-demo.dot` as `tx-demo.paseo`, and `productAccountAddress` takes a `testStack` for a host on another one. A
  suite that funded the account of a `.dot` product funds the new address once.

  A trusted label is trusted only under an id the stack serves, in permission prompts and in the stored statuses a host
  reads.

  A signing host refuses a paired host's request when its stack does not serve the caller or a product the request
  names. A pairing host on another stack, such as dotli on previewnet paired with a CLI wallet on paseo, gets that error
  on its first relayed request for one of its own `.testnet` products.

  `hasTrustedRemotePermissions` is no longer a free function of the wasm module. The wasm pairing and signing host
  runtimes answer it for their stack, but `@parity/truapi-host` runs them in a Worker and does not expose it; a browser
  host reads `permissionAuthorizationStatus` instead. Native hosts open the bundled stack with
  `Stack.openBundled(stack)` and call `parseNavigate`, `productShareHosts`, `parseProductShareHost` and
  `hasTrustedRemotePermissions` on it.

- 04e6b9d: After a wipe a stack keeps its id but gets new chains, and the core kept using what it had read from the old
  ones. It now recognises a wipe by the stack's id, the descriptor's `generation` and the Asset Hub, People and Bulletin
  genesis hashes. It then reads manifests again and drops the ring-VRF registry's rings on chains that are gone, and a
  pairing host asks for allowance keys again. The session and stored permissions stay.

  A pairing host restores a session with the usernames it stored, without waiting on dotNS, and looks the usernames up
  on every activation. When a lookup changes them, also by finding no username and clearing them,
  `account.connectionStatusSubscribe` reports `Connected` again and the host gets another `AuthState.Connected`.
  Activating the selected session again, also with other usernames, keeps it with its allowance keys and the requests
  waiting on it. An activation that finds the slot rewritten with that same session rejects with `Changed` and keeps the
  session.

  On the first start after the update, the core reads manifests again and a pairing host asks for allowance keys again,
  as after a wipe. The core also drops the stored ring-VRF registry with its provider choices. On a signing host
  `ring_vrf_sign` then fails with `KeyNotRegistered` for every key until its product registers it again. On a pairing
  host only a product with an auto-signing key gets `KeyNotRegistered`, until it lists or registers its keys again.

- 9c864af: After a chain is wiped, the same endpoint serves a new chain. The core now checks for that: it asks every
  chain connection for its genesis hash with `chainSpec_v1_genesisHash` before using it, including a product's
  connection to a chain outside the stack. If the hash isn't the one the connection was opened for, the core drops the
  connection and calls to that chain fail. A chain of the stack then shows up in the new `StackStatus.mismatches`.

  Breaking: a chain whose node doesn't answer `chainSpec_v1_genesisHash` can't be used, whether or not it is in the
  stack. A build with an old descriptor can't reach a wiped chain until it has the new descriptor. Pass
  `fetchStackDescriptor` so the core can get it. While a chain is listed the core asks every five minutes instead of
  every hour. A host that only passes `stackChanged` still hears when `mismatches` changes.

  On a pairing host, `createTransaction` also fails with `ChainUnavailable` rather than `Unknown` when the node behind
  the People connection that carries the request to the paired wallet hangs up or goes silent when asked for its genesis
  hash. So does a dial the chain provider reports as a transport or handshake failure, as `truapi-provider` does. A
  `chainConnect` or `chain_connect` callback that fails or returns no connection is still `Unknown`. A halted People
  chain already gave `ChainUnavailable`. A v0.1 caller still gets `Unknown`.

  An unreachable chain isn't listed, and a runtime built from `testStack` isn't checked.

- 9f435b1: A build that sets `reservedValues.allowed` pins its stack to the descriptor it bundles. The core refuses a
  fetched copy that gives a chain role a different genesis hash, adds or drops a chain role, or changes `assets`,
  `contracts`, `dotns` or `coinage`. It keeps the copy it holds and reports `lastRefresh` as `refused`. A signed copy
  like that can mean a stolen key, and the core logs a warning once for each one. A stored copy that changes one of
  those fields is ignored.

  Breaking: a host that sets `allowed` no longer follows an operator who wipes the stack's chains, redeploys its
  contracts or changes its assets. Each of those needs a new build that bundles the new descriptor. Set `allowed` only
  on a stack that names a reserved value, as dotli does for pcf-devnet.

  Breaking for the `truapi-host` CLI: a `--stack` that names Polkadot's genesis hashes or the `dot` TLD, such as a fork
  of Polkadot, runs only with the new `--allow-reserved-values`. The core then pins it to the first copy the CLI
  fetched. Among the built-in networks only pcf-devnet allows reserved values, and paseo-next-v2 and previewnet still
  follow a wipe.

  On a pinned stack the core also runs each chain's bundled `lightSpec`, whatever a newer copy names. A host should open
  its light client from the bundled descriptor, because `StackStatus.descriptor` carries no signature.

  `truapi-host stack bundle --skip-same-projection` also writes a published copy that changes only a pinned field, on
  every stack.

- b0d9650: A host build can add to the core's reserved values, in the `reservedValues` of its build config. The test
  host's `testStack.reservedValues` replaces `testStack.allowsReservedValues` and takes a `ReservedValuesPolicy`, whose
  doc says what the core reserves and which policies it refuses. The core refuses a field `testStack` does not have, so
  a config that still passes `allowsReservedValues` is refused by name. The bundled descriptor has to pass the build's
  policy even on a device that holds a newer stored copy, so a build whose policy refuses its own bundle fails to start
  everywhere.
- 37487a9: Use `const claim = runtime.claimWorker(productId)` when a feature needs a worker and call `claim.release()`
  when that work ends. This replaces the host's paired `acquireWorker` and `releaseWorker` methods. Opening a render
  stream no longer takes a reference. Hosts that previously relied on rendering to keep a worker running must hold a
  claim for the lifetime of the surface, including across render retries.

### Minor Changes

- 50a68d7: A host answers a feed update with a `ChatFeedOutcome`, not a `ChatRoomChangeOutcome`: `Applied`; `Refused`
  with the `HostChatUpdateFeedError` that names why it did not apply the update, which the product receives as its
  error; or `Unsupported` for a host that does not serve feed updates, which the product receives as `Unsupported`. The
  web callback `updateChatFeed`, `updateFeed` of the Swift and Kotlin bridges and `ChatPlatform::update_chat_feed`
  return it, and throw only for a failure of the host, which the product receives as `HostFailure`. Their defaults
  answer `Unsupported` (`ChatFeedOutcome.unsupported` in Swift, `ChatFeedOutcome.Unsupported` in Kotlin). A preview and
  a delete answer a `ChatRoomChangeOutcome`.

  The core bounds the v2 chat fields that a host draws. A message has at most 64 reaction summaries, a room description
  or placeholder is at most 1 KiB, and a HOP file has a size from 1 byte to 128 MiB. A field over a bound fails the call
  with `MalformedFrame` before the host sees it.

  A feed update or a preview can carry a contact event, a call or a payment. The core passes these records to the host
  unchanged, and the host decides how to show them.

- fb0d492: Native hosts serve Chat Extension v2 through the Swift and Kotlin packages. `ChatHostBridge` has `room`,
  `setRoomMetadata`, `setRoomPreview`, `deleteRoom` and `updateFeed`, and a `createRoom` that takes the configuration of
  the room and keeps it with the room in one step: `createRoom(roomId:name:icon:config:)` in Swift, and a four-argument
  `createRoom` in Kotlin. Its icon is an `ImageSource`, or `nil` (`null`) for no icon.

  `room` answers a `ChatRoomState`, how the product takes part in a room: `.unknown` (`Unknown` in Kotlin) for a room
  the product never created, `.bot` (`Bot`) for a room it takes part in as a bot, or `.hosted(config:)` (`Hosted`) with
  the configuration of a room it hosts, and the core calls it once before each change to a room. Its default finds the
  room in `listRooms` and pairs a room the product hosts with the default configuration, so a host that keeps other
  configurations overrides it.

  A host that does not implement the new requests yet keeps serving products as before. The three-argument `createRoom`,
  `postMessage` and `setRoomFooter` keep their shapes. The four-argument `createRoom` creates a room with the default
  configuration through the three-argument one, and refuses any other configuration with
  `HostChatCreateRoomError.UnsupportedConfig` (`HostChatCreateRoomException` in Kotlin) before it creates anything. It
  passes the icon as text that `chatRoomIconText` makes: a `data:` URL with a Base64 payload for an inline image, the
  CID for a Bulletin image, and empty for no icon or an archive image. The three-argument `createRoom` has a default
  that refuses the room, so a host that implements the four-argument one need not implement it.

  `setRoomMetadata`, `setRoomPreview`, `deleteRoom` and `updateFeed` answer a `ChatRoomChangeOutcome`: `.unsupported` by
  default (`UNSUPPORTED` in Kotlin), which the product receives as `Unsupported`, and `.applied` (`APPLIED`) from a host
  that serves the request. A `HostRejection` that a chat callback other than `listRooms` throws reaches the product with
  the reason that the host wrote.

- fb0d492: The test host serves the Chat Extension v2 callbacks: `createMockHost` keeps what a product declares for each
  room (the configuration of `createRoom`, the metadata, the preview and the feed updates), readable through
  `chatRoomDeclarations(roomId)` as on the Rust `MockPlatform`. Each feed update is a `ChatFeedRecord`: the update, and
  whether the host had to store it. The test host answers `"Applied"` to each metadata change, preview, delete and feed
  update.

  A `createRoom` that changes `productSource` drops the messages, the feed updates and the preview of the room. A delete
  removes the room from the room list, with its messages and its declarations.

  `createMockClient` takes an `executionKind`, `"App"` by default, so a unit test can open its product as the `"Worker"`
  that the core serves Chat to.

  A `testStack` takes `hopNodes`, the HOP node URLs that chat media may name, as a descriptor's `hop` service writes
  them. A test stack without them lists none, and the core refuses every HOP media item on it, as on a stack whose
  descriptor lists no `hop` service.

- 50a68d7: A host refuses a room configuration that it cannot keep with the new `UnsupportedConfig` error of
  `createRoom`, before it creates anything.
- 201c64f: `confirmationAskingProduct(review)` names the product a confirmation asks for, so native hosts title every
  prompt by the same rule: the product that called when the review names one, otherwise the product whose account signs.
  It returns nothing only for a relayed signature with the wallet's identity account.
- aacb5ed: A funding provider the host lists in its funding configuration gets every `RemotePermission` without a
  prompt, as a privileged product does, for as long as it is listed. `hasTrustedRemotePermissions` answers `true` for
  it. Consent between products, the `Context` manifest scope and every other first-party rule stay with the privileged
  products.
- 3f194ce: Add the `honour` service. `vote` and `clear` cast or clear the user's Honour vote on a subject with the
  personhood key after the host shows a sheet, and `statusSubscribe` follows the product's latest vote or clear on that
  subject until it is finalized or fails. `InBlock` carries the block's hash and number, so a product can read the
  subject's score at that block.

  A subject is a dotNS name (`{ tag: "DotNs", value: asProductId("chess.dot") }`), a tag shared by every product
  (`{ tag: "Tag", value: "rust" }`), or something that belongs to a dotNS name, a product's or a person's
  (`{ tag: "Item", value: { scope: asProductId("market.dot"), id: "item-8f3a" } }`). The host reads a dotNS name under
  the stack's TLD, so on a `paseo` stack `chess.dot` votes on `chess.paseo`. Its id on chain is the `blake2_256` of
  `"honour/subject/dotns:" ++ name`, `"honour/subject/tag:" ++ tag` or `"honour/subject/item:" ++ scope ++ "/" ++ id`,
  with each name as the host reads it. A tag is 1 to 128 bytes of `a-z`, `0-9`, `-` and `_`; an item id is 1 to 128
  bytes of `a-z`, `0-9`, `-`, `.`, `_` and `/`; a name under a TLD the stack does not serve and any other subject fail
  with `InvalidSubject`.

  `truapi-host` always prompts for an Honour sheet, also under `--auto-accept`, `/approval automatic` and `dev`, and
  declines it without a terminal.

- e3a42bf: A marker a host raises names which host it came from. `HOST_ORIGIN` declares that set once, as the platform,
  the build of the app, its version and the system under it, and a marker names the group rather than restating the
  fields. A host sends those of them it holds, so a field it has no equivalent of is absent rather than empty.

  The table names its first host signals, as a pair rather than one entry, because severity belongs to the marker. A
  product notification that did not reach the system and the store together is
  `truapi.product_notification.not_scheduled` at error, carrying the product, which step failed, what the system named
  the failure, and the notification id. A product asking for one while the host's own store is full is
  `truapi.product_notification.limit_reached` at warn, carrying which product was refused and how many the store held.
  The cap counts every product's bookings together, so the product named is the one turned away rather than the one that
  filled it. A refusal is the host working rather than failing, which is why it sits a level below.

  Every key either names is text or a count and none is a label, since a label is a standing claim the core wrote the
  value in its own source and these arrive from a host. The bound and the escaping each host string passes through is
  what stands in for that.

- 1c22112: `HOST_ORIGIN` names which run of the app a signal came from. A host that holds a launch id sends it as
  `host.launch_id`, so a marker a host raises can be read beside the other signals from that run rather than on its own.

  The two hosts hold different sets. `host.app_flavor` is one Android holds and iOS has none of, and `host.launch_id` is
  one iOS holds and Android has none of, so each sends what it has and a field without an equivalent is absent rather
  than empty.

- 3542ca1: `system.navigateTo` accepts `polkadotapp://settings/notifications` and opens the notification settings the
  operating system keeps for the host application on iOS and Android. The link needs no `OpenUrl` grant, and
  `app-settings:` is rejected.

  `parse_navigate` classifies the link as the new `NavigateDecision::NotificationSettings`, so a host that matches
  `NavigateDecision` exhaustively needs an arm for it. The core hands the link to the host through `navigateTo` and
  exports it as `notification_settings_url()`. A host that does not compare against it receives a `polkadotapp:` link no
  grant was asked for.

- b0df8ad: The table names the payment signals a host raises, so a payment problem reaches Sentry as a marker with
  declared fields rather than as a log line a host wrote for itself.

  A payment that ended in a failed status is `truapi.product_payment.failed` at warn, carrying the product and which of
  the host's own failure constants it stopped on. A payment or a top up that could not be started for a reason the host
  has no case for is `truapi.product_payment.request_failed` at error, carrying the product, which of the two was asked
  for, and what the host named the failure. A stream a product reads payment state from is
  `truapi.product_payment.stream_failed` at warn, carrying which stream it was, what the host named the failure, and the
  product where the stream was scoped to one.

  Every key either names is text or a count, since a label is a standing claim the core wrote the value in its own
  source and these arrive from a host. An amount, a destination and a provider's own words are named by none of them, so
  what leaves is the condition rather than the payment.

- 1f14764: Rust hosts can install a `PocketFaceStore` with `HostRuntime::set_pocket_face_store` to save the latest front
  and back of a Pocket card for offline display. Native hosts use their existing Pocket database.
- d3af6a9: People's `NetworkSuffix` should be the same as the `tld` in the stack's descriptor. When a signing host reads
  a different suffix during its allowance work, `StackStatus.mismatches` now lists it as `networkSuffix`. It's only a
  report: the core keeps using People. A pairing host doesn't read the suffix, so it never lists one.
- a4f1668: A refresh can't change a stack's TLD, because accounts derive under it. A fetched copy on another TLD than
  the bundled descriptor is refused: `lastRefresh` is `refused` and `restartRequired` stays unset. A stored copy on
  another TLD is ignored, and the next copy the core takes replaces it.
- a01fc2e: A signing host finishes an allowance registration it has submitted even when the product's
  `resource_allocation.request` is withdrawn while the chain's answer is in flight. It records every registration that
  reaches the chain as owed to the product in the `UndeliveredGrants` core storage slot, and clears the record only when
  a request that was granted the resource ends with its answer on the way to the product. The product's next request for
  a resource it is owed is answered from that registration, so a withdrawn or failed request costs the person one slot
  rather than one per retry. A withdrawal seen before the registration is submitted spends nothing. Hosts back
  `UndeliveredGrants` with the same store as `AuthSession`, shared the same way: a host that routes core storage slots
  by key routes it with `AuthSession`.

### Patch Changes

- 7136491: When a product asks to use another product's accounts, the host prompts the user. The host settings API now
  reads and writes the decision that prompt stores, so a decision made at the prompt shows in settings, and a change in
  settings applies to the prompt and to the publisher's manifest grant.

  A refusal stored under the old per-executable key still reads as `Denied`. Changing the decision in settings or
  answering the prompt deletes it.

- aa0f204: Native signing hosts register a durable PGAS claim domain with the durable engine, for NFT transfers to
  depend on. Nothing registers claims yet, and `SmartContractAllowance` requests claim PGAS as before.
- dafce26: An inbound funding session whose cancel offer the user accepted ends only as `Failed { Refunded }`; the core
  refuses any other `Failed` reason from the provider with `InvalidDetail`.
- 8f3a287: `keep_material` on native hosts fails with `NativeKeepMaterialError`: a refusal carries its `MaterialFailure`
  reason as a value, and a database failure carries its message.
- 8f3a287: Native hosts can keep a material's text on the device with `keep_material`, so a material draws without
  Bulletin. The text must be kept before anything resolves the material.
- b9960fa: NFT purses keep moving items after their fee-less moves run out. Native signing hosts count the fee-less
  moves each held NFT has used. A `transferItem` or `rebalancePurse` move of an NFT with none left is paid, and so is a
  `refund` that would leave the NFT with none at the cheque key, so the sender can still revoke the cheque for free. To
  pay, the host claims PGAS into the item's key without asking, which spends one slot of the user's daily PGAS budget,
  and moves the NFT with `Scarcity::transfer_by_holder`. The runtime takes the fee from that PGAS.

  `createCheque` answers the new `NftPurseCreateChequeError::ItemsMovesExhausted`, naming every item with no fee-less
  move left, so the product rebalances those items first. Products built against the previous error enum cannot decode
  the new variant. Until the host has read an item's moves from the chain, `createCheque`, `transferItem`,
  `rebalancePurse` and `refund` answer `ItemUnavailable` for it, and the product calls again.

- 9522e5a: Native hosts keep running when a Pocket card render ends right after drawing a face. The task that keeps the
  card's newest face writes that face and ends with the render.
- 56dedd4: A statement a product submits is shown ahead of the Statement Store to that product's subscriptions only, and
  only until the statement expires. Another product subscribed to the same topic sees it once a store serves it.
- Updated dependencies [4030421]
- Updated dependencies [bf996ae]
- Updated dependencies [938a510]
- Updated dependencies [b8e4140]
- Updated dependencies [fd4a3ec]
- Updated dependencies [50a68d7]
- Updated dependencies [fb0d492]
- Updated dependencies [50a68d7]
- Updated dependencies [04e6b9d]
- Updated dependencies [6794496]
- Updated dependencies [280b783]
- Updated dependencies [2803bf7]
- Updated dependencies [daf0ca4]
- Updated dependencies [e6569f1]
- Updated dependencies [72552b8]
- Updated dependencies [e1f9b1c]
- Updated dependencies [726f558]
- Updated dependencies [d87f170]
- Updated dependencies [1f2d72c]
- Updated dependencies [deca931]
- Updated dependencies [37487a9]
- Updated dependencies [3f194ce]
- Updated dependencies [e3a42bf]
- Updated dependencies [1c22112]
- Updated dependencies [5f3efd5]
- Updated dependencies [1365330]
- Updated dependencies [d412830]
- Updated dependencies [9aba445]
- Updated dependencies [be62b31]
- Updated dependencies [b9960fa]
- Updated dependencies [3542ca1]
- Updated dependencies [c96bc69]
- Updated dependencies [e6c1084]
- Updated dependencies [b0df8ad]
- Updated dependencies [1440fc6]
- Updated dependencies [64375e4]
- Updated dependencies [b273b20]
- Updated dependencies [d52906a]
- Updated dependencies [9686b7f]
- Updated dependencies [b209bb6]
- Updated dependencies [8cfbcdb]
- Updated dependencies [9c864af]
- Updated dependencies [9f435b1]
- Updated dependencies [d3af6a9]
- Updated dependencies [a01fc2e]
- Updated dependencies [0e5e2c4]
  - @parity/truapi@0.34.0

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
