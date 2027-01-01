# @parity/truapi

## 0.36.0

### Minor Changes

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

## 0.35.0

### Major Changes

- d475142: Ring-VRF membership proofs find the member's ring through `Members.Members` and read it at the best head. A
  suspended member is refused as soon as the pallet marks the suspension, for the statement allowance, Bulletin storage,
  allowance renewal, PGAS claims, Honour votes and product key proofs alike. A member whose ring root does not include
  their key yet gets an error that PGAS claims retry, instead of being treated as having no personhood.

  The `truapi-host` CLI's `alloc-check` and `pgas-check` no longer take `--lookback`, and no longer print
  `current_ring_index`. `register-name` proves with the People ring's exponent.

- 0d76980: A deposit that loses to the sender's revoke ends as `Incomplete`, with the emptied keys in `failed`, within
  about 30 seconds of the revoke landing, before its one-hour limit. A cheque carries, with each item's secret, the
  instance and revision its NFT had at the cheque key. Cheques are version 1, and a host refuses a cheque of another
  version as corrupted, so a cheque made by a host on one side of this change cannot be deposited by a host on the
  other.
- d1828ce: At protocol v0.3, each failed item of an NFT purse operation's `Incomplete` status carries why it failed:
  `MovedByOtherParty`, `TimedOut`, `Unfunded`, `MovesExhausted` or `Other`. A product reads `MovedByOtherParty` to learn
  that the other side of a cheque took the item, without waiting for a timeout. `Incomplete.failed` holds
  `{ key, reason }` items in the v0.3 types, so code that reads it as keys has to change. A v0.1 or v0.2 product still
  receives the keys alone.
- 320d14e: `statementStore.submit` version 2 answers with how far the statement got: `Stored` when a Statement Store
  node accepted it, `Broadcast` when a host on the light client handed it to the network and no store confirmed holding
  it. A store can still drop a broadcast statement, for instance when the signer's account is full, and the product is
  not told. A version 1 caller still gets an empty success. A product built against this version needs a host that
  serves version 2 of `statementStore.submit`. Hosts from 0.27 refuse it with `UnsupportedVersion`, which products see
  as `Unsupported`, and earlier ones answer with `MalformedFrame`. A web host on the light client updates
  `@parity/truapi-host` and `@parity/truapi-provider` together: with an older provider, a statement that was only
  broadcast is reported as `Stored`.

### Minor Changes

- 6c5b582: A host build config can carry an optional `chainIds`, which maps a chain's role in the descriptor to the id
  the build's apps keep that chain under, such as `release-people`. Parity's configs in `stacks/` list the relay, Asset
  Hub, People and Bulletin. The core refuses a config whose `chainIds` gives two roles the same id, since the apps would
  then keep two chains under one id. `truapi-host stack verify --config` also refuses a config whose `chainIds` names a
  role the stack has no chain for, since that chain would lose the id its data is kept under.
- 8aa9084: Native apps can ship a file with what their stack's chains say of themselves, so a new install knows each
  chain's native token and the payment asset before the core has read the chains. Pass the file to
  `StackServices.chainFacts` as `bundled`. What the core has read comes before what the file says.

  The file also gives each chain's `addressPrefix`. The core doesn't read that one, so it is `nil` without the file.
  When the core's database does not open, everything comes from the file, and the call throws if there is no file for
  this stack and its payment asset. A file that is not in the expected format also makes the call throw.

  `truapi-host stack chain-facts --config <build config> --out <file>` writes the file, and leaves it as it was when a
  chain cannot be read.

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

- f6cacba: Native hosts get each stack chain's native token. Once per launch, the core reads `tokenSymbol` and
  `tokenDecimals` from the spec of each of the stack's chains and keeps them in its database.
  `StackServices.chainFacts(databaseDirectory:bundled:)` gives them as each chain's `nativeToken`, which is `nil` for a
  chain whose spec names no token. When a token the core keeps changes, the stack callbacks get `chainFactsChanged()`. A
  token read under one generation of a stack is not used for the next, so after a new generation a chain has the one the
  build ships, if any, until the core reads it again. A build config's `paymentAssetIds` may not give a chain `assetId`
  0, since the apps keep the native token there.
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

- 4b25213: The SDK finds the host's frame channel as `__HOST_API_TRANSPORT__` on the global object, so `getClientSync()`
  builds a client where there is no `window`, such as a worker script. A page's `window` is its global object, so
  nothing changes in a web view. The global is declared as `var __HOST_API_TRANSPORT__`. A test that fakes `window` as a
  separate object has to define the transport on the global object.

### Patch Changes

- 5b985bf: truapi-host ships refreshed stack descriptors for previewnet (sequence 1797944616).
- 6e91fa2: truapi-host ships refreshed stack descriptors for previewnet (sequence 1798418809).
- 5f04002: truapi-host ships refreshed stack descriptors for paseo-next-v2 (sequence 1797929874).
- 855f4fc: truapi-host ships refreshed stack descriptors for previewnet (sequence 1797401126) and polkadot (sequence
  1796737835).
- 07bbc56: A `revokeCheque` that loses to the recipient's deposit ends as `Incomplete`, with the emptied keys in
  `failed`, about one block after the deposit lands. It used to take 30 minutes. When the revoke's own move was already
  submitted, the revoke ends once the deposit is finalized. A deposit whose move was already built and that a revoke
  beat ends the same way, instead of after an hour. A reorg can drop a deposit seen in a best block. The revoke then
  reports the key failed while its NFT is back at it, and revoking again moves it.
- ec6d88d: `truapi-host register-name` proves People-ring membership in the context the `DotnsGateway` pallet verifies:
  the personhood product's context at index 3, `blake2b256("product/peopl." ‖ network suffix ‖ "/" ‖ index_bytes(3))`,
  with the suffix read from Asset Hub's `NetworkSuffix` storage.
- 3d6b002: NFT cheque deposits and revokes reach the chain again on Paseo Asset Hub Next. From spec 3006000, that
  runtime stores where each instance is held as a `Location`. The host read each `Scarcity::Instances` value as an
  account and failed to decode it, so it held back every waiting NFT transfer, including `transferItem`. The host now
  reads an instance from the purse key or the contract that holds it. A deposit or revoke whose NFT a contract took ends
  as `Incomplete`, like one whose NFT another key took.
- 1c9d327: truapi-host picks one endpoint at random from each chain's `rpc` list in the stack and connects to the chain
  over RPC through it, so the runs on a stack spread over a chain's endpoints. Once a command starts, its pick holds for
  the whole run, even when that endpoint fails. truapi-host logs the endpoint changes in a refreshed descriptor only
  when it drops a picked endpoint, and the log names that endpoint and asks for a restart.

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

- b9960fa: NFT purses keep moving items after their fee-less moves run out. Native signing hosts count the fee-less
  moves each held NFT has used. A `transferItem` or `rebalancePurse` move of an NFT with none left is paid, and so is a
  `refund` that would leave the NFT with none at the cheque key, so the sender can still revoke the cheque for free. To
  pay, the host claims PGAS into the item's key without asking, which spends one slot of the user's daily PGAS budget,
  and moves the NFT with `Scarcity::transfer_by_holder`. The runtime takes the fee from that PGAS.

  `createCheque` answers the new `NftPurseCreateChequeError::ItemsMovesExhausted`, naming every item with no fee-less
  move left, so the product rebalances those items first. Products built against the previous error enum cannot decode
  the new variant. Until the host has read an item's moves from the chain, `createCheque`, `transferItem`,
  `rebalancePurse` and `refund` answer `ItemUnavailable` for it, and the product calls again.

- 64375e4: Native hosts and the `truapi-host` CLI publish `window.__HOST_API_TRANSPORT__` and no
  `window.__HOST_API_PORT__`, so products need `@parity/truapi` 0.32 or later.

  Outside an iframe, the SDK connects only over an injected transport. A host that injects only `__HOST_API_PORT__` does
  not connect products built with this release: `isCorrectEnvironment` is false there and `getClientSync` returns
  `null`. The SDK's `Window` interface declares no `__HOST_WEBVIEW_MARK__`.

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

- 50a68d7: A host refuses a room configuration that it cannot keep with the new `UnsupportedConfig` error of
  `createRoom`, before it creates anything.
- 04e6b9d: A `truapi-host` pairing host now keeps each user's state in a directory named by the account's root public
  key, `<account>_pairing_host`. Earlier releases named it by the username. The core looks a session's usernames up on
  every activation, so after a stack wipe an account's username can change or go to another account. A user keeps their
  permissions and product data under a new username, and another account that gets the username starts from its own
  directory. On the first start after the update, the pairing host takes only the session and the pairing state from the
  old directory named by username, so the user stays signed in, but products start without their permissions,
  auto-signing keys and stored data.
- 2803bf7: `truapi.signing.createAndSubmitTransaction` takes a SCALE-encoded call for one of the caller's accounts. The
  host decodes it against the chain's metadata and asks the user to confirm it, unless the account is the caller's own.
  The host does not register, sign, broadcast or retry the call yet. An approved call answers `Ok`, and nothing reaches
  the chain. Only native signing hosts serve the call, and the browser and pairing hosts answer `Unsupported`.

  `confirmUserAction` receives a new review, `Content`, whose contents the core renders in full. It names the asking
  product with the name and icon its manifest gives it, the account that signs, the call's pallet and call name, and the
  whole call as text. A host shows these as given and answers approved or rejected. Hosts that match on the review's tag
  must handle `Content`.

- daf0ca4: A host names a marker rather than spelling its target. The table declares a name per entry beside the
  constant, and `export_host_event` takes that name, so a misspelling is a compile error in Swift and Kotlin rather than
  a report that never arrives.

  The names reach a host as `CoreMarker`, carrying the prose the table holds. A host cannot ask about a target the table
  does not list, because no name stands for one.

- 726f558: `truapi.signing.createAndSubmitTransaction` registers a call the user confirmed as one of the product's
  durable transactions. The host builds, signs and broadcasts every attempt, retries the failures the retry rules name,
  and tracks the call across restarts. `truapi.signing.submitTransaction` hands over a mortal transaction the product
  signed, which the host tracks and never retries. `queryGroup`, `observeGroup` and `listGroups` read the caller's
  groups. Only native signing hosts serve the five calls, on Asset Hub and People. The browser and pairing hosts answer
  `Unsupported`.
- 1f2d72c: The core answers what a host may report. `export_host_event(marker, attributes)` answers from the same table
  that governs the core's own events and hands back the record to send, or nothing where the table keeps that marker on
  the device. The severity it carries is the table's rather than the caller's, so one signal lands at one level on every
  host instead of at whichever level each host picked.

  An attribute the table does not declare for that marker is dropped and the signal is kept, which is how the core's own
  builder treats one. A key the table declares as a label is always dropped, because a label is written in the core's
  own source and everything crossing this boundary was handed to the core. Text is escaped and bounded the way the core
  bounds any string a host hands it, so a newline or a bidirectional override cannot reach what the host sends, and the
  record is capped exactly as a core event is.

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

- 9686b7f: `truapi-host stack verify --config <file>` checks a host build config, the JSON file that selects the stack a
  build runs and sets the build's policy on reserved values, together with the descriptor copy the config names,
  `<name>.json` in the same directory. It reads no network. It fails when the config is malformed, when the core would
  refuse the copy with that config, when the config allows reserved values for a stack that names none, and when the
  copy is past `expiresAt`. A team that ships a host build with its own config, such as PCF, can check it before the
  build. `truapi-host stack bundle` also writes an unsigned stack's copy, for a build whose config does not allow
  reserved values.
