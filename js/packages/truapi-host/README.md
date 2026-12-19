# @parity/truapi-host

WASM-backed TrUAPI host runtime. It embeds the `truapi` Rust core (compiled to WASM) behind a Web Worker provider, plus
per-environment integration entry points. It is the counterpart to the native Android/iOS host shells.

## Entry points

The package exposes tree-shakeable subpath exports — import only what your environment needs:

| Import                                     | Provides                                                                                                                           |
| ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------- |
| `@parity/truapi-host`                      | Shared runtime types plus generated typed host callback contracts.                                                                 |
| `@parity/truapi-host/markers`              | `CORE_MARKERS`, the core's table of which log markers may leave the device and how loud each one is.                               |
| `@parity/truapi-host/web`                  | `createIframeHost` (iframe MessageChannel handshake), `createWebWorkerPairingHostRuntime` and `createWebWorkerSigningHostRuntime`. |
| `@parity/truapi-host/node`                 | Node pairing host: `createNodePairingHostRuntime` (core in a worker thread) and `createHeadlessHostCallbacks`.                     |
| `@parity/truapi-host/worker-runtime`       | Web Worker entrypoint (import with your bundler's `?worker` suffix) so the WASM core runs off the page main thread.                |
| `@parity/truapi-host/wasm/web`             | The raw browser `wasm-bindgen` glue, if you need to instantiate the core yourself.                                                 |
| `@parity/truapi-host/testing`              | `createMockHost`: the in-memory host seam a product is tested against.                                                             |
| `@parity/truapi-host/testing/playwright`   | Playwright fixture that boots the test host and embeds the product in an iframe.                                                   |
| `@parity/truapi-host/testing/server`       | Node server that serves the host page and its bundle.                                                                              |
| `@parity/truapi-host/testing/client`       | `createMockClient`: a product client over the mock with no iframe, for unit tests.                                                 |
| `@parity/truapi-host/testing/dev-accounts` | Named dev accounts derived from fixed BIP-39 entropy, which sign for real.                                                         |
| `@parity/truapi-host/testing/host-page`    | The browser half the fixture drives, for a suite that boots its own page.                                                          |
| `@parity/truapi-host/wasm/testing`         | The raw glue for the signing-enabled bundle the test host runs on.                                                                 |

A suite moving from `@parity/host-api-test-sdk` follows the [migration guide](../../../docs/migration/test-host.md).

`scripts/build-wasm.mjs` builds two WASM bundles, both `--no-default-features`. `wasm/web` is the production browser
host and excludes `WasmSigningHostRuntime`; `wasm/testing` adds the Rust `wasm-signing-host` and `test-host` features,
which is what lets the test host hold keys and answer resource allocation as granted without allocating anything.

A browser wallet uses a production web bundle built with `npm run build:wasm -- --web-only --signing-host`. It enables
native signing and wallet administration without `test-host` allocation shortcuts. The default web build remains
pairing-only.

A host that uses the raw glue builds each runtime with an async `create`, as in
`await WasmPairingHostRuntime.create(callbacks, hostConfig)`. Building one reads the core's stack record from the host's
core storage, which answers asynchronously.

`ProductRuntimeConfig` configures both host roles. `stack` is the Trinity stack the host build runs:

- `config`: the bytes of the build config, a `*.build.json` file. The core reads the stack's link and the build's policy
  on reserved values from it. The
  [truapi-host CLI README](../../../rust/crates/truapi-host-cli/README.md#trinity-stacks) describes the format.
- `descriptor`: the bytes of the descriptor copy the config names, as served. When the config's link carries a key, the
  core checks the copy against it.

The core takes every chain it uses, the network `getChainInfo` reports and the signing host's TLD from the descriptor.
It refuses a config it cannot read, a link without a key in a config that allows reserved values, a descriptor without
an Asset Hub, People or Bulletin chain, a field `stack` does not have, and the TLDs `li`, which share hosts end in, and
`localhost`, whose names all resolve to the local machine.

The core runs products under the stack's TLD. A product can also be named under `dot`: on a stack with another TLD that
name is the stack's own product, so on `paseo` `chat-bot.dot` is `chat-bot.paseo`. `runtime.parseProductId(name)`
answers the id for a name and rejects a name the stack does not serve. Pass its answer wherever the runtime takes a
product id, so the host and the core hold one id for a product. With `chat-bot.dot` on a `paseo` stack:

- `createProvider` rejects, and the error names `chat-bot.paseo`;
- `claimWorker` holds nothing, which the core logs at `warn`, so no demand is reported for it;
- `getPermissionAuthorizationStatus`, `getPermissionAuthorizationStatuses` and `setPermissionAuthorizationStatus`
  reject, since a status stored under that name is one no product reads, and they reject a request that names it too;
- `clearProductState` clears the grants and the product storage kept under exactly that id, which is how a host drops
  them for an id an earlier release ran. It does not touch `chat-bot.paseo`.

Ids the core hands to a host are ids the stack serves, also when a product wrote a `dot` name in a call.

A pairing or signing host runtime keeps the descriptor current when the host passes two raw callbacks to `create`, typed
as `StackCallbacks`. A `WasmProductRuntime` built on its own starts from the stored copy but does not refresh it.

- `fetchStackDescriptor(request)`: fetch `request.url` with a `GET`, without following redirects, and answer `document`
  or `notModified`. Throw for anything else. The core asks once its copy is an hour old, which is at start unless the
  copy it stored was fetched less than an hour ago, and on `refreshStack()`. A sleeping device can stretch that hour, so
  call `refreshStack()` when the page becomes visible again.
- `stackChanged(status)`: the `StackStatus` at start, and on each change. For a host without `fetchStackDescriptor` only
  `mismatches` changes, when a chain's answer changes it. `restartRequired` means a newer copy changes the genesis hash
  of the relay, Asset Hub, People or Bulletin chain, the network, the generation or the `accountDataStore` contract, and
  applies once the runtime is built again. A copy on another TLD than the bundled descriptor is refused, and so is one
  that changes a field a stack allowed reserved values pins. `lastRefresh` says so. `generation` changes when the stack
  restarts its chains: key cached chain data by it. `mismatches` lists each chain whose last connection reached one with
  a different genesis hash from the descriptor's. On a signing host it also lists People's `NetworkSuffix` once the
  runtime's allowance work has read one that is not the descriptor's `tld`. The suffix is kept in memory only, so a
  runtime built again lists none until it reads the suffix itself.

After a stack's chains restart from genesis, the same endpoints serve new chains with new genesis hashes. To catch that,
the core asks every chain connection for its genesis hash before anything else uses it. If the hash is not the
descriptor's, calls to that chain fail and `stackStatus()` lists the chain in `mismatches`. The core also asks the
connections it opened earlier for that chain again, apart from statement subscriptions, and closes those that now give a
different hash or say the chain is halted. While a chain is listed, the core asks `fetchStackDescriptor` every five
minutes instead of every hour, until `restartRequired` is set.

A chain that cannot be reached is unavailable and is not listed. A light client never lists a restarted chain either,
because it answers from its own chain spec. A `WasmProductRuntime` built on its own also refuses a chain with a
different hash, but has no status to report it in.

The core keeps the last copy it verified in core storage, under the `StackRecord` key. It starts from that copy when it
passes the checks a fetched copy has to pass and is newer than the bundled one. For an unsigned stack, whose server may
serve a lower `sequence`, it also starts from that copy when the server served it after a build on the same storage had
the same bundled copy or one with a higher `sequence`. A stored copy the core would refuse, such as one that names a
value the build config reserves or changes a field the bundled descriptor pins, the TLD among them, is ignored, and the
core starts from the bundled copy. `create` waits a few seconds at most for that read, then starts from the bundled
copy.

Without `fetchStackDescriptor` the core stays on the copy it started from. The `/web` and `/node` hosts run the core in
a worker, `worker-runtime`, that does not pass these callbacks yet and exposes no `stackStatus()` to the host, so a host
on them sees a refused chain only as failing calls.

Apart from `StackRecord`, the keys the storage callbacks receive do not name the stack. A host that can run more than
one stack keeps `coreStorage` and `productStorage` apart per stack, for example under a prefix made from
`stackId(decodeLink(link))` of `@parity/trinity-stack`, where `link` is the build config's, so a session, a permission
or a product's data stored on one stack is not read on another.

The test host has no descriptor, so it passes `testStack` instead: an `id` and a `generation`, the network, the TLD and
each chain's genesis hash, and optionally `hopNodes`, the HOP node URLs that chat media may name. Without `hopNodes` the
core refuses every HOP media item. Only the `wasm/testing` bundle reads it, and refuses a field it does not have. A
runtime built from it does not refresh: it calls neither stack callback, and `stackStatus()` returns `undefined`.
`mockRuntimeConfig` fills it with the `MOCK_GENESIS` chains, and the Playwright fixture builds it from `networks`.

A wipe restarts a stack's chains from new genesis blocks and keeps the stack's id, so the host hands the core the same
stored data as before. At its next start the core notices the wipe from the `generation` and the Asset Hub, People and
Bulletin genesis hashes, and stops using what it read from the old chains:

- Cached manifests are read again.
- A pairing host asks for allowance keys again.
- The ring-VRF registry loses the rings on chains that are gone.

The session and stored permissions stay.

A session restored from storage or passed to `activateExternalSession` comes up at once with the usernames in its blob,
and the core looks them up on every activation. A lookup that fails, as on an offline device, changes nothing, so after
a wipe the old usernames show until a lookup answers. A lookup that changes them, also by finding no username and
clearing them, makes `account.connectionStatusSubscribe` report `Connected` again, and the host gets another
`AuthState.Connected`.

Activating the session that is already selected keeps it, with its permissions and the requests waiting on it. It also
keeps its usernames, unless it has none and the activated blob has some.

### Browser callbacks

`locale.subscribe` V2 reports the host's BCP 47 language tag and optional actual time-zone identifier. Implement
`locale.localizeTimestamps` with the exported `localizeTimestamps` helper to format batches of up to 128
Unix-millisecond instants using JavaScript `Intl` and historical daylight-saving rules. Each result contains a Gregorian
`YYYY-MM-DD` grouping key and localized time, date and detailed date/time strings. Invalid zones and out-of-range
instants reject rather than substituting UTC. Publish a new locale subscription value when the host language or zone
changes. A missing time zone means local conversion is unavailable; it is not UTC. The native Rust CLI deliberately has
no local-time formatting engine.

`runtime.createProvider(product, callbacks?)` optionally binds platform callbacks to one product execution while
retaining the same shared native host. Omit the second argument to use the host's default callbacks. Pass a complete
`WebWorkerHostCallbacks` bundle (not a partial override) when each iframe connection owns its own consent UI.
Managed product workers instead use the host's callbacks and open their channels through a worker attempt.
Dispose the iframe's UI scope when the connection closes, provider creation fails, or the whole host retires; a replacement
connection must get a fresh scope. Provider disposal, frame failure, failed creation, and host teardown remove the SDK's
callback route, so stale requests cannot fall through to another connection's callbacks.

Shared authentication, core storage, chain transport, and signing-wallet authority remain owned by the native host; the
optional bundle does not replace them. Raw Wasm consumers can use
`productRuntime(product, coreCallbacks, platformCallbacks?)` for the same execution-local adapters. This is callback
routing isolation, not per-call `AbortSignal` cancellation: hosts must still retire their connection-owned interactive
UI explicitly. Use the same product-storage backend in the host and execution bundles so `clearProductState(productId)`
can remove the product's stored values after its executions stop.

### Browser-local signing

When a product requests a Statement Store allowance, the signing runtime first uses `confirmUserAction` for host-owned
approval UI, then registers the product-scoped allowance account through the platform's People-chain connection.
Registration requires the activated wallet root to belong to an eligible personhood ring. A randomly generated browser
account can still sign, but it cannot spend another identity's personhood allowance; use a pairing host with the mobile
Account Holder when that identity remains on the phone.

After activating a local signing session, call `refreshLocalIdentity()` to read the configured Asset Hub's dotNS
ownership and install verified username metadata.
`registerLocalLiteUsername(baseUsername, identityBackendBaseUrl, onProgress?)` authenticates to the identity backend
with native UID proofs, submits the registration with the real RFC-0004 X25519 identifier key and Asset Hub time, then
monitors chain ownership until it is confirmed or the activation is disconnected/replaced. Backend acceptance alone is
not registration success. Slow confirmation and transient chain-read failures do not resubmit the claim or require
repeated manual refreshes.

The optional callback receives `LocalIdentityProgress` (exported from `@parity/truapi-host/web`): `checking`,
`authenticating`, `submitting`, `confirming`, or `retrying` with a chain-read `error`. Stages reflect actual work, not
elapsed-time estimates. `confirming` means the backend accepted the request, not that the username is owned yet; only
the resolved promise confirms ownership. A retry does not submit another registration. Observer exceptions do not
interrupt the operation, and settled or disposed requests receive no further progress.

Both methods return `LocalIdentity` (exported from `@parity/truapi-host/web`): the canonical lowercase `0x`-prefixed
`identityAccountId` and an optional verified `liteUsername`. The backend must allow the worker's origin, or the host
must provide an approved same-origin proxy. Secret material stays in the signing runtime. Disconnecting or replacing the
local activation invalidates an in-flight identity operation; concurrent identity operations are rejected.

### Read-only wallet allowance inspection

After activating a local signing session, trusted shell code can call:

```ts
const snapshot = await runtime.getWalletAllowanceSnapshot(["example.paseo"]);
```

The result is a `WalletAllowanceSnapshot` exported from `@parity/truapi-host/web`. It reports Statement Store publishing
slots, PGAS claim capacity and balances, and Bulletin claim capacity and storage quotas. This is a signing-host admin
API, not a product protocol method. A bare local identity can inspect it without registering or refreshing a username.
Inspection never allocates, renews, signs, or changes wallet storage.

Pass at most 32 unique canonical product IDs from trusted shell state. An empty list still inspects wallet-wide slots
and claims. PGAS balances cover each requested product's `Index(0)` account; Bulletin quotas use its distinct storage
allowance account. Other products, derivations, spending and historical attribution are outside this snapshot.

Each section is independently available or unavailable. Available values carry finalized chain provenance and chain
time, with exact integer amounts and runtime-defined limits. PGAS claims also carry `membershipObservation` for the
separate People membership source. Missing metadata stays unknown, and a nonmember's policy limit is not presented as
usable capacity.

Activation changes, disconnect, disposal and worker failure invalidate pending reads. The worker API rejects after 30
seconds rather than leaving the caller pending; native read work may finish later, but cannot populate a replaced
wallet. Shells must additionally fence their selected network/product context.

## Bundler requirements

The worker imports the WASM glue by a literal specifier, so every bundler resolves it statically and emits
`truapi_server.js` as a chunk. Whether the `truapi_server_bg.wasm` payload comes with it depends on the bundler:
emitting it requires treating `new URL("truapi_server_bg.wasm", import.meta.url)` inside the glue as an asset reference,
and not all of them do.

| Bundler             | Emits the `.wasm`? | Host action                                                    |
| ------------------- | ------------------ | -------------------------------------------------------------- |
| Vite                | Yes                | None — no copy step, and don't reach into `dist/wasm/web/`.    |
| webpack 5           | Yes                | None.                                                          |
| Rollup (standalone) | No                 | Add `@web/rollup-plugin-import-meta-assets`, or copy manually. |
| esbuild             | No                 | Copy manually (see below).                                     |
| Bun (`bun build`)   | No                 | Copy manually (see below).                                     |

esbuild and Bun pass `new URL(..., import.meta.url)` through verbatim: the build succeeds and the glue chunk is emitted,
but no `.wasm` is written and the worker 404s at runtime. No flag changes this — `--loader:.wasm=file` only fires on
`import` statements, never on `new URL`. Hosts on those bundlers must copy `truapi_server_bg.wasm` out of
`@parity/truapi-host/dist/wasm/web/` into the same output directory as the emitted `truapi_server-*.js` chunk, since the
glue resolves the payload relative to its own URL.

Running Vite under Bun (`bunx --bun vite build`) uses Vite's bundler and is unaffected; only `bun build` is.

The literal import makes the worker a code-split chunk, so a Vite host must ask for ES workers; the default `iife`
format cannot code-split and fails the build:

```ts
export default defineConfig({ worker: { format: "es" } });
```

Only the `.wasm` the glue references is emitted, and bundlers content-hash it — Vite writes
`assets/truapi_server_bg-<hash>.wasm`, webpack writes a bare `<hash>.wasm`. The `.wasm.gz` / `.wasm.br` sidecars under
`dist/wasm/web/` therefore cannot be copied into a host's output: `gzip_static` / `brotli_static` serve
`<request-path>.gz` / `.br`, and the request path now carries the bundler's hash. Hosts that serve precompressed assets
should generate them from their own build output, after hashing — either a post-build pass over `dist` (gzip level 9 and
brotli max quality reproduce the sidecars byte for byte) or a bundler plugin:

```ts
import { compression } from "vite-plugin-compression2";

export default defineConfig({
  worker: { format: "es" },
  plugins: [
    compression({ include: [/\.(js|css|html|wasm)$/], algorithms: ["gzip"] }),
    compression({
      include: [/\.(js|css|html|wasm)$/],
      algorithms: ["brotliCompress"],
    }),
  ],
});
```

webpack hosts get the same result from `compression-webpack-plugin`. Skipping this ships the full 1.4 MB `.wasm` where
about 600 kB (gzip) or 470 kB (brotli) would do — and a server configured with `gzip_static` but no dynamic `gzip on`
has no fallback.

## Optional capabilities

`HostCallbacks` groups are required except those listed on the Rust `OptionalPlatform` super-trait, which are emitted as
optional members. Omit one and the core answers its product calls with `Unsupported`; supply it and the whole group must
be implemented:

```ts
const callbacks: HostCallbacks = {
  navigation,
  notifications,
  // ...required groups...
  chat, // optional: leave it out and chat products get `Unsupported`
  permissionStatus, // optional: reports live OS permission state
  pocket, // optional: serves the host's Pocket card collection
  game, // optional: holds the host's game reminders
  contacts, // optional: leave it out and contacts calls get `Unsupported`
  scanner, // optional: draws the host's QR and barcode viewfinder
};
```

`permissionStatus.devicePermissionStatus` must answer from the OS without prompting. Supply it and the core revalidates
a stored device grant against it before answering the product, so a capability the OS has since revoked or reset stops
reading as usable. Omit it and a stored grant answers on its own.

`pocket` serves the host's card collection. `subscribePocketCards` emits the calling product's cards and every later
replacement, and `removePocketCard` takes one out. The host owns the collection: removing an absent card succeeds, and a
card the host pins is refused with `Privileged`.

`game` holds the host's game reminder. `scheduleGameReminder` replaces the reminder the product holds and resolves a
`HostRemindNextGameResponse` that says what the platform answered for the alarm, notifications and the calendar, each
`Granted`, `Refused` or `NotAsked`. `cancelGameReminder` drops the reminder. The core asks for no per-product consent,
so the host asks the platform for what the reminder needs. A rejected schedule reaches the product as a host failure,
and the host then holds no reminder for that product. A host keeps one reminder per product. The core serves `game` to
the game product, `dim2`, alone. The mock test host (`@parity/truapi-host/testing`) accepts every reminder and cancel
without holding them once it runs as that product, and answers every permission `NotAsked`. Its default `mock.paseo`
gets `Unsupported`, so a suite that exercises `game` passes `productId: "dim2.dot"`, which the test host runs as
`dim2.paseo`.

Under `createWebWorkerPairingHostRuntime` the presence of each optional group is reported to the worker in its `init`
message, so the core sees the same capability set on both sides of the boundary.

### Product-rendered bodies

A host can ask a product to draw one body — a chat message, an input-widget
candidate, a Pocket card or its back — and send back what the user does with it.
The running worker execution provides both operations. A surface keeps its
claim for as long as it needs the worker.

```ts
import type { RenderContext } from "@parity/truapi";

const claim = await runtime.claimWorker(productId);
if (!claim) return;
let stop: (() => void) | undefined;
try {
  const execution = await claim.waitForExecution();
  if (!execution) return;

  // `payload` here is the product-defined body, hex-encoded.
  const context: RenderContext = {
    tag: "ChatMessage",
    value: { roomId, messageId, messageType },
  };

  stop = execution.render(
    { context, payload },
    {
      onUpdate: (node) => setTree(node), // complete replacement tree each time
      onComplete: () => markComplete(),
      onError: (error) => console.warn(error),
    },
  );

  // A button inside the rendered tree was tapped:
  await execution.publishRendererAction({
    context,
    actionId,
    payload: "0x", // a `Button` press carries no data
  });
} finally {
  stop?.();
  claim.release();
}
```

A `TextField` value change instead carries the UTF-8 bytes of the new value, with no length prefix.

`render` reports failure through `onError` rather than throwing, so one dead
render cannot take the surrounding surface with it. A completed stream calls
`onComplete` and leaves the last tree displayed. A failed stream calls
`onError`. Stopping the stream cancels further callbacks. A product that declines the
render, a tree that fails to decode, a closed connection, and a throwing
renderer all arrive as `onError`. A surface that needs the worker takes a claim and releases it when the surface leaves.
It can end or replace a render without changing worker demand.

`publishChatAction` is the path for posted messages, commands and host-drawn `Actions` buttons. Each action entry point
sits behind its own service's access policy: the renderer refuses a connection that is not a `Worker` execution, and
chat additionally requires a live session.

Three rules the core cannot check are the host's to keep: send a render context only for a surface the product's
manifest `includes`, send `PocketCardBack` only for a card whose definition declares `back`, and publish a renderer
action only from the current tree of an open render stream.

## Product account addresses

A host that stores the core's `ProductSubtree` slot can name the account a review will sign with, so the review can
carry an address and a fee rather than a bare derivation path. Both calls are pure and need no runtime or session, so
`default()` alone is enough:

```ts
import init, { deriveProductAccountPublicKey, productAccountAddress } from "@parity/truapi-host/wasm/web";
import { DerivationIndex } from "@parity/truapi";

await init();

// `subtreePublicKey` is the 32 bytes read from the host's own
// `ProductSubtree { sessionId, productId }` slot.
const publicKey = deriveProductAccountPublicKey(subtreePublicKey, DerivationIndex.enc(account.derivationIndex));
const address = productAccountAddress(publicKey);
```

The index crosses as a SCALE-encoded `DerivationIndex`, the same value a review already carries, so the 32-byte chain
code behind it stays core-owned and a host never reconstructs it. `productAccountAddress` applies the prefix host-spec
C.6 fixes, rather than leaving each host to choose one.

### The same name in a test suite

`@parity/truapi-host/testing/playwright` exports a second `productAccountAddress`. It is asynchronous, it takes the
account and product to derive rather than a public key, and it loads the testing WASM bundle itself:

```ts
import { asProductId } from "@parity/truapi";
import { productAccountAddress } from "@parity/truapi-host/testing/playwright";

const address = await productAccountAddress({
  account: "bob", // a dev account name, or a `DevAccount`
  productId: asProductId("tx-demo.dot"),
  index: 0, // optional, defaults to 0
});
```

The address is the one the host gives the product, so the product id is read as the host's stack reads it. The mock test
stack's TLD is `paseo`, which makes `tx-demo.dot` the product `tx-demo.paseo`. A suite whose host runs another test
stack passes it as `testStack`.

Which one to reach for:

- `productAccountAddress(publicKey)` from `@parity/truapi-host/wasm/web` is synchronous and formats a subtree-derived
  public key the host already holds. This is the one a host ships.
- `productAccountAddress(query)` from `@parity/truapi-host/testing/playwright` is asynchronous and runs the whole
  derivation from a dev account's session root. It needs the built testing bundle, so it is for suites only. Because the
  address depends on nothing but the root, the id the stack serves the product under and the index, a suite can work it
  out in a `globalSetup` and fund it once rather than per test.

A running fixture answers the same address through `testHost.getProductAccountAddress(productId?, index?)`, which reads
the session the host actually holds and so returns `undefined` while it is signed out.

`contacts` needs both callbacks, `pickContact` and `contactUsernames`, or the group counts as absent. `pickContact`
draws the picker and returns the chosen account, or `NoContacts` when there is nobody to show. `contactUsernames`
returns the dotNS usernames of the unblocked contacts, which the core serves only to the game product, or
`{ tag: "Unsupported" }` when the host cannot list them. Omit blocked contacts from both. See the contacts RFC
(`docs/rfcs/contacts-api.md`).

`scanner.scanCode(product, request)` opens the host's viewfinder. The rules it follows are on `ScannerPlatform` in the
generated callbacks. The mock test host serves a scanner only when created with `createMockHost({ scanner: answer })`,
and `setScanAnswer(answer)` changes the next answer.

## Generated WASM artefacts

The ignored bundle under `dist/wasm/web/` is built with host-owned chain access. Hosts wire their JSON-RPC provider
through `chainConnect`; if they omit it, chain calls fail with the core's standard unavailable error. Release builds use
the workspace size-optimized Rust profile plus `wasm-opt -Oz`, validate that debug/name/producers custom sections were
stripped, and emit `.wasm.gz` and `.wasm.br` sidecars for hosts that serve precompressed assets.

The core stays an `rlib` for Rust/no_std consumers. This build explicitly requests a `cdylib` with `cargo rustc`, then
runs `wasm-bindgen` and `wasm-opt` using the profile settings in the core's Cargo metadata. The separate
`truapi-verifiable` module still builds with `wasm-pack`; its optimized hash is embedded into both cores.
`TRUAPI_WASM_PROFILE` accepts `release` (default), `dev`, or `profiling`, with the same profile behavior as wasm-pack.

Prerequisites on PATH:

- Rust with `rustup target add wasm32-unknown-unknown`.
- `wasm-pack` 0.14.0 (`cargo install wasm-pack --version 0.14.0 --locked`).
- `wasm-bindgen-cli` at the exact resolved `wasm-bindgen` version in `Cargo.lock`
  (`cargo install wasm-bindgen-cli --version <resolved-version> --locked --force`). The build rejects a mismatched CLI
  and prints the required install command.
- Binaryen 117's `wasm-opt`, matching wasm-pack 0.14.0's optimizer. Download the appropriate
  [Binaryen version_117 archive](https://github.com/WebAssembly/binaryen/releases/tag/version_117) and add its `bin`
  directory to PATH.

From the repository root, `bash scripts/install-wasm-artifact-tools.sh` installs the matching bindgen CLI and
checksum-verified Binaryen archive, then prints the directory to add to PATH. CI uses the same installer.

Build after editing `rust/crates/truapi` and before packaging, publishing, or running tests that load the raw WASM
bundle:

```bash
npm run build:wasm   # or `make wasm` from the repo root
```

## Example — browser (Web Worker)

```ts
import HostWorker from "@parity/truapi-host/worker-runtime?worker";
import { createWebWorkerPairingHostRuntime } from "@parity/truapi-host/web";

const runtime = await createWebWorkerPairingHostRuntime(new HostWorker(), callbacks, {
  hostConfig,
});

const firstProvider = await runtime.createProvider({ productId: await runtime.parseProductId("first.dot") });
const secondProvider = await runtime.createProvider({
  productId: await runtime.parseProductId("second.dot"),
});
```

`@parity/truapi-host/web` also exports `createIframeHost` for the protocol-iframe MessageChannel handshake. A product
that navigates its whole document connects again: `onPort` is called with a fresh port once the new document sends a
frame, and the function `onPort` returned for the previous port runs then. Each port is a new product session, so give
it a core connection of its own. With an opaque sandbox only the first document is connected. Host code creates one
worker runtime and then opens one provider per product ID. `runtime.parseProductId(input)` validates and normalizes
through the already loaded Rust worker and answers the id the host's stack serves the name under. It returns the same
`ProductId` branded string exported by `@parity/truapi`, so IDs remain ordinary strings in memory and across worker
messages.

## Example — Node (worker thread)

For a host with no browser, such as a CLI that pairs with the user's wallet. `createNodePairingHostRuntime` takes the
same callbacks and options as `createWebWorkerPairingHostRuntime` and returns the same runtime; the core runs in a
`node:worker_threads` thread and its WASM is read from disk.

```ts
import { createClient, createTransport } from "@parity/truapi";
import { createNodePairingHostRuntime, createHeadlessHostCallbacks } from "@parity/truapi-host/node";

const runtime = await createNodePairingHostRuntime(
  createHeadlessHostCallbacks({
    coreStorage, // persists the paired session; files on disk for a CLI
    chain, // opens a JSON-RPC WebSocket per genesis hash
    auth: { authStateChanged: (state) => state.tag === "Pairing" && showQr(state.value.deeplink) },
    productStorage,
    servedChains, // genesis hashes `chain` can reach
    userConfirmation, // the user's answer to reviews, e.g. a CLI prompt
    permissions,
  }),
  { hostConfig },
);
const productId = await runtime.parseProductId("my-cli.dot");
const client = createClient(createTransport(await runtime.createProvider({ productId })));
await client.account.requestLogin({});
```

`createHeadlessHostCallbacks` fills in what a host without a screen cannot do: navigation and push notifications reject,
and theme, locale and preimage lookup answer with fixed values. Every chain builds V4 transactions unless the host
passes `extrinsicVersion` with the chains it builds as V5. The host still passes `userConfirmation` and `permissions`,
because they are the user's answers: `getAccount` asks to disclose the product subtree, and `signRaw` asks for the
`ChainSubmit` permission and a signing review. A CLI asks at its prompt. A host with a UI passes the full callback set
instead, exactly as on the web.

`./node` loads the production bundle, which has no signing host, so it runs pairing hosts only: `role: "signing"` is
refused.

Call `runtime.dispose()` when done: the core's thread keeps the process alive until then. Install the package rather
than bundling `./node` into a single file, since the worker thread and the WASM are loaded from files beside it.

## Session lifecycle

The core owns the session; the host owns persistence. At boot the core restores the `AuthSession` slot on its own and
reports the outcome through the `auth` callback, `Disconnected` included, so a host waits for the first
`authStateChanged` instead of treating silence as "signed out". Every transition below reports the resulting `AuthState`
the same way.

The core records the time a session was paired in the `SessionTimes` slot. Back it with the same store as `AuthSession`,
shared the same way. When the core restores the session in the `AuthSession` slot, at boot and whenever the session
store changes, it drops a session paired 30 days ago or more, with its automatic-signing and allowance grants, and
reports `Disconnected`. Its `ProductSubtree` slots for products not opened since launch stay, as for any session the
core clears, and removing them is the host's job, so a session that expires at boot leaves all of them. A session stored
without times is kept, and its 30 days start at that restore. A session given to `activateExternalSession` is the host's
to expire. Once a login commits, or a stored session is restored, the core deletes the `PairingDeviceIdentity` slot,
since the session holds the same keys.

After a restore, and once an hour while a session is selected, the core asks the signing host to move a session whose
keys last changed more than a day ago to new keys. Until the signing host answers, the new keys wait in the
`PendingSessionRotation` slot. Back it with the same store as `AuthSession`, shared the same way, so every instance
finishes the same change. Once answered, the core stores the session on its new keys, with the 30-day lifetime that runs
from the original pairing and its allowance and automatic-signing grants, and restores it; product subtree keys are
fetched again. A signing host that refuses the change, or cannot decode the request, leaves the session on its keys
until the next restore asks again. A signing host that served another change of the same keys first ends the session,
unless within a minute the store holds the session on other keys, as it does when another instance made that change.

A signing host records every allowance registration that reaches the chain in the `UndeliveredGrants` slot, and clears
the record once a request that was granted the resource ends with its answer on the way to the product, so a request
withdrawn or failed after its registration landed is served from that registration next time. Back it with the same
store as `AuthSession`, shared the same way, so every instance serves the same debt.

| Runtime method                  | Use it to                                                                    |
| ------------------------------- | ---------------------------------------------------------------------------- |
| `activateStoredSession()`       | Await the restore of the `AuthSession` slot before opening providers.        |
| `activateExternalSession(blob)` | Install a session the host holds itself, without writing it to core storage. |
| `notifySessionStoreChanged()`   | Tell the core the persisted blob may have changed; it re-reads it.           |
| `disconnectSession()`           | Log out: clears the session and notifies the peer.                           |
| `resetSessionState()`           | Drop the local session without notifying the peer.                           |

The boot order is create the runtime, restore, then open providers:

```ts
const runtime = await createWebWorkerPairingHostRuntime(new HostWorker(), callbacks, { hostConfig });

// Resolves once product frames may use the restored session; rejects when
// there was nothing to restore, or the slot changed while it was read. After
// such a change the session stays selected if the slot still holds it, and
// another origin's sign-in comes up with its change notification.
await runtime.activateStoredSession().catch(() => {});

const provider = await runtime.createProvider({ productId: await runtime.parseProductId("first.dot") });
```

### Statement-store traffic of the host's own

A host that runs its own statement-store traffic — P2P chat, device sync — signs with the account its device advertises
in the pairing QR. The paired wallet registers that account's statement-store allowance while answering the handshake,
so it is the only account whose statements the network accepts from this host. A locally minted key gets no allowance,
and every submission fails with `no allowance set for account`.

| Value                                    | Where                                  |
| ---------------------------------------- | -------------------------------------- |
| `SessionUiInfo.deviceStatementAccountId` | On every `AuthState.Connected`         |
| `getDeviceStatementKey()`                | Runtime method, 64-byte sr25519 secret |
| `SessionUiInfo.deviceEncPublicKey`       | On every `AuthState.Connected`         |
| `getDeviceEncryptionKey()`               | Runtime method, 32-byte X25519 secret  |

Peers are told to address that same account, so it is also what a host derives its own statement topics from. The wallet
announces the account and the encryption public key together as this device, so contacts encrypt to that key: decrypt
and encrypt with `getDeviceEncryptionKey()`, not a key of the host's own. All four are `undefined` without an active
session, and both keys are rotated per login: read them from the current session rather than caching them across
sign-ins. The paired wallet device's own encryption key is `SessionUiInfo.peerDeviceEncPublicKey`.

## Worker lifecycle

The first claim for a product asks the Rust manager to start its worker. Supply a
`workerEngine` when constructing a host runtime that runs product workers. The engine
receives one attempt for each start. The page chooses how to load the module and
connects its channel to the provider opened for that attempt.

```ts
const runtime = await createWebWorkerPairingHostRuntime(new HostWorker(), callbacks, {
  hostConfig,
  workerEngine: {
    start(attempt) {
      const worker = createProductWorker(attempt.productId);
      void attempt.openExecution()
        .then(provider => worker.start(provider))
        .then(() => attempt.moduleStarted(), error => attempt.failed(String(error)));
      return { stop: () => worker.dispose() };
    },
  },
});
```

In this example the embedding host's `createProductWorker` allocates a worker. Its
`start` connects the provider and resolves when the entry module has started. Return
a launch handle immediately so the manager can call `stop()` during startup or after
the module has started. `dispose()` cancels the startup work and releases this worker.
Report any later worker failure with `attempt.failed(reason)`.

The product handshake establishes the live connection. The core retries a failed attempt
while the product is claimed. On the third consecutive failure in a streak it calls the
host’s optional `callbacks.workerCrashing(productId, crashes)`.

Direct Wasm integrations return the launch handle from `startWorker(attempt)` and open
the frame channel with `attempt.openExecution(callbacks)`. A direct Wasm claim's
`waitForExecution(listener)` delivers at most one `"running"` execution, then
`"finished"`. Free the returned observation to cancel the wait. An already released
claim returns no observation.

Take a claim with `await runtime.claimWorker(productId)`. An unserved product returns
`undefined`. Call `claim.release()` when the consumer is finished.
Use `await claim.waitForExecution()` to get the next ready execution. It resolves to
`undefined` if the claim is released or the runtime closes while waiting.

Use `for await (const state of runtime.workerExecutionState(productId))` to observe the
current state and subsequent changes. Leaving the loop ends that observation. A running
state carries `state.execution`. Reload preserves the claim and closes the old execution.
The next running state carries the replacement execution. The last release returns the
product to idle.

## Debugging (dev-only)

The worker can stream every product↔core wire frame to the wire debugger. It is off by default and the embedding host
decides; the product needs no changes. Two conditions must **both** hold or nothing dials and the core installs no tap:

1. **The host page is a dev build.** The dial sits behind a hard `import.meta.env.DEV` gate, which bundlers replace with
   a boolean literal: in a production bundle that gate is false, so no option can turn the tap on. A production build
   that shows no frames is this gate, not a broken debugger. `NODE_ENV=development` is what opens the gate under Vite.
2. **A `ws://` loopback URL reaches the runtime**, from one of two places. The host's own value wins over the build's,
   so the build's is a default and never an override:

   ```ts
   // 1. the host passes it, the normal path, where the host stays in control
   await createWebWorkerPairingHostRuntime(worker, callbacks, {
     hostConfig,
     debugger: "ws://127.0.0.1:9231", // null or "" refuses the dial outright
   });
   ```

   ```bash
   # 2. or compile a default in, which is what a local stack does: every
   #    browser profile that opens the build dials, with nothing to switch on
   VITE_TRUAPI_DEBUGGER_URL=ws://127.0.0.1:9231 vite build
   ```

   Passing `null` or `""` is how a host refuses the dial even when the build carries one; omitting the field takes the
   build's value.

   While a dial is live the host shows a small fixed-position badge naming every endpoint frames are going to, so a tap
   left on from an earlier session is visible rather than buried in a console line. Pass `debuggerIndicator: false` to
   suppress it, and only when the host renders its own signal, since the point is that a host streaming frames is never
   silent about it. One runtime suppressing the badge leaves another runtime's badge alone.

   The dial is resolved once, when the runtime is created, and cannot be changed from the page afterwards, so whether
   this session is observed is a property of the build and the host, not of anything typed into a console later.

Run the debugger at the other end (`@parity/truapi-debugger`, `npm run serve`, `127.0.0.1:9231`). On the next runtime
boot the worker dials that URL and (via the Rust core's `DebugSink` tap) sends each frame as
`{ channelId, dir, frame }`.

The URL must be `ws://` on a loopback host. Anything else — `wss://`, `http://`, a LAN or public address, a non-loopback
hostname — yields an inert link and a `wire debugger URL rejected` console warning; there is no certificate or `wss`
path. Prefer the literal `127.0.0.1` over `localhost`: `localhost` passes the gate, but it resolves `::1` first on macOS
while the debugger binds `127.0.0.1` alone, so the same URL handed to a native host (`truapi`'s `WsDebugSink` dials the
first resolved address) silently never connects.

The debugger owns all decoding and decodes every frame it can, including signing and payment payloads; its safety is the
dev-build gate above, not redaction. See `js/packages/truapi-debugger/README.md` for the tap, the envelope, and the
host-dials-debugger topology.

## Publishing

This package is published by the root `Release` workflow through `paritytech/npm_publish_automation`. Do not run
`npm publish` locally. Cut a `release:` PR with a changeset for `@parity/truapi-host`; the workflow builds the generated
host bindings, the browser WASM bundle, packs the tarball, and publishes it when the `@parity/truapi-host@<version>` tag
does not already exist.

## Architecture

```text
JS host code
  protocol handlers / typed callbacks
  (types from @parity/truapi-host)
       |
       v
createWebWorkerPairingHostRuntime
  shared worker runtime: pairing session, chain runtime, WASM instance
       |
       +-- createProvider({ productId }) -> product core / WireProvider
       |
       +-- createProvider({ productId }) -> product core / WireProvider
```