- b209bb6: Each stack now has its own state directory under `<base-path>/v2`, so a fork no longer starts with its
  source's user, pairings and product data. The built-in networks keep their existing directories. `network-check`
  prints the directory's name as `state_directory`.

  The CLI runs its stack through the core, as the apps do. A built-in network starts from the copy this release ships,
  or from a newer one kept in its state directory. If that copy was never fetched, or was last fetched over an hour ago,
  a command fetches the published descriptor first and waits up to 3 seconds for it. The first command run with a
  `--stack` link or URL fetches that descriptor and keeps it in the state directory too. When an endpoint or light spec
  fails the checks, the CLI fetches the descriptor again before it fails. A host that keeps running warns when a newer
  descriptor moves an RPC URL, the `dub` service or `dotns.popController`, since it picks those up only on restart.
  Commands without `--base-path`, such as `network-check` and `attest`, read `TRUAPI_HOST_BASE_PATH` too, so they keep
  the stack's copy in the same place as the hosts. Like the apps, the signing host now runs NFT backup recovery, because
  the stack it runs names the descriptor's `accountDataStore` contract.

  Breaking: a `--stack` that isn't a built-in network starts empty after the update, with a new signer and no pairings.
  The default session's accounts are also kept per stack, so a host still on the default session gets a new auto
  account, and an `--account` name from before the update fails. Start with `--session <username>` instead. The update
  doesn't delete old data, and `/session --mnemonic` imports an old signer.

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

### Patch Changes

- 4030421: `truapi-host alloc-check --submit` prints `REGISTERED` only once an allowance that is not depleted is
  readable at the People node's best block, the state the node checks a statement against, and adds `best=<hash>` to
  that line. A statement published after `REGISTERED` is no longer rejected with `noAllowance` while the registration's
  block is on a fork the node has not made best. When no best block has such an allowance within 60 seconds the command
  fails.
- bf996ae: truapi-provider and truapi-host ship refreshed light-client chain specs.
- 938a510: truapi-host ships refreshed stack descriptors for paseo-next-v2 (sequence 1794930301), previewnet (sequence
  1795640486). truapi-provider and truapi-host ship refreshed light-client chain specs.
- b8e4140: truapi-host ships refreshed stack descriptors for previewnet (sequence 1795727266). truapi-provider and
  truapi-host ship refreshed light-client chain specs.
- fd4a3ec: truapi-host ships refreshed stack descriptors for previewnet (sequence 1796086160).
- 6794496: `truapi-host` kept the auth session, device identity and signing keys in files that any user on the machine
  could read. On Unix, its state files are now written `0600` and the directories it creates are `0700`.

  An existing install isn't changed in place: `device-storage.json` and existing directories keep their permissions. Run
  `chmod -R go-rwx ~/.local/state/truapi-host` to fix them.

- 280b783: The `truapi-host signing-host` shell has a `/search <prefix>` command. It lists the usernames the network's
  identity backend holds under the prefix, at most 50, with what Asset Hub records for each: the `DotnsGateway` pallet's
  `LiteLabelOwner` and `AccountNames` entries, and the username the dotNS contracts resolve for the account. A name the
  backend assigned but the chain never recorded shows `none` in the chain columns.
- e1f9b1c: On a dotNS deployment that declares release 2.0.1 or later, username lookups show a name only when the
  account owns its node in the dotNS registry, so a name governance revoked and issued again to another account no
  longer appears on the previous holder. `truapi-host register-name` and lite-name attestation treat a name under a live
  whitelist grant as unavailable, since the 2.0.1 gateway refuses to issue or reserve it. Deployments on earlier
  releases behave as before.
- 1365330: An io error's kind goes out as a label rather than as text. The kind is a closed set, so each one is named in
  the core's own source and the value a marker carries is written there rather than taken from the error. A kind the
  standard library adds later arrives as `unnamed`, which stays apart from the `Other` the standard library itself
  defines, so the two are distinguishable in a query.

  The names are snake case, as every other label in the table is, so a socket reset reads as `connection_reset` rather
  than `ConnectionReset`.

  Of the keys a marker the core raises declares, one is text, a chain identifier the core derived. Everything else such
  a marker carries is a count, a flag, or a label from a fixed set.

- be62b31: A materials resolution joins the fetches it needs before it sends its first update. An app that replaces a
  resolution as soon as it sees that update keeps the fetch the old one started instead of fetching the material a
  second time.
- 1440fc6: A product transaction the host cannot build yet, because no wallet is signed in or the signing host is gone,
  is answered as waiting. The durable engine no longer logs a warning for it on every round.
- b273b20: A native product execution renders on the newest product connection that is still open. `render` answers
  `NotConnected`, which hosts already wait out, when every connection of the execution has ended, and `Closed` only for
  a closed execution. A connection that ends closes only its own Chat and Renderer action and failure subscriptions, so
  taps keep reaching a connection of the same execution that is still open.
- d52906a: No runtime behaviour changes. Rust sources use the standard library idioms stabilized between 1.64 and 1.98:
  `core::future` instead of the `futures` equivalents, `array_windows`, `LazyLock`, `let ... else`,
  `is_some_and`/`is_none_or`, `Duration::from_mins`/`from_hours`, `Waker::noop`, `std::assert_matches!`, and the
  standard file-lock methods in place of `fs2`.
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

- d3af6a9: People's `NetworkSuffix` should be the same as the `tld` in the stack's descriptor. When a signing host reads
  a different suffix during its allowance work, `StackStatus.mismatches` now lists it as `networkSuffix`. It's only a
  report: the core keeps using People. A pairing host doesn't read the suffix, so it never lists one.
- a01fc2e: A signing host finishes an allowance registration it has submitted even when the product's
  `resource_allocation.request` is withdrawn while the chain's answer is in flight. It records every registration that
  reaches the chain as owed to the product in the `UndeliveredGrants` core storage slot, and clears the record only when
  a request that was granted the resource ends with its answer on the way to the product. The product's next request for
  a resource it is owed is answered from that registration, so a withdrawn or failed request costs the person one slot
  rather than one per retry. A withdrawal seen before the registration is submitted spends nothing. Hosts back
  `UndeliveredGrants` with the same store as `AuthSession`, shared the same way: a host that routes core storage slots
  by key routes it with `AuthSession`.
- 0e5e2c4: When reconnecting to a suspended host, the native WebView container gives one WebSocket up to two minutes to
  open. Calls can time out sooner. If the upgrade stalls, the container closes the socket so the worker can reconnect.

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

- 4ad5f6a: Native hosts run only published and dev-server products. `bundled_products` and `BundleEntry` are gone,
  `ProductSource` has no `Bundled` case, and `product_source` takes no `bundle`. Archive serving stays, without a
  callback: `archive_files` returns the `ArchiveFile`s that may answer a request, in order, and the host serves the
  first it has; `BundleReader` is gone with no replacement. MIME types come from `mime_guess`, so `mjs` is
  `application/javascript`, `map` `text/plain`, `xml` `text/xml`, `woff` `application/font-woff` and `otf`
  `application/font-sfnt`. On the Rust runtime, `FundingProviderEntry` carries only `product_id` and `worker_manifest`;
  `FundingProviderOrigin` and `FundingProviderApp` are gone, and whether a provider has an App is always read from
  dotNS.
- fef6583: The generated SDK drops historical payload types and SCALE codecs that none of its methods use. This removes
  exports such as `V01HostChatPostMessageRequest` and `V01ChatRoomFooter`. If you import one of these for a product
  call, use the request or result type of the generated method. Methods that still use V1 and subscriptions that receive
  older host frames keep their codecs.

### Minor Changes

- 3b2e486: Funding sessions emit telemetry facts as core events under exported `truapi.funding.*` markers: the overlay
  opening and closing, quotes settling, the provider chosen and taking the session, milestones, warning states, the
  ending, cancels and provider screens. Each carries typed attributes, a random per-session `funding.ref` and closed
  values only: labels, conditions and counts, amounts and fees as buckets, a country as its region, never an intent, id,
  address, exact amount, provider text or URL. An ending that is a fault goes out as `truapi.funding.ended_unexpectedly`
  at error. Funding's warnings no longer name the session's intent or a quote id.
- 3080698: `cancel_funding` now cancels a funding session in any state, so a host needs no other call to stop one. While
  the session's overlay is up, the core stops starting it on its best quote, drops its `present_funding` call (the host
  takes the overlay down) and drops the session, answering `Cancelled`; when the user already chose a provider there,
  the session runs as started and the provider is asked to stop (`Requested`). Started sessions are cancelled as before,
  and an ended or unknown session answers `Refused`.

  `CancelOutcome::Ended` is renamed `Cancelled` (`.cancelled` in Swift, `CANCELLED` in Kotlin), and the `result` tag on
  `truapi.funding.cancel_requested` reads `cancelled` instead of `ended`. Hosts matching on the old case have to rename
  it.

- 83afd9e: `notifications.sendPushNotification` takes an optional `title`, shown in place of the product id. Only a
  trusted product may set one. The core trims whitespace and zero width characters from the title, drops one that is
  then empty and the title any other product sends, and the call still succeeds. The client sends a request without a
  title as v0.1, so hosts that predate v0.2 keep serving it; a titled request needs a host that serves v0.2. A domain
  error comes back tagged `V2` whichever version was sent.

  Hosts receive the title as `HostPushNotificationRequest.title`, which is absent unless the core let it through. The
  app hosts show the product id when it is absent. The mock host records it as `NotificationLogEntry.title`, and the CLI
  prints it above the notification text.

- 9f83c66: Adds `ringCollectionId(name)`, which encodes a ring collection name such as
  `"pop:polkadot.network/people-lite"` as the 32-byte `CollectionId` junction of a `RingLocation`, padded with spaces
  the way the People chain stores it.

### Patch Changes

- cc9c407: truapi-host ships refreshed stack descriptors for polkadot (sequence 1794915853), previewnet (sequence
  1795128637). truapi-provider and truapi-host ship refreshed light-client chain specs.
- c9bd7c0: truapi-provider and truapi-host ship refreshed light-client chain specs.
- 090d276: truapi-provider and truapi-host ship refreshed light-client chain specs.
- b59c82d: `truapi-host --chain-backend light-client` runs every built-in network, including `pcf-devnet`, and any
  `--stack`. It takes the light specs the stack's descriptor names and checks them against the descriptor. The binary
  ships the specs of the built-in networks, so they start without the spec servers; other specs are fetched once and
  kept under the state directory. A stack whose descriptor names no `lightSpec` for the relay, People, Asset Hub or
  Bulletin is refused at start, and so is one whose relay spec cannot be fetched.
  `truapi-host stack bundle --light-specs <file>` writes the light specs a descriptor names, checked against it.
- db2a45b: `truapi-host --chain-backend light-client` rejects a stack whose relay restarted from genesis after the
  bundled chain specs, as it already did for People, Asset Hub and Bulletin.
- 9522d1b: The mock host reports a chain as supported only when it serves it: `onlyServedChains` (Rust
  `MockConfig::only_served_chains`) defaults to `true`, so `featureSupported` answers from `servedChains`. The test
  fixture fills `servedChains` from `networks` and `chain`, and otherwise from the chains in `runtimeConfig.testStack`.
  An explicit `mock.servedChains` replaces that list. A suite that proxies a chain through `mock.chainProxies` without
  declaring it lists its genesis in `mock.servedChains`, and `onlyServedChains: false` reports every chain as supported.
- 2d5fa6f: A contact handle from `contacts.pick` is scoped to the calling product: the same contact has a different
  handle in every product, and the same one on every host of the user. A handle from another product, or one picked
  before this release, does not resolve. `HostContactLookup.handle_key` is per session and product, so a host that keeps
  handle hashes keeps them per key.
- 8f2509f: The `trinity-stack` crate's `Descriptor::contract_address` returns the address of a contract the descriptor
  names in `contracts`. The core's `Stack` exposes the `AccountDataStore` contract, where each seed registers its
  installations, as `account_data_store`, or `None` when the stack names none.
  `truapi-host stack bundle --skip-same-projection` counts `contracts` as read, so a published copy that changes only
  them is still written.

## 0.32.0

### Major Changes

- f73c18e: The game product, Jollity (`dim2` on every network), reads the dotNS usernames of the unblocked chat contacts
  of the user with `contacts.usernames({})`, which answers `{ usernames }` without a prompt. Any other product, and a
  host that lists no usernames, gets `Unsupported`. While nobody is signed in, Jollity gets a domain error with the
  reason `No active session`.

  A JS host serving contacts passes `contactUsernames` beside `contacts` and `pickContact`. The `contacts` host
  callbacks now require `contactUsernames`, so a TypeScript host that serves contacts fails to compile until it adds it,
  and one that cannot list usernames returns `{ tag: "Unsupported" }`. Native hosts get `contactUsernames` on
  `ContactsHostBridge` with a default that answers `Unsupported`.

- 5710f49: Three envelope codecs take the name of the payload they carry: `VersionedHostCreateTransactionRequest` is now
  `VersionedProductAccountTxPayload`, `VersionedHostCreateTransactionWithLegacyAccountRequest` is
  `VersionedLegacyAccountTxPayload`, and `VersionedRemotePreimageSubmitError` is `VersionedPreimageSubmitError`. Code
  that names one of these types, such as the error of `preimage.submit`, uses the new name. The bytes on the wire are
  unchanged. `TRUAPI_WIRE_SCHEMA_HASH` changes with the names, so a debugger built before this release does not decode
  frames from a host built after it.
- ed0b17b: A funding provider's screen opens only when the host opens it, never on the worker's own call.

  Breaking for native hosts:
  - `NativeFundingCallbacks` gains `provider_frame_requested(provider_id, intent)`. The core holds the provider's
    `presentFrame` until the host calls `open_provider_frame(intent)`: at once while the user looks at the session,
    otherwise once the user taps a notice. `present_provider_frame` is called only after that.
  - `funding_frame_waiting(intent)` tells whether a screen still waits, so a host can show the notice again after
    redrawing.

- 12386cf: A product inside a native host encodes its own frames. The host's container injects
  `window.__HOST_API_TRANSPORT__`, a frame channel over the host's connection, and the SDK builds its own client over
  it. A product therefore speaks the protocol version it was built against, whatever version of `@parity/truapi` the
  host was built with.
  - `@parity/truapi/sandbox` exports the `HostTransport` interface a host implements. The SDK only knows the interface.
  - The SDK does not read `window.__HOST_API_CLIENT__`, and hosts do not publish it. SDKs from 0.19.0 that looked for it
    use `window.__HOST_API_PORT__` instead, which also carries frames they encode themselves.
  - `window.__HOST_API_PORT__` survives a replaced host connection. A frame sent with no connection waits for the next
    one. A call or subscription the lost connection carried ends with a `HostFailure` error, and a stream the host
    started is stopped. SDKs on the port see no connection status change.
  - `@parity/truapi/internal` exports `createWebSocketProviderFactory`. `createHostConnection` and `HostConnection` are
    not exported: the connection is the host's and lives in the host's container.
  - A call the host lost fails with the `ConnectionResetError` of the product's own SDK, and the client stays usable
    across reconnects. A protocol error frame the SDK cannot decode fails the calls in flight the same way.

- 7774baa: `RendererNode::Materials` replaces `Effect`, which is removed with `EffectProps` and `Rainbow`. A `Materials`
  node names materials by ID with their arguments and holds the content they draw over. Hosts draw it as its children
  for now, and refuse a tree that still carries `Effect`.

  `system.featureSupported` takes a `Materials` question (format version, features). Products ask it before sending
  materials. A host answers yes only when it draws them. A host built before this release cannot read the question and
  answers with an error, which products read as no.

  `renderer.failureSubscribe` reports `Materials` nodes that fell back, on a host that answers yes.

  Native hosts map `RendererNode.materials` and answer `HostFeatureSupportedRequest.materials` in their exhaustive
  switches.

- ed0b17b: Native hosts offer only published funding providers: `set_funding_provider_config` takes the published names
  alone, and `bundled_funding_providers` is gone. Each name carries no TLD (`fundtest-provider`, not
  `fundtest-provider.paseo`): the core reads it on the network it is connected to, so one remote configuration serves
  every network, and a name that names a TLD is skipped. `FundingProviderEntry`, `FundingProviderApp` and
  `FundingProviderOrigin` stay on the Rust runtime, where `set_funding_providers` takes them.

### Minor Changes

- fb833d9: The core hands a host a structured fact as well as a log line. `CoreEvent` builds one from a marker and typed
  attributes and `HostCallbacks::on_core_event` carries it over, so a host gives its reporter attributes it can group
  and filter by instead of prose it can only store. A key is written in the core's own source and a value is a label, a
  count or a condition, each bounded on the way out. One marker table gates both ways out of the core, and `HostBridge`
  defaults the new callback to nothing on iOS and Android.
- 12ff192: `@parity/truapi` exports `ExecutableKind` and its codec. `@parity/truapi-host` re-exports both, so imports
  from either package work.
- fb1ed6d: Adds `ImageSource::Inline`, an image carried in the renderer tree itself, so a product can draw a picture it
  makes at run time. It is PNG, JPEG or WebP and at most 64 KiB, and in JSON its bytes are a `0x` hex string. A host
  built before this release cannot draw a tree that uses it.
- 7443158: With `--execution-kind worker` and `TRUAPI_POCKET_CARDS`, the `truapi-host` signing host answers yes to the
  materials question. It opens a render stream for each card as the product connects, resolves the materials of every
  face the product draws as a phone does, reports each fallback through `Renderer::failureSubscribe`, and records each
  result in `TRUAPI_POCKET_LOG`.
- 95d3229: `truapi-host materials resolve <face.json>` prints what a card face's materials resolve to, with the same
  core a phone uses: each `Materials` node loading, ready with its shaders, or drawn plain and why. `--materials <dir>`
  keeps local material files first, `--metal` builds iOS shaders instead of Android's, and `--out <dir>` writes the
  shaders.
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

### Patch Changes

- b6c9e41: truapi-host ships refreshed stack descriptors for paseo-next-v2 (sequence 1794499750). truapi-provider and
  truapi-host ship refreshed light-client chain specs.
- db367fd: dotNS reads open no chain follow. Manifest, username and public profile lookups read Asset Hub over JSON-RPC
  at its best block, so however many run at once the core's connection keeps its follow for the transaction client.
- ef6c4de: `expandedCard.setFaceShown` is documented as covering the face of the card under the calling Widget rather
  than moving it away: with `shown: false` the face stays drawn and touches over it go to the Widget, and neither state
  moves the face or resizes the Widget. `UserMoving` on `setFaceShown` and `setBackShown` means the user is moving or
  turning the card. The wire format is unchanged.
- be15021: A funding session the core starts on its best quote while the overlay is still up is announced to the host,
  so the host no longer treats it as one the user left unstarted.
- c45e73a: Funding warnings and errors no longer carry the session's intent, so it does not leave the device with
  exported core logs.
- 0fd13a7: A funding provider republished on dotNS is offered as it now publishes on the next launch: after showing its
  cached Worker manifest, the core reads dotNS again instead of honouring the cached copy for up to a day.
- 18ea313: A funding provider whose shipped Worker manifest does not parse, or a bundled one shipped without it, is
  logged and left out; `set_funding_providers` still offers the rest instead of refusing the whole list. Since nothing
  in either call can fail any more, `set_funding_providers` and `set_funding_provider_config` no longer return a
  `Result` (natively `setFundingProviderConfig` no longer throws; an existing `try` or `runCatching` around it still
  compiles). Bundled product archives also serve the usual web media, document and font types (mp4, webm, mp3, ogg, wav,
  pdf, avif, xml, csv, eot, webmanifest) with their MIME type rather than `application/octet-stream`.
- 0be1fba: The core sends at most 512 reads at a time on each chain connection and holds the rest until earlier ones are
  answered, so a burst of core reads waits instead of failing every request on the connection. A chain send the host
  rejects closes the connection, so its callers fail instead of hanging.
- d19447a: A pairing host sends one `ProductSubtreeRequest` to the paired signing host per SSO session and product while
  one is in flight, and every caller waiting for that subtree takes its answer: `account.get_account`, AutoSigning
  allocation, and the host's own subtree lookup. A request made after it settles asks again, so a failed fetch is not
  remembered. A cancelled caller leaves the others waiting, and cancelling the last one withdraws the request from the
  signing host.
- f6dc8f0: `sign_vrf` with another product's account follows the rules of the other signing methods: it needs that
  product's `context` grant, and answers `Rejected` without a prompt otherwise. A first-party product holding the grant
  signs without a prompt.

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

- 939ef4b: The core holds the funding rules and state both native apps share, as facts each host presents its own way.

  Breaking for native hosts:
  - `NativeFundingCallbacks` loses `funding_session_changed`, `funding_in_progress_changed`, `funding_options_changed`,
    `funding_quotes_changed` and `provider_has_app`, and gains `funding_changed(intent, kind)`, after which the host
    reads `funding_session`, `funding_progress`, `funding_options`, `funding_quotes`, `funding_entries`,
    `funding_summary` and `funding_session_open` back.
  - `get_funding_quote(intent, amount)` replaces `get_funding_quote(intent, ask)`: the core builds the ask from the last
    `select_funding_options` and returns `None` while there is nothing to price.
  - `NativePaymentCallbacks::payment_status`, `NativeTopUpCallbacks::top_up_status` and
    `NativeBalanceCallbacks::balance` become `follow_payment`, `follow_top_up` and `follow_balance`; `notify_balance`
    takes no purse.
  - `FundingProviderEntry` gains `root_manifest`, and `has_app` becomes `app: FundingProviderApp`.
  - Native hosts list providers with `set_funding_provider_config` only; `set_funding_providers` stays on the Rust
    runtime.

  The rest:
  - `FundingOptions` carries the routed `rails`, the resolved `asset`, the crypto `tokens` and the `detected_country`,
    and each `FundingCandidate` its `brand`. `FundingQuoteList` carries the `amount` it prices, the shared `refusal`,
    the amount `issue` and whether it is `complete`; `funding_quotes` answers only the current request's list.
  - `FundingProgress` carries `cancel` and `awaits_user_transfer`; `FundingSessionSummary.ended` holds how a session
    ended, its steps and where a pending payout waits. `funding_amount_issue(intent, amount, spendable)` reads the
    session's limits and quotes itself; `funding_status_in_flight` and `funding_network_name` share the rules. A cancel
    that moved no money is left out of `funding_history`.
  - `start_funding_when_quoted` starts on the best quote once every provider answered; `funding_available` says whether
    any provider is offered.
  - The core follows payment, top-up and balance streams: pending after 250 ms, the last 512 final statuses kept, an
    engine that stops early ending the stream with the abandoned status.
  - An App route is checked against the provider's `app` subname on dotNS. A Worker manifest needs an `entrypoint`, an
    `appVersion` and a surface; a brand needs a name, a description and an icon.
  - `product_source`, `bundled_products`, `bundled_funding_providers` and `archive_file` decide where a product is
    served from and which file answers a request; the `funding_page_*` functions hold the provider page rules, and
    `funding_resume_pending` says at launch whether funding should resume.

- be0f333: The identity account is the personhood product's account 0, `//product//peopl.<tld>/index_bytes(0)`
  (RFC-0028), and owns the person's lite and membership usernames. The `uid.<tld>` reserved product is retired. The same
  seed therefore derives a different identity account than before: local activation, pairing attestation, the SSO
  statement key, username lookup and the CLI's `attest`, `register-name` and `identity-check` all use the new account,
  and a name reserved under `uid.<tld>` does not resolve for it. Hosts that derive the main account natively (iOS,
  Android) move with it.

### Minor Changes

- d504e3b: The signing-host CLI resolves public avatar metadata with `/profile` and `/profile <username>`.
  `/profile upload <image>` publishes the active identity's avatar through its Humanity product's TrUAPI allowance and
  preimage calls, with the normal permission and confirmation flow.
- 7679e5f: Adds `ImageSource::Inline`, an image carried in the renderer tree itself, so a product can draw a picture it
  makes at run time. It is PNG, JPEG or WebP and at most 64 KiB, and in JSON its bytes are a `0x` hex string. A host
  built before this release cannot draw a tree that uses it.
- 5ba5669: Adds the back of a Pocket card. `RenderContext` gains `PocketCardBack`, the context a product draws a card's
  back on and receives presses on it under. A product built before this release cannot decode it, so a product declares
  `back` only once it is on this release. `expandedCard.setBackShown` lets the widget under an opened card turn it to
  its back or its front, and a host that cannot turn cards answers `Unsupported`, as every host does in this release.

### Patch Changes

- 9646fa5: truapi-host ships refreshed stack descriptors for previewnet (sequence 1794171056). truapi-provider and
  truapi-host ship refreshed light-client chain specs.
- bc8f528: `truapi-host register-name` reads the label's reservation queue on `DotnsPopController` before signing. It
  stops when another account holds the first active reservation, naming that account. On dotNS 1.1.0 and later, when
  more expired or emptied reservations stand in front of the claim than one gateway call clears, it first clears them
  with `DotnsPopController.expireReservation(label)`, signed by the account. It claims PGAS into the account first when
  the account holds less than one claim's worth, or when the dry-run fails because the account cannot fund the storage
  deposit. Without that, the gateway call reverts and the command ends in an `AccountAlias` timeout.
- 1038b44: dotNS reads for the same thing that overlap share one read and one Asset Hub follow: root and Worker manifest
  lookups of one product, and username lookups of one session, such as a host activating the same session twice in a
  row. A burst of them no longer fills a connection's follow budget. Nothing is kept once a read settles, so a failed
  read is retried by the next caller.
- 95ee87f: The follow budget marker names every follow holding a slot, each with how long it has been open, when it last
  saw an event, how many calls it has taken and when it last took one, and saying `dropped` where its receiver has gone.
  Nothing is cut when the line fits the room the host sink forwards. When it does not, the longest entries share what is
  left and lose the end of their names, marked, while every follow keeps its activity, so the line reaches a host whole
  and still says which follows are stale or gone.
- 0d63024: truapi-provider bundles the `paseo` network: the Paseo relay with Asset Hub Paseo, People Paseo and Bulletin
  Paseo. A host starts any of them on the light client from its genesis hash alone, or registers all four with
  `addNetwork("paseo")`. The statement store runs on People Paseo. The Paseo relay is shared with `paseo-next-v2`, and a
  lookup by the relay's genesis hash still resolves to `paseo-next-v2`; each parachain resolves to its own network.
  truapi-host compiles the catalog in, so it ships the new specs too.
- 52a7335: A paired signing host keeps serving when its connection to the People chain drops. It retries an
  acknowledgement, a pairing answer or a disconnect notice for about 15 seconds. If an acknowledgement still fails, it
  ends the session and answers the request once it reconnects. It retries a response until the People chain takes it,
  because the request has already run. A response the People chain refuses is published again when the request is
  delivered again, without running the request a second time. A light client that finds no peer to take a statement
  counts as an unreachable People chain.

  `truapi-host signing-host exec '/pair <link>'` restarts the responder after a failure and exits only when the paired
  host disconnects. It waits 1 second before the first restart, doubling up to 30 seconds. A session it cannot serve at
  all, such as one without an active local session, ends `/pair` with an error instead of restarting.

## 0.30.0

### Major Changes

- c38ac5b: `truapi-host --network pcf-devnet` runs against PCF's devnet on Paseo, read from the descriptor PCF signs. It
  is a test network like `paseo-next-v2` and `previewnet`, on Polkadot's `dot` TLD.

  `--network polkadot` is removed, and with it the restrictions it carried: every network now allows the account store,
  auto-accept, `dev`, `--product-config` and `attest`. Forks of Polkadot run, with Polkadot's genesis hashes and the
  `dot` TLD. An endpoint with one of Polkadot's genesis hashes is compared with real Polkadot, whose signed descriptor
  the release ships, by block hash at the lower of the two finalized blocks, and the command stops when it serves
  Polkadot itself or when it, or every Polkadot node, does not answer. A `--stack` with the id `polkadot` is refused,
  and a `polkadot-fork` stack runs under its own namespace.

- c38ac5b: `truapi-host` takes every network from a stack descriptor: a built-in one through `--network`, any other
  through `--stack` or `HOST_CLI_STACK`. A fork or a local network is a `--stack` descriptor, for example a local file
  whose `rpc` and `dub` URLs are `ws://` and `http://` on loopback.
  - `HOST_CLI_PEOPLE_WS`, `HOST_CLI_ASSET_HUB_WS`, `HOST_CLI_BULLETIN_WS`, `HOST_CLI_IDENTITY_BACKEND_BASE`,
    `HOST_CLI_DOTNS_POP_CONTROLLER` and `HOST_CLI_LOCAL_NETWORK_CONFIG` are removed.
  - The hidden `local-network-check` command is removed.
  - A stack without a `dub` service or a `dotns.popController` is refused for every command.
  - The CLI's own username reads go through the stack's `dotns.popController` and no longer look the controller up on
    chain. The signing host's core still discovers its controller on chain.
  - A published built-in descriptor that changes the stack's `id`, or that the CLI cannot run on, is not used: the
    bundled copy stays in use with a warning, as for a `tld` change.
  - `truapi-host stack bundle` refuses a built-in network's copy that the CLI cannot run on, and a copy that changes the
    `id` of the one at `--out`.
  - An endpoint of a local stack that does not answer within 3 seconds is logged and left to fail on first use, as for
    any other stack.

- baf831f: `createTransaction` moves to v0.2 and adds a `ChainUnavailable { reason }` error for a chain that stays
  unreachable, such as during a halt. Nothing was signed, so a product can retry on it, with a bound on the attempts. A
  paired wallet answering through the TrUAPI core reports a chain it cannot reach the same way. v0.1 callers still get
  `Unknown`. A product built against this version needs a host that serves v0.2. Hosts from 0.27 refuse it with
  `UnsupportedVersion`, which products see as `Unsupported`, and earlier ones answer with `MalformedFrame`.
- e92024d: Funding providers tell the host where and what the user pays with the new `FundingUpdate.Deposit` (crypto
  address with network, asset, amount, exactness, payment URI and expiry, or bank details with the reference), allowed
  until funds move. The core takes only instructions that name something to pay, have not expired, carry a payment URI
  rather than a web, script or file one, keep their texts to one short plain line, and pay by the rail and asset of the
  quote the user chose; anything else, or more than eight per session, is refused with the new
  `HostFundingReportError.InvalidDetail`. `PaymentReceived` carries `mismatch` when less or another asset arrived. A
  session's progress carries the latest deposit and mismatch. `Assigned.session` is boxed on the Rust side; the wire is
  unchanged.
- f23a4e0: Funding for the host's screens: a crypto `FundingQuoteAsk` names its `network`, Worker manifest crypto routes
  declare `networks`, and candidates carry the `limits` quote refusals showed. Progress reports `retrying` and an
  outbound session's `payout`, which the provider reports after release with the new `FundingUpdate.Payout`.
  `FundingFailure.Refunded` ends an inbound payment the provider returned, and `FundingFailure.Declined` one the user's
  bank or card issuer refused. The provider reports `Converting` on a withdrawal after release. The chosen quote keeps
  the crypto `network` it was asked for. A `FundingProviderEntry` marked `bundled` is a provider the host ships itself:
  the core goes by the host's manifest and never reads dotNS for it.

  Progress follows the funding design: three milestones per direction (`Started`, `Received`, `Added` in; `Started`,
  `Received`, `Sent` out), a `band` for the line under them, and `last_heard_at_ms` for when the provider last reported;
  the host hears of a session again when it starts taking longer. A top-up in its crediting step reads
  `AddingToBalance`. A top-up the user cancelled before paying takes a payment that arrives within 7 days anyway, opens
  again and is delivered.

- f23a4e0: A native host reads back only `funding_history()`, whenever it shows history, which lists every ended
  session, with its provider, rail, asset, status, payout, refund and references, as soon as it ends; the core pushes
  everything else it draws. `funding_session_changed` carries the session as the core holds it (choice, cancel offer,
  amounts) beside its status and progress. `funding_options_changed` carries the overlay's candidates, and the countries
  and amount limits for the rail, asset, network and country the host reports with the new `select_funding_options`,
  with the limits on each declared crypto network; it arrives before the overlay shows, after each selection and after
  each quote list. `funding_in_progress_changed` arrives each time funding resumes and again whenever it changes.
  `funding_session`, `funding_sessions`, `funding_in_progress()`, `funding_candidates`, `funding_countries`,
  `funding_amount_limits` and `detected_funding_country` are removed from the runtime. Every funding provider's worker
  starts as the overlay opens, so the first quotes do not wait on a cold start.
- e92024d: A funding session keeps the quote, rail and asset it was chosen on, and every `funding_session_changed` hands
  a native host its progress, the steps for that direction and rail with when each was reached, so the host never reads
  it back. Providers report their transaction id and reference with the new `FundingUpdate.Details`, at any point while
  the session is open, up to eight per session, each a short plain line.
- e92024d: `get_funding_quote(intent, ask)` prices a funding ask with every funding provider's worker, whatever its
  manifest declares: the core calls the new host-initiated `FundingProvider.quote` (`onQuote` on the worker) and takes
  its one answer. Rows resolve one by one, a provider that does not answer in 10 seconds is unavailable, and recent
  answers are reused. `select_funding_provider` takes the chosen quote id, which must price the session's amount when it
  has one (a session without one takes the quote's), and the provider receives the quote with `assign`. Hosts implement
  `funding_quote_changed` on `NativeFundingCallbacks`. What the answers show about what each provider serves is kept for
  12 hours and folded into `funding_candidates` while the provider's manifest serves Funding.
- 73fef81: `truapi-host` runs against any Trinity stack with `--stack <descriptor URL | stack link | file>` (or
  `HOST_CLI_STACK`), for example `truapi-host --stack 'polkadotapp://stack?key=0x…&url=…' signing-host`, so forks,
  staging instances and local networks whose genesis differs from a built-in network work without a new release. The
  stack supplies the People, Asset Hub and Bulletin endpoints and genesis hashes, the identity backend from its `dub`
  service, the TLD and the dotNS `popController`. `--stack` and `--network` cannot be combined; a stack's product
  namespace is its descriptor's `id` without a trailing `-fork`, except that a `polkadot-fork` stack keeps its full
  `id`. A stack with the id `polkadot` is refused, and so is `--chain-backend light-client` with `--stack`. A fork of
  Polkadot may keep Polkadot's genesis hashes and the `dot` TLD; an endpoint with one of Polkadot's genesis hashes stops
  the command when its block hash at the lower of its and Polkadot's finalized block equals Polkadot's, and when it, or
  every Polkadot node, does not answer that comparison. `--network` is now a global option, and `paseo-next-v2` and
  `previewnet` are now built-in stacks: the CLI reads the descriptor their operators publish, falls back to the signed
  copy the release ships when it is unreachable, and prints a line when the published one changes a field the CLI reads.
  Before a command runs over RPC on a built-in stack or a `--stack`, every endpoint that answers within 3 seconds must
  report the descriptor's genesis, and People must report the stack's `tld` as its `NetworkSuffix`; a built-in stack
  whose chains restarted fetches its descriptor once more when it was unreachable, and otherwise fails with an error
  that reports which descriptor is in use. `truapi-host stack bundle` refuses a copy that changes the `tld` of the one
  at `--out`, and with `--skip-same-projection` leaves that copy in place when only fields the CLI does not read
  changed. `network-check` prints the routing of any network or stack as JSON without contacting a chain.

### Minor Changes

- f23a4e0: A funding provider closes the screen it showed for a session with `fundingProvider.closeFrame({ intent })`
  once it is done with it, such as a card payment the user made. The core asks the host through the new
  `close_provider_frame` callback; the open `presentFrame` answers `Closed` and the host shows the session sheet in its
  place. A session the provider does not serve answers `NotFound`.
- f23a4e0: An ended funding session is compacted into the session pack as soon as it ends, acknowledged or not, unless
  its provider still works on it, its payout outcome is not in, or a late payment may still open it. The pack remembers
  whether the host acknowledged each session: `funding_session_changed` hands the host the full session with the change
  that ended it, and the 200 newest sessions it has not acknowledged come through again as summaries when funding
  resumes. `acknowledge_funding_session` marks a session told to the user whether it is held in full or compacted.
  Compacted sessions stored before this release are skipped and kept, so they leave `funding_history()` until a core
  that reads their format is back.
- f23a4e0: `presentFrame` refuses an App route with `NoApp` when the provider ships no App, which the core asks the host
  through `provider_has_app`. A provider's App is optional: one without it shows external pages.
- f23a4e0: A funding provider reports what it is doing within a step with `FundingUpdate::Progress { detail }`: a typed
  `FundingFact` (`Checked`, `Confirmations`, `PriceChecked`, `Parts`, `Scheduled`, `SentByBank`, `ExpectedBy`,
  `InReview`, `Attempt`) with an optional time, which the host words in the user's language, or as a last resort an
  `Other` text of at most 80 characters shown as given. The session's progress carries the latest as `detail` until the
  step moves on; each one counts as hearing from the provider and none is kept in the history. A fact that does not fit
  the session fails with `InvalidDetail`.
- e92024d: The core reads Worker manifests v1 and v2 from dotNS, with the `includes.funding` configuration, cached for a
  day. Hosts list their funding providers with `set_funding_providers`, each with a Worker manifest snapshot that must
  parse, and the core offers each session the candidates serving its direction;
  `select_funding_provider(intent, provider, quote_id)` takes the quote the user chose the provider on, which must be
  one the core offered for the session.
- 6cd2e50: Native hosts load images with `loadImage(reference)`. The core reads a Bulletin blob by CID over its own
  Bulletin connection, returns it only once it hashes to the CID, passes on PNG, JPEG, GIF and WebP up to 2 MiB and 4096
  pixels per side, and rejects bytes in a format other than the one the reference declares. The result carries the
  bytes, their format and the CID as a content key. The browser core does not expose it.
- f23a4e0: A host reports a product worker that stopped without being asked, because it crashed, failed to boot or the
  system killed it, with `worker_exited` (`workerExited` on the web). While anything still holds that worker, the core
  requests `Start` again through `request_worker_transition`, and hands a funding provider's restarted worker every
  session it serves once it connects. Crashes less than a minute apart back off: the first restart is immediate, then
  each waits 1 s, doubling up to 5 min. On the third crash in a row the host hears the new
  `worker_crashing(product_id, crashes)` (`workerCrashing` on the web) and tells the user that product is not working. A
  released withdrawal's provider can report `Details` for its payout until it reports the payout.
- e92024d: The core reads a funding provider's Worker manifest from dotNS and caches it for a day like the root
  manifest, taking its `includes.funding` configuration with unrecognised values left out. Funding routes are optional:
  a configuration without a usable route still serves Funding.

### Patch Changes

- 951466e: An account named in a log line is written through `logging::Account`, which prints a short handle under both
  `Display` and `Debug` and gives the whole value only through `in_full`. A value that holds an account inside it, such
  as a statement renewal target or a signer, redacts that field in its own `Debug`, so naming it with `?` keeps the
  account out of a crash report. Text a host hands the core is written through `logging::HostText`, which quotes and
  escapes it the way a Rust string literal is written and stops at a bound, so a foreign exception cannot break the
  line, be read as the fields beside it, or reorder what follows it.
- c38ac5b: `truapi-host` no longer reads `E2E_LIVE_CHAIN`. It had no effect: every network routes exactly the People,
  Asset Hub and Bulletin chains it serves.
- 88cf440: A statement allowance or PGAS transaction that the pool drops or finds invalid fails as soon as the node
  reports it, rather than after the two-minute submit timeout.

  In the `truapi-host` CLI, a light-client chain keeps running after its last connection closes, so it syncs once per
  process. Over RPC, a chain connection counts as dead after 50 seconds in which no data arrives at all, and a request
  waiting on it fails after 30 seconds in which no message arrives or makes progress, so a large message that is still
  downloading, such as a busy Bulletin block on a slow link, keeps both alive. The interactive status bar names the
  chain backend next to the network, as in `paseo-next-v2 (light-client)`.

- f2175c9: Every marker the core addresses to a host is listed in one table, `truapi::markers`, which says whether it
  may leave the device and at what severity. Call sites name a marker from that table rather than writing its target
  out, so a marker the table does not list does not build, and the layer refuses one that reaches it anyway.
  `coreMarkers()` hands the table to a host, which reads it once and looks up what it is handed instead of matching
  prefixes of its own.
- baf831f: While dotli redials a halted chain, the core retries the requests it refuses after 1, 2, 4, 8, 16 and 16
  seconds. `createTransaction` and other chain reads wait out a short halt instead of failing with
  `subscription dropped`. The error that ends a chain follow is logged at `warn`.
- a066379: The `truapi.chain.follow_budget_reached` line now says what each follow holding a slot is doing: how long it
  has been open, when the node last sent it an event, how many chainHead calls were made on it and when the last one
  was, and whether its receiver is still open.
- e92024d: A quote asked of a provider whose worker the host is stopping and starting again waits, within the quote's
  deadline, for the new worker's connection instead of failing on the old one, which keeps its link until its connection
  closes.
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

- b19850d: `MarkerClass::Export` names its severity field, so a host reading the marker table over the bindings gets
  `markerClass.severity` in Kotlin and `case .export(severity:)` in Swift rather than a positional payload.
- c38ac5b: The `trinity-stack` Rust crate reads a validated descriptor's values as bytes: `Chain::genesis` returns the
  genesis hash, `Descriptor::service` the service of a kind, and `Descriptor::dotns_address` a dotNS address. They
  decode hex that validation already checked, and panic only on a descriptor that skipped validation. The wasm API of
  `@parity/trinity-stack` is unchanged.
- 67eb927: `createTransaction` and ring VRF resolution wait out a lost chain connection on the same pauses as a halt: a
  node that cannot be reached, a connection that closes under the read at any step down to the metadata download, or a
  follow that drops. A chain still out of reach after the last pause is reported as `ChainUnavailable`. A provider that
  refuses the chain, such as a host that does not serve it, is still reported at once, and so is a node that answers
  with an error on a live connection.
- 81c6cd7: `@parity/truapi-host/markers` exports `CORE_MARKERS`, the core's marker table keyed on the dotted target, so
  a web host reads what may leave the device from the same list the bindings carry to iOS and Android rather than
  keeping a copy of its own. It sits on its own subpath so reading the table does not pull in the host runtime.

## 0.29.0

### Major Changes

- e8e2c17: New `FundingProvider` trait for a provider's worker. The core calls the worker with host-initiated requests,
  each handler returning its answer as `ok(answer)`: `onAssign` hands it a session, again with its last update when the
  worker connects, `onCancel` asks it to stop one (`Stopped`, or `Offer`/`Refused` once money moved) and
  `onSettleCancel` passes on the user's answer to its offer. The worker calls the core: `report` stores its progress on
  the session, as `In` or `Out` steps by the session's direction (`{ tag: "In", value: { tag: "Delivered" } }`) or
  `Failed`, and `presentFrame` shows one of its App's screens, or an external https page with an optional return URL, in
  a host frame. `payment.topUp` and `payment.request` gain a v0.2 shape with an optional `funding` intent: a provider's
  worker sets it to start funds for a session it serves, or the call fails with `FundingNotServed`. Products built
  before this release keep calling the v0.1 shape, which names no session, and a host reads it as `funding: undefined`.
  The core records them before the host is asked, refuses a repeat under the id with other terms or an id the host
  already holds with `AlreadyExists`, and `Crediting` and `Collecting` must name funds of that session the host took, at
  their amount, once, or fail with `NotStarted`. Sessions end as `Delivered` or `Released` from the recorded amounts of
  the named top-ups once their claims are final, or of the named payment once it completes. An assigned session whose
  provider has not seen the user's payment expires 7 days after the provider's last update
  (`FundingAssignment.expiresAt`, `undefined` once funds move), and a second cancel ends it. Hosts assign a session with
  `select_funding_provider`, and must implement `present_provider_frame` on `FundingPlatform` (natively
  `NativeFundingCallbacks`). Sessions now live in the core database; funding sessions 0.26.0 kept in core storage are
  not carried over.
- e8e2c17: `funding.request` takes `{ direction, amount? }` and answers at once with `{ intent }` while the host shows
  the overlay; `funding.statusSubscribe` takes `{ intent }`. A session the user dismisses ends its watchers as
  `Failed { Cancelled }`. `HostFundingError` is `NotConnected`, `InvalidAmount` or `Unknown`.
- e8e2c17: Funding sessions are stored in the core database, one row per session, so funding needs one: natively the
  configured `database_directory`, otherwise `set_core_db`. The `FundingSessions`, `FundingSessionPack` and
  `FundingSessionsUnreadable` core storage keys are gone.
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

- 85ee8d8: Every chain connection the `truapi-host` CLI makes goes through `truapi-provider`.
  `--chain-backend light-client` (or `TRUAPI_CHAIN_BACKEND=light-client`) syncs the chains with the embedded smoldot
  light client instead of dialing the preset's RPC nodes, so a node that refuses a shared CI address no longer stops the
  host. RPC stays the default. The light client supports `paseo-next-v2` and `previewnet`. A request from a CLI command
  fails once its connection has delivered nothing for 30 seconds while it waits. On the light client a command first
  waits for its chain to sync, and fails if the chain or its relay stalls.

  Over RPC, a connection sends a ping after 20 seconds without an outgoing request, and counts as dead after 50 seconds
  without any incoming frame, so the core opens a new connection instead of waiting on a dead one. Messages of up to 64
  MiB pass in either direction, so the full body of a busy Bulletin block can be fetched. Chain connections verify
  `wss://` certificates with the root certificates built into the binary, not with certificate authorities added to the
  operating system.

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

- ab108f7: When `truapi-host` cannot open a session's core database, for example because a newer `truapi-host` migrated
  it, the signing host stops with the `rm -f` command that deletes it. Running that command starts the session clean and
  keeps its accounts and pairings.
- aef8ba1: A chain-head call on a follow that has ended now names why it ended instead of reporting
  `unknown follow subscription id`: `ended when its connection closed`, `was stopped by the node`, or
  `ended on an error with its connection still open`. Only the reason text changes, not the error kind. A spent id is
  also no longer answered by an unrelated follow.

## 0.28.0

### Minor Changes

- f63cda7: Host-initiated methods returning `Result` generate asynchronous Rust callers and TypeScript handlers
  returning typed `neverthrow` results over one-item subscriptions. Calls support cooperative cancellation, startup
  buffering, and connection cleanup through the existing subscription transport.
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
- 2c8a677: A descriptor can state its stack's dotNS contract addresses in `dotns`, by protocol registry key, so readers
  take them from the descriptor instead of reading them from Asset Hub. `truapi-host stack` and `@parity/trinity-stack`
  validate the keys and addresses.
- 2dfc294: Descriptors can name a `web-gateway`, the gateway that serves the sites of the stack's dotNS names, and an
  `evm-explorer`, an Ethereum block explorer for Asset Hub. `webUrl(descriptor, name)` gives the URL a name opens at on
  the stack's gateway. A `web-gateway` may use plain `http` on `localhost`, for a stack run on the reader's machine.

### Patch Changes

- bbc7d8d: A chain call that fails because its connection dropped or closed carries the reason the transport gave, as in
  `remote_chain_spec_genesis_hash: RPC error: client error: json-rpc connection closed`. Each failed chain call is also
  logged as a warning with its failure kind, and a native host receives warnings and errors through `on_core_log` as
  `truapi.tracing.warn` and `truapi.tracing.error` lines, whatever the log level, each detail capped at 512 characters.
- f449b93: A chain connection that reaches the node's follow budget says so, naming its chain, the count and every
  follow holding a slot by its local id. A node allows four `chainHead_v1_follow` per connection and refuses the next
  one whoever it belongs to, and that refusal surfaces far from the cause: the call that happens to open the next follow
  fails, often as a metadata error that mentions no follows at all. Naming the occupants while they are still known puts
  the cause in the record rather than only the consequence.

  Only follows the node has acknowledged are counted. A follow is recorded on intent and gains a remote id once the node
  answers, so counting intents would report a connection as full while the node still had room. The count is the core's
  own bookkeeping rather than the node's.

  These reach a host through its log sink rather than the console. The level filter defaults to `ERROR` so routine core
  traffic stays off a host's log, which also means an ordinary `warn!` never reaches a device. An event whose target
  starts with `truapi.` is addressed to the host instead, and a layer forwards those to the sink under its own target
  filter rather than the reloadable level, so they arrive at the default floor without turning on the rest of the
  crate's warn traffic. Native hosts install their existing `on_core_log` callback as that sink.

  A host runtime raises a start marker as it comes up, so a host log opens with evidence that the channel carrying the
  rest is alive.

  A product connection reports how many connections its execution holds as it opens and as it closes, so a host log
  tells a socket that was released from one that is still held.

  A dotNS lookup's follow id names what it reads rather than whose account it reads, so the ids these lines carry hold
  no account.

- b1e64dc: A scan answers `NotVisible` for any product, a Worker included, when the user has left the host application.
- c1a894d: A descriptor or pointer URL that is not ASCII is now refused, since IDNA readers map some hosts differently.
  A host outside ASCII must be written in its `xn--` form. `truapi-host stack` now also refuses a URL that contains `\`,
  as `@parity/trinity-stack` already does.

## 0.27.0

### Minor Changes

- 0eb93a9: `truapi-host` gains a `polkadot` network preset for Polkadot mainnet: Polkadot People, Bulletin and Asset
  Hub, with dotNS under `.dot`. Its identities are real, so on `polkadot` the CLI signs only with `--mnemonic` or
  `HOST_CLI_SIGNER_MNEMONIC`, never stores an account, never approves a confirmation without a prompt, and refuses
  `--product-config` and `attest`. It ships no identity backend; set `HOST_CLI_IDENTITY_BACKEND_BASE` for commands that
  need one.

  An endpoint rerouted by `HOST_CLI_*_WS` or `HOST_CLI_LOCAL_NETWORK_CONFIG` must report the genesis it is routed as,
  and a test preset refuses any route carrying a real-identity preset's genesis. `--help` no longer prints an exported
  `HOST_CLI_SIGNER_MNEMONIC`.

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
- 747865c: If a product sends a request in a version the host doesn't know, the host rejects it with an
  `UnsupportedVersion` error instead of failing to decode it, and the call fails as `Unsupported`. Older hosts still
  answer `MalformedFrame`.

### Patch Changes

- f67e9cb: The core closes a chain connection on which a request has waited 30 s with no frame arriving. The waiting
  requests fail with `json-rpc connection closed: no frame for 30s while a request waited`, the host is told to close
  the socket, and the next call opens a new connection without waiting for the host to miss a pong. The deadline
  outlasts the largest frame a chain sends on a slow link, the 1.3 MB Asset Hub runtime metadata, so a slow answer is
  not mistaken for a dead socket.
- b5e1aa4: The core can watch storage entries on a chain. `watch_entry` on a `WatchedStorage` (implemented by
  `ChainRuntime`) takes any subxt storage address and its keys and reports the decoded values: every key first, then
  only the keys whose value changed. A finalized watch reads every key at each finalized head with one
  `state_queryStorageAt` call and compares it with the previous read; heads that arrive during a read collapse into the
  newest. A best watch holds one `state_subscribeStorage` and reports its notifications, dropping keys a block wrote
  with the value they already had. Absent entries come back as an explicit null, and a key the node leaves out of a full
  answer is an error rather than an absent value. Metadata is fetched again only when `System.LastRuntimeUpgrade`
  changes, and subscriptions the node ends are opened again.
- f67e9cb: The SDK warns `[truapi] host link lost: <reason>` with the close reason each time its host connection drops,
  including each refused redial, and the host container warns `[truapi] host link back after N ms` when the link
  returns, timed from the first loss. The core warns when a json-rpc reply takes more than 5 s, when a json-rpc
  connection closes while requests wait, naming each with its age, and when `createTransaction` waits more than 2 s for
  the current block or cannot get it.
- f231850: The CLI host signs lite username registrations in the form the network's runtime accepts. An individuality
  runtime that publishes a `SigningContext` constant on the verifying pallet (`PeopleLite` on People, `DotnsGateway` on
  Asset Hub) checks the candidate and consumer registration signatures and the dotNS reservation signature over the
  personhood signing context followed by the message, as paritytech/individuality-community#196 requires. The CLI reads
  the constant from each chain's metadata when it attests. A runtime without the constant keeps receiving signatures
  over the message alone, so the same release works before and after the runtime upgrade.
- dce190f: On native hosts, a preimage lookup that misses keeps calling the app's `lookup_preimage` until it returns the
  value, so a lookup whose first fetch failed still resolves without the app calling `notifyPreimageChanged`. Retries
  run every 6 seconds for the first 30 seconds, then every 30 seconds. They stop when the app returns the value or an
  error, or when the product unsubscribes. On every host, a key that is not 32 bytes gets a miss without the host being
  asked. Retries log `truapi.native.preimage.retrying` and `truapi.native.preimage.found`.
- 0c77379: Document the layout rules every host draws a renderer tree by: padding goes around a fixed size, a `Box`
  places its children at the top start, stacks add no gap, a `Spacer` is flexible, borders sit inside the node, a shaped
  background clips its content, an image's natural size is one pixel to a point, and images may be PNG, JPEG, WebP or
  SVG.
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

## 0.26.0

### Major Changes

- 98e4550: New `BalanceAccess` remote permission. `payment.balanceSubscribe` asks for it on the first subscription and
  answers `PermissionDenied` when the user refuses; a payment request refused for a short balance reaches a product
  without it as `Rejected`.
- 98e4550: `payment.request` takes a caller-chosen 32-byte `id` and answers with nothing, adding `AlreadyExists` and
  `InvalidAmount` for a zero amount; `payment.statusSubscribe` follows that `id` and reports `ClaimedPartially`. Hosts
  serve both through `PaymentPlatform` (`set_payment_callbacks` and `notify_payment_status` natively); without one they
  answer `Unsupported`. The host receives the id hashed with the calling product, so ids never collide across products.
- 98e4550: `payment.topUp` takes a caller-chosen 32-byte `id`, answers `InvalidSource`, `AlreadyExists`, `SourceBusy`,
  `InvalidAmount` or `Unknown`, and is followed with the new `payment.topUpStatusSubscribe`. The core requires a
  session, refuses a zero amount, validates the source keys, and hands the top-up to the host's `TopUpPlatform`,
  installed with `set_top_up_platform`; without one, both methods answer `Unsupported`. The host receives the id hashed
  with the calling product, so ids never collide across products.
- 8c6f4c9: `preimage.submit` raises no per-upload confirmation. The `PreimageSubmit` permission authorizes it:
  `AllowAlways` covers every upload, and `AllowOnce` covers a single upload. Allocating or renewing the Bulletin
  allowance may still ask the paired wallet. `UserConfirmationReview` has no `PreimageSubmit` variant and
  `PreimageSubmitReview` is not exported, so hosts that match on either remove that case; the remaining review variants
  keep their wire discriminants.
- 7472b77: `development_createAccountProof` is not exported, and signing and pairing hosts derive every ring-VRF proof
  context from its product id. A `raw:` product id has no special meaning: its context is derived like any other
  product's, so a proof can no longer be bound to 32 caller-chosen bytes.

### Minor Changes

- 5ee4351: The CLI host takes `HOST_CLI_PEOPLE_WS`, `HOST_CLI_ASSET_HUB_WS` and `HOST_CLI_BULLETIN_WS` to point a
  network preset at a fork of that network. They must be `ws://` or `wss://` URLs and cannot be combined with
  `TRUAPI_LIGHT_CLIENT=1`. `truapi-host attest` attests a given mnemonic's identity, waits for its ring membership, and
  prints `{address, publicKey, liteUsername}` as JSON; against a fork it also needs `HOST_CLI_IDENTITY_BACKEND_BASE`.
- 5ee4351: The CLI host can run against a local network. `HOST_CLI_LOCAL_NETWORK_CONFIG` names a JSON file that routes
  every chain role (People, Asset Hub, Bulletin) and the identity backend of the selected preset to loopback endpoints,
  keeping the preset's product namespace. An invalid file is an error, never a fall back to the live chain.
  `truapi-host local-network-check` prints the resolved routing without contacting a chain. It cannot be combined with
  `TRUAPI_LIGHT_CLIENT=1`, nor with the `HOST_CLI_*_WS` chain URL overrides, which are for forks that keep the preset's
  genesis hashes. `truapi-host attest` resolves the network the same way as the other commands.
- ddb729f: The CLI host shows each navigation the core accepted in the terminal, and with `TRUAPI_NAVIGATIONS_LOG` set
  it appends one JSON line (`{"url", "at"}`) per navigation to that file before `navigate_to` returns, so a script
  driving a product can see where it navigated.
- 82db857: The CLI gains `truapi-host stack`, for Trinity stack descriptors: `keygen` writes a signing key, `publish`
  renders a model to `.well-known/trinity-stack.json` and keeps `sequence` in a state file, `verify` checks a link, URL
  or file and reports whether it is signed, stale or expired, `bundle` writes the signed copy a host build ships and
  refuses an expired one or one that would lower `sequence`, and `link` prints a pointer's link and QR code.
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
- eb035fe: Add `Funding` (trait 22): `request({ id, direction, amount? })` opens a session under a caller-chosen id and
  shows the host's funding overlay, and `statusSubscribe({ id })` lets the product that opened it watch it to
  completion, also after a reload. Rust embedders install `FundingPlatform` with `set_funding_platform` and open
  sessions of their own with `open_funding`.
- 28fa81c: A wallet-local session reads its usernames from the dotNS contracts on Asset Hub, the same lookup a paired
  session uses. Activation does not wait for it: the session starts under the lite username the host passes, if any, and
  when the dotNS record holds a name, the record's lite and full usernames replace it and the core reports them through
  `authStateChanged`. Hosts no longer need to read usernames from the People chain.
- 743f0ba: Add the `Motion` device permission. Products request it through `requestDevicePermission("Motion")` or the
  standard `DeviceMotionEvent.requestPermission()`, and the iOS host answers WebKit's motion request from the product's
  saved, one-use, or prompted decision. A host built before this release cannot decode `Motion` and rejects the request
  with a malformed-frame error, so products should treat that error as motion being unsupported.
- 98e4550: `payment.balanceSubscribe` streams the user's spendable balance from the host's new `BalancePlatform`
  (`set_balance_callbacks` and `notify_balance` natively): the host answers the current balance or `PermissionDenied`,
  then pushes each change. The core requires a session; without a balance view the call is `Unsupported`.

### Patch Changes

- 10a36af: Anchor Bulletin preimage transaction mortality to finalized blocks so discarded forks do not invalidate
  signatures. Keep nonce lookup and dry-run validation at the best block.
- 19f5b48: Keep capability logic on latest protocol payloads and return responses, subscription items, and domain errors
  in the requested version. Local storage reads preserve V1 and V2 at the handler boundary.
- 9a172e1: Stop a product execution's chain close invalidating connects on the shared event bus. The close is offered to
  both buses and only the one holding the connection reacts, so a routine miss is no longer recorded as a close that
  raced a connect.
- 9064140: Each product runtime holds its own chain connection, so a node's four-follow budget per connection is spent
  per product rather than shared across all of them. A product runtime's connections are torn down when it ends.
- eb57f87: A chain-head call or follow that fails because the chain connection closed, the follow was closed, or the
  product's connections were released reports that cause in its `HostFailure` reason, after the method name, instead of
  the method name alone.
- a8623e2: The CLI host ends a chain connection's response stream when its WebSocket closes, so the runtime opens a
  fresh connection for the next request rather than queueing it on the closed socket.
- 8b58680: A paired session resolves its dotNS username again for accounts onboarded more than a week ago. Pending
  gateway claims count however old they are, because the PoP controller no longer expires them.
- 28fa81c: A session whose identity account holds only dotNS labels the PoP controller did not issue, such as a publicly
  registered name, resolves its username from the root key. Those labels are not usernames, so they no longer end the
  lookup with an empty result.
- eb035fe: A `test-host` hook settles a funding session with no chain behind it, and `scripts/battery.sh --funding-host`
  drives funding requests and statuses against a scripted CLI funding host.
- eb035fe: `funding_sessions` lists the core's funding sessions for the host's history, ended sessions are handed over
  until `acknowledge_funding_session`, and `cancel_funding` cancels an open one (Rust and native API).
- eb035fe: Native hosts drive funding through `NativeTrUApiHostRuntime`: `set_funding_callbacks` installs the overlay,
  and `open_funding` and `funding_session` open and read sessions. Amounts cross the FFI as decimal strings.
- eb035fe: The core models funding sessions and persists them, live and a bounded settled tail, in the new
  `FundingSessions` core storage slot.
- def1bb9: `payment.balanceSubscribe` checks the product's `BalanceAccess` again before passing on each balance, so
  revoking the grant ends the stream with `PermissionDenied`. The new `AlreadyExists` and `InvalidAmount` errors follow
  the existing variants, so `HostPaymentError` keeps the indexes it had before. The test host says why it cannot serve
  payments: the payment platforms are served only by native and Rust hosts.
- 6864e42: Allow `polkadotapp://` links through `system.navigateTo`, preserving payment parameters and requiring
  `OpenUrl` permission. Reject external `polkadot:` and `dot:` links.
- 93fee0a: `truapi-host` trims and lowercases the `productName` of a local product config before storing its grants, so
  `Peopl.Paseo` grants the same as `peopl.paseo`. The name must be a full product id: a bare label such as `peopl`, or a
  name such as `example.com`, stops the CLI at startup with an error, before any config is stored.

  Reading the cross-product signature permission for a target that is not a valid product id returns "not determined",
  and setting it returns an error.

- 93fee0a: A product id must be a name dotNS can register, or `localhost[:port]`. Each label is lowercase ASCII letters,
  digits and hyphens, does not start or end with a hyphen, and is at most 63 bytes, as the dotNS registrar requires. Any
  case is accepted and lowercased. An id such as `tést.dot`, `my_app.dot`, or one carrying an invisible character is
  refused wherever the runtime parses a product id.
- 822e310: Preserve the requested protocol version for all runtime responses, subscription items, and domain errors,
  including chat message failures and subscription interruptions, through one shared conversion boundary.
- 6ce480f: Trusted products (`peopl`, `dim2` and `stash`) get device permissions, such as notifications, without a
  prompt: the core does not call `device_permission` for them. They still need the OS grant. Stored device decisions do
  not apply to them, so per-product device toggles in the host have no effect.

## 0.25.0

### Minor Changes

- c75de1b: `chat.postMessage` takes an optional `alt`, one line describing the message that a host shows where it lists
  the message without drawing it, such as the chat list preview of a custom card.
- fd7926a: Add `chat.setRoomFooter`, which sets what a room the product created shows below its messages: the text
  input, or nothing for a room the product drives through actions alone. A host keeps the footer until the product sets
  another. A room the product did not create answers `UnknownRoom`, and a host that predates the method answers
  `Unsupported`. A host serving chat now implements `setChatRoomFooter`, and native hosts implement
  `ChatHostBridge.setRoomFooter`. Neither needs to check the room, because the core answers `UnknownRoom` before asking
  the host.
- 9fece5c: Native signing hosts follow presigned transactions to a verdict in the core. The core database gains a
  `durable_tx` ledger: a domain registers presigned mortal extrinsics, the core broadcasts them once committed, watches
  them, and decides every one it no longer watches from the chain, including those a previous process left live.
  `HostCallbacks` gains the required `durable_work_changed(pending)`, which the Swift and Kotlin `HostBridge` default to
  a no-op; while it reports `true` the host keeps a background task running that awaits `runDurableRecovery()`. No
  domain registers transactions yet.
- 1c4a63e: Adds the `expandedCard` service. `setFaceShown` lets a Pocket card's widget move the face above it out of the
  way and back. Only a Widget execution may call it, and a host without expanded cards answers `Unsupported`.
- 84282d0: Serve `scanner.scan`. A host supplies the optional `scanner` callbacks to draw its viewfinder, and the core
  checks each request and each answer. The mock test host serves a scanner when created with a `scanner` answer, and
  `setScanAnswer` changes the next one. `contacts.pick` now stops waiting when the product cancels.

## 0.24.0

### Minor Changes

- 711d030: Restore or provision explicitly selected CLI sessions, retry unfinished setup, preserve imported account
  identity when switching sessions, and reject derived username bases with fewer than six lowercase ASCII letters before
  onboarding. Use `--session` to select the newest local session for a username base or an exact session by full
  username. The separate username-prefix option is removed.
- 96c002c: Give native signing hosts a core-owned SQLite database. `HostRuntimeConfig.database_directory`
  (`databaseDirectory` in Swift and Kotlin) is required and names an existing, writable directory kept out of backups.
  The runtime opens `core.sqlite3` there at startup and refuses to start when it cannot. `coreDatabaseStatus()` reports
  the SQLite version, schema version and path.
- 2c7efee: Add the `game` service: `remindNextGame` holds one reminder for the calling product's next game, and
  `cancelNextGame` drops it. Only the game product, `dim2`, is served; any other product gets `Unsupported`. A host that
  fails to hold the reminder answers with a host failure carrying its reason. The game product needs no per-product
  consent: the host asks the OS for what the reminder needs, ringing an alarm where it can and delivering a notification
  otherwise.
- d8c83f5: Add the `scanner` service. `scan` asks the host to open its own QR and barcode viewfinder and returns the
  scanned code's text and format. No host serves it yet, so the runtime answers `Unsupported`.

### Patch Changes

- 1481c42: The core has shared chain capabilities for host services: `ChainHeads` (finalized and best heads, head
  events), `BlockBackend` (block hash by number, block number, extrinsic hashes, dispatch outcome), `TxValidator` and
  `TxSubmitter`, implemented directly by the runtime's chain connections (`ChainRuntime`). Block reads and validation go
  through a subxt client on the legacy JSON-RPC methods, so they reach blocks a chainHead follow no longer pins, and
  validation runs against the best block as the transaction pool does. Submission goes through the existing chainHead
  client. A node answer that cannot prove absence, such as a pruned body, is an error rather than "not found", and a
  closed connection is reported as unavailable. Both clients on a connection share one chain config, so runtime metadata
  is downloaded once per spec version.
- aa6ae62: The CLI host looks preimages up on the network's Bulletin node by CID (`bitswap_v1_get`) instead of an
  in-process map that nothing wrote to, so a product can retrieve a blob another host submitted. A miss is polled until
  the blob lands, a request the node can never answer ends the lookup with an error, and every value is checked against
  its key.
- 3281e17: The local signing host caches a product's statement-store allowance key for the current allowance period,
  including a key allocated by an explicit resource allocation request, so proofs after it in a period skip the on-chain
  slot scan. The key is looked up again when the period changes, the local session is cleared or replaced, the product's
  state is cleared, or the statement store still rejects a statement signed with it for having no allowance after the
  submit retries. Statement submissions retry a `noAllowance` rejection up to 10 times, 2 seconds apart, as the native
  iOS and Android hosts do.
- 3281e17: Statement-store allowance lookups read a period's slot row in one request per collection, and read the People
  and LitePeople rows at the same time, instead of one request per slot.

## 0.23.0

### Patch Changes

- 7663ece: `create_transaction` and `create_transaction_with_legacy_account` read `txExtVersion` as the version of the
  transaction extensions in `extensions`, as the runtime numbers them. With `0` the host builds a V5 general transaction
  when transaction extension version 0 includes `VerifyMultiSignature`, and a signed V4 transaction otherwise. A
  non-zero value builds V5 with that version. A version the runtime does not declare returns `NotSupported` naming the
  declared versions.

## 0.22.0

### Minor Changes

- a285523: A `Contacts` trait lets a product ask the host to open its contact picker. The user selects one person and
  the product receives one opaque 32-byte handle: never the list, a name, or an account. The handle is the same value
  for that contact in every product and on every host of this user, keyed on the user's own entropy, and the core
  resolves it back to an account: a transaction payload declares the handles its call names, and the host replaces them
  with those accounts before the call is shown or signed. Hosts serve it through the optional `ContactsPlatform`
  capability, and a UniFFI host installs one with `setContactsCallbacks` on the runtime; a host that installs none
  leaves `contacts.pick` answering `Unsupported`.

  `ProductAccountTxPayload` carries `contacts` as a required field, so a call naming nobody declares an empty list. It
  is on the wire as well as in the type: a product and the host it talks to have to agree on it.

- 60940ff: `sign_payload`, `create_transaction`, `sign_raw` and the statement-store product proof accept another
  product's account when that product's manifest grants the caller `context`, the same grant `create_account_proof` and
  `ring_vrf_sign` already honour. Such a signature is always confirmed by the user, and the signing reviews carry the
  calling product so a host can name it beside the account it is signing with.

### Patch Changes

- de343d4: The `truapi-host` CLI previewnet preset and truapi-provider's previewnet catalog carry the relay, Asset Hub,
  Bulletin and People genesis hashes previewnet reports after its latest reset, and the bundled previewnet chain specs
  match them.
- 3ef2191: A visible page retries a failed host reconnect after 250 ms, 1 s and 4 s before it waits for its next call. A
  page that returns to the foreground while the host is still rebinding its listener reconnects on its own instead of
  staying offline until the product calls again.

## 0.21.0

### Minor Changes

- ffdd9b4: `truapi-host` streams product frames to a wire debugger behind `--debugger <ws-url>` (or
  `TRUAPI_DEBUGGER_URL`).

  The commands that serve frames, `pairing-host`, `dev` and `signing-host`, resolve the switch before their frame
  listener binds, so a non-loopback URL fails startup rather than at first dial. Each of those commands reports the
  outcome once as a lifecycle event, naming the endpoint and the switch clap read it from, or saying the debugger is
  off. Each accepted connection gets its own channel id, `<product-id>#<n>`, so concurrent peers under one host do not
  share a trace key.

- 5a9f4b9: The `Permissions` host callbacks name the product that asked: `devicePermission(product, request)` and
  `remotePermission(product, request)` take the requesting `ProductContext` first, like the other product-scoped
  callbacks, so a host can title the prompt with the product and key any grant it keeps itself by the product. Stored
  decisions stay keyed by `productId` alone.

  The `truapi-host` CLI names the requesting product in its permission approvals.

### Patch Changes

- cf1702f: Initialize built-in personhood ring keys when an authorized product lists the personhood owner's keys, so
  full and lite handles are available without prior registration on the device.

## 0.20.0

### Minor Changes

- 5f3dc71: Regenerate Rust and TypeScript sources before building the headless CLI so source installation works in fresh
  and updated checkouts. Fix invalid documentation links and reject rustdoc warnings during code generation and CI.
- Stop freezing built-in prototypes in the container so Next.js products hydrate in the CLI and native web views.

## 0.19.0

### Minor Changes

- a78d73c: Keep the same client after a native host connection is interrupted. The shared SDK transport replaces its
  WebSocket, while pending calls and subscriptions fail with `ConnectionResetError` without replay. Providers can
  recreate their read/watch subscriptions after reconnection. Older SDKs still start through the MessagePort but need a
  page reload after connection loss.

  Browser permission checks use generated internal SDK calls. Hosts protect their shared authorization dependencies
  before product code runs; public SDK methods remain replaceable, but products cannot patch the protected built-in
  prototypes.

  SCALE boolean decoding rejects values other than 0 and 1.

- 303b163: Share the container's web API permission checks between CLI scripts and the development bootstrap tag.
  Scripts remain in Bun with filesystem, environment, subprocess and import access. Dev keeps its existing app URL,
  assets and hot reload. Public SDK calls and permission checks share one product execution.

### Patch Changes

- 5d5fd1c: Add reusable `/script` projects with dependency installation, editor types and TypeScript checking. Edit,
  rerun or create projects from the CLI. Missing npm imports use Bun's runtime fallback, and Product SDK scripts
  discover the active host automatically.

## 0.18.0

### Minor Changes

- d9eaece: An RFC-0010 `AutoSigning` grant covers `signing.sign_raw`, `signing.sign_payload` and
  `signing.create_transaction` for the granting product's own accounts: the host serves them from the granted key
  without a per-call confirmation, and a pairing host serves them without reaching the signing host. The deprecated
  unwatermarked raw-signing API is never covered and always prompts. A pairing host also signs product statement proofs
  under the grant, which the SSO raw-signing protocol cannot carry otherwise.
- 9b54ceb: A `context` grant admits the grantee acting in the granting product's own proof context as well as in its
  own. Both are matched by product label within one network, so a product's other executables count and a namesake on
  another network does not.

  Refusing the granting product's context left the scope unusable: `PeopleLite.set_alias_account` verifies against
  `Score.score_context`, which names the personhood product for every prover, so a grantee held to its own context alone
  can produce no proof such a chain accepts. A context naming a third product is still refused, as is the `raw:`
  development context. A grantee's own namesake on another network is refused too, which is new. Both the ring-VRF proof
  and the contextual alias read follow the same rule, because they come out of one VRF evaluation.

- 33f9222: Host applications running their own statement-store traffic reach the account the paired wallet granted an
  allowance to: `SessionUiInfo.deviceStatementAccountId` carries the id and `CoreAdmin.getDeviceStatementKey` the
  sr25519 secret behind it. A signing host also answers `Pending(AllowanceAllocation)` before allocating the device
  slot, so a pairing host shows progress instead of an already-scanned QR, and `Failed(reason)` if the allocation then
  fails.
- c2e5674: `hasTrustedRemotePermissions(productId)` answers whether a product is one the host grants every
  `RemotePermission` without prompting. It reads the compiled-in list alone: a stored user decision wins over that list,
  so a host mediating product network access in its own code — a webview interceptor, a `fetch` shim, a service worker —
  asks it only for the branch where its own store reads undetermined, and a host holding a runtime asks
  `permissionAuthorizationStatus` instead, which folds both together. Exported on the UniFFI and wasm surfaces.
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
- d3ec891: Request cancellation. Every generated request method takes `options?: CallOptions` last; aborting its
  `signal` sends a `Cancel` frame on that method's own address, correlated by the same `requestId`. The call still
  settles with exactly one response: a withdrawn call answers `CallError.Cancelled`, and a cancel that arrives too late
  is dropped so the real result stands. The client's own deadline sends `Cancel` before it rejects.

  Additive on the wire. `CallError` gains `Cancelled` as its last variant, so every existing discriminant keeps its
  SCALE index, and `WIRE_CODEC_VERSION` is unchanged. A host that predates the `Cancel` leg drops the frame with no
  reply and the call settles on the client's deadline instead. A product cannot detect that first, so an abort such a
  host never understood is indistinguishable from one it honoured.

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

- a63b0e8: The generated client stamps `TRUAPI_CODEC_VERSION` from `truapi::WIRE_CODEC_VERSION`, so it speaks the codec
  version `system.handshake()` accepts. A client advertising any other codec is answered with
  `UnsupportedProtocolVersion` on the first frame it sends, before a product reaches any other method.

## 0.17.0

### Major Changes

- 75a9f2e: Remove the hard-coded well-known chain constants (`PASEO_NEXT_V2_ASSET_HUB`, `PASEO_NEXT_V2_INDIVIDUALITY`,
  `PREVIEWNET_ASSET_HUB`, `PREVIEWNET_INDIVIDUALITY`) and the `WellKnownChain` type. Products resolve genesis hashes
  through `chain.getChainInfo` (RFC 0026), which answers from the host's own configuration and therefore survives a
  testnet wipe or an environment move without a new product bundle. It also covers Bulletin and Relay, which the
  constants never did.

  Replace `SOME_CHAIN.genesis` with the `genesisHash` from the matching role:

  ```ts
  const assetHub = await truapi.chain.getChainInfo({ chain: "AssetHub" });
  if (assetHub.isErr()) return;
  const genesisHash = assetHub.value.genesisHash;
  ```

  Genesis hashes are now only available asynchronously from a connected host, so code that needed one at module load has
  to resolve it inside the call that uses it.

- a9731b1: Every request, response and subscription item on the wire is an explicit versioned wrapper, empty payloads
  included. `statementStore.submit` resolves a `RemoteStatementStoreSubmitResponse` whose V1 carries no payload, and the
  six subscriptions that take no request data send a payload-less V1 request envelope on their start frame. Two frame
  payloads therefore change size: a `submit` success is two bytes, and a start frame for those subscriptions is one.
- a9731b1: Subscription interrupts carry a versioned error envelope. The nine subscriptions that reported a bare
  `GenericError` now resolve a per-method wrapper whose V1 is that same payload, so an interrupt frame is one byte
  longer and its domain error downgrades to the version the caller subscribed in.
- a9731b1: The wire codec version is 3. Seven frame legs change shape, so a peer built against codec 2 is refused at the
  handshake rather than failing per call when the first mismatched frame arrives. Hosts and products negotiate this at
  connect time and need no coordinated deploy.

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

- befde58: The unprefixed name for a versioned type belongs to the newest version any wrapper selects.
  `HostLocalStorageReadError` is the v02 shape; the v01 one is `V01HostLocalStorageReadError`.
- 0e86a3a: Add the `pocket` service: `listSubscribe` over the calling product's cards, and `removeCard`.

### Patch Changes

- 4034118: The chat key a host publishes on chain is the X25519 key it actually holds, so a peer that looks up that
  identity can encrypt to it. It was previously derived from an unrelated key tree, which left chat unreachable for
  every identity a host registered. Identities registered before this carry an unusable key and have to be
  re-registered.
- cc1823d: `truapi-host` keeps one base path on one signer identity. A `--session` name survives promotion and keeps
  selecting the session it created, a lost or stale `current-session` pointer resolves against the provisioned sessions
  instead of provisioning beside them, and `--serve` reports a missing signer and announces the minutes-long first
  registration instead of staying silent.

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

## 0.15.0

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

- d36911f: Retry iframe readiness until the host transfers a channel, and reject unanswered requests after a
  configurable bounded deadline.

## 0.14.0

### Minor Changes

- Reserved person and identity keys derive under the network's dotNS suffix. `SigningHostConfig` carries that suffix,
  and every reserved derivation (`uid.<suffix>`, `peopl.<suffix>`) scopes to it, so one seed resolves to the same person
  across the WASM, native and CLI hosts on a given network. Derivation vectors for `.paseo` and `.testnet` are pinned
  against an independent RFC-0022 implementation.

  One seed therefore resolves to a different person than it did under the unsuffixed derivation, and the CLI requires
  version 2 account and pairing stores: existing signer state must be discarded and devices paired again.

## 0.13.1

### Patch Changes

- Follow the previewnet and paseo-next-v2 testnet wipes: the well-known chain genesis hashes, the `truapi-host` CLI
  preset, and the bundled light-client chain specs match the live chains again.

## 0.13.0

### Minor Changes

- Accept pasted pairing QR images in the `truapi-host` CLI terminal UI.
- Rename the PreviewNet dotNS top-level domain from `.test` to `.testnet`.

## 0.12.0

### Minor Changes

- 8983638: Add `development_createAccountProof`, a development-only helper for creating a proof with an exact 32-byte
  context.
- 654c0cf: Expose the host's selected language through `locale.subscribe()`.

## 0.11.0

### Minor Changes

- fa7d8db: Expose the current canonical product identifier through `system.getProductContext()`.

## 0.10.0

### Minor Changes

- d872d64: Export `PREVIEWNET_INDIVIDUALITY` and `PREVIEWNET_ASSET_HUB` well-known chains, so a product on previewnet
  can pin the genesis hashes it signs `CheckGenesis` over the same way a product on `paseo-next-v2` does. Pairs with the
  CLI gaining a `previewnet` network preset.
- d49f253: Add `createWebSocketProvider(url)` for hosts that serve protocol frames over a WebSocket, and
  `connectWebSocketHost(url)` on the sandbox path so a plain browser tab using such a host is detected as hosted and
  shares the cached client. Both native host READMEs already pointed products at `createWebSocketProvider`, which until
  now did not exist, so every browser product had to hand-write the bridge. `truapi-host signing-host --frame-listen` is
  now reachable from an ordinary tab, and the CLI's own TCP provider delegates to the shared implementation.

## 0.9.0

### Minor Changes

- Add the RFC-0024 ring-VRF key management surface. `account.registerRingVrfKey` registers a product-owned member key
  for a ring and returns its public key, `account.listRingVrfKeys` reports an owner product's registry entries at either
  `Anonymized` or `PublicKey` disclosure, and `account.ringVrfSign` signs bytes directly with a registered key.

  `account.getAccountAlias` and `account.createAccountProof` take a `keyHandle` naming the registered member key the
  host must use, and ring locations address the collection directly without a pallet-instance junction. Their error
  unions carry `KeyNotRegistered` and `KeyNotInRing`; proof creation also reports `NotAllowlisted` when a foreign key's
  owner has not allowlisted the caller.

## 0.8.0

### Minor Changes

- Add `chain.getChainInfo` (RFC 0026): products resolve a `ChainIdentifier` role (`Relay`, `AssetHub`, `People`,
  `Bulletin`) against the host's configured environment and receive the network string plus the chain's genesis hash, so
  genesis hashes no longer need to be hard-coded into product bundles.

## 0.7.0

### Minor Changes

- Publish the package version paired with the RFC-0022 mobile host cutover and the completed RFC-0023 account VRF
  signing flow.

## 0.6.0

### Minor Changes

- Represent product-account derivation indexes as tagged selectors that support both compact numeric values and raw
  32-byte values. Add the general-purpose sr25519 `account.signVrf` API and its generated request, response, transcript,
  error, and callback types.

## 0.5.1

### Patch Changes

- Support the sandbox client in legacy Nova and dotli iframe hosts while the Rust Core transport migration rolls out.

## 0.5.0

### Minor Changes

- Redesign account alias and ring-VRF proof requests around stable, junction-based ring locations and product-scoped
  proof contexts. Proof responses now include the contextual alias, ring index, and ring revision, with distinct
  `RingNotFound` and `NotMember` errors.

## 0.4.1

### Patch Changes

- Treat Firefox's masked `"null"` `location.ancestorOrigins` entries as an unknown host origin in the sandbox bootstrap.
  The ready ping falls back to the source-checked wildcard instead of throwing
  `SyntaxError: An invalid or illegal string was specified`, which left iframe-hosted products permanently offline in
  Firefox.

## 0.4.0

### Minor Changes

- Add the `coinPayment` client namespace (RFC 0017 Coinage Payment): `createPurse`, `queryPurse`, `rebalancePurse`,
  `deletePurse`, `deposit`, `refund`, `createCheque`, `createReceivable`, and `listenForPayment`, with the
  `CoinPayment*` / `HostCoinPayment*` / `VersionedHostCoinPayment*` request/response/error types and their wire
  discriminants.

  **Breaking:** the `CallError<D>` SCALE codec now decodes to a tagged `CallErrorValue<D>` union (`Domain` / `Denied` /
  `Unsupported` / `MalformedFrame` / `HostFailure`) instead of projecting only the domain error and throwing on
  framework-level failures. The `Transport.truapiVersion` field is removed and `Transport.codecVersion` is deprecated;
  generated handshake calls read the codec version directly.

## 0.3.2

### Minor Changes

- Rename the exported `Provider` transport type to `WireProvider` to make its role explicit. It is the low-level
  SCALE-wire-frame pipe (a `MessagePort` or iframe `postMessage` channel) that `createTransport` runs on. The
  `createIframeProvider` / `createMessagePortProvider` factories are unchanged; only the type name moves. Consumers
  importing `Provider` should import `WireProvider` instead.
- Add the `@parity/truapi/sandbox` entry point: host-environment detection (`isCorrectEnvironment`), a lazily-built
  cached client (`getClientSync`, `null` outside a host container), and a `subscribeConnectionStatus`
  connected/disconnected listener. Browser-embedded hosts can bootstrap a client without assembling the transport by
  hand.

## 0.3.1

### Patch Changes

- Fixed `HostPaymentTopUpError` SCALE variant ordering: `PartialPayment` (index 2) now precedes `Unknown` (index 3),
  matching the canonical wire layout.
- Fixed explorer 0.3.1 snapshot import paths.

## 0.1.0

### Minor Changes

- Initial public release of `@parity/truapi`: TrUAPI transport, SCALE codecs, and the generated TypeScript API client
  for protocol v1.0.
