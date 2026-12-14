<!--
Copyright 2026 Parity Technologies (UK) Ltd.
SPDX-License-Identifier: MIT
-->

# @parity/terminal-host

Terminal host for the TrUAPI Rust/WASM core
([`@parity/truapi-host`](https://www.npmjs.com/package/@parity/truapi-host)).

A **host** is the platform half of a TrUAPI deployment: it implements the
core's platform-callback surface and owns the user-facing side. dotli's web
host answers the core with modals, localStorage, and a Web Worker. This
package is its **terminal peer**: a QR in the terminal for pairing, readline
confirm prompts, owner-only (0600) file storage, pooled WebSocket chain
connections, and the core running in-process via `initSync`. Neither host
depends on the other. Both depend directly on `@parity/truapi-host`.

```
                @parity/truapi-host   (Rust -> WASM host engine)
                    ▲                            ▲
     browser impls  │                            │  terminal impls
   dotli web host (packages/ui)         @parity/terminal-host (this package)
   modals, localStorage, Worker         QR, prompts, files, in-process
```

An embedding CLI app **is its own host**: it supplies its identity
(`host: {name, icon, version}`), the wallet deeplink scheme, the Trinity
stack it runs, the chains it serves, and which of them build V5
transactions. Nothing here is dotli- or network-specific.

## Usage

```ts
import { homedir } from "node:os";
import { join } from "node:path";
import { createTerminalHost } from "@parity/terminal-host";
import { createClient, createTransport } from "@parity/truapi";

const host = await createTerminalHost({
  host: { name: "my-cli", version: "1.0.0" },
  pairing: { deeplinkScheme: "polkadotapp" },
  // The stack's link and the signed descriptor the app bundles.
  stack: { pointer: "polkadotapp://stack?key=0x…&url=…", descriptor },
  chains: { "0x…": { name: "Asset Hub", rpc: "wss://…" } },
  // People and Asset Hub: the core builds its allowance, PGAS and dotNS
  // extrinsics only as V5.
  extensionVersions: {
    chains: [{ genesisHash: "0x…", extensionVersion: 1 }],
  },
  storageDir: join(homedir(), ".my-cli", "truapi"),
});

// The core serves the product under the stack's TLD: `product.productId`
// is "my-app.paseo" on the Paseo stacks, and its accounts, storage and
// permissions key on that id.
const product = host.createProduct({ productId: "my-app.dot" });
const client = createClient(createTransport(product.provider));

// Drive login from the product side. The host renders the QR, the
// silent ~20s "Authenticating" window, and the session identity.
await client.account.requestLogin({ reason: "sign in to my-cli" });
```

`examples/pair.ts` is the runnable version (network and phone required).

### Keeping the stack current

The core starts from the bundled descriptor and takes a newer one only
through `fetchStackDescriptor`, which `TerminalHostConfig` passes to it along with
`stackChanged`. Without a fetcher, a chain of the stack that restarts from
genesis stays unreachable until the app ships a build with the new
descriptor. `StackCallbacks` in `@parity/truapi-host` documents both.

### Wiring into `@parity/product-sdk-*`: via a TEST seam, knowingly

A product stack built on `@parity/product-sdk-host` reaches this host through
`setTruApiClient` from `@parity/product-sdk-host/testing`:

```ts
import { setTruApiClient } from "@parity/product-sdk-host/testing";
setTruApiClient(createClient(createTransport(product.provider)));
```

That entry point is **documented as test-only** upstream ("silently reroutes
every host accessor"). It is the only injection point that exists today. This
package uses it knowingly, and the supported seam should be shaped by real
consumers like this one before it is proposed upstream. Track the caveat, do
not hide it.

### papi consumers MUST wrap their provider

If the product side drives chains through polkadot-api over the core's
host-mediated provider, wrap it:

```ts
import { serializeOperationStarts } from "@parity/terminal-host";
const provider = serializeOperationStarts(rawProviderOverTheCore);
```

The chain-head relay can deliver an operation's events **before** the
start-response that names its `operationId`. papi drops such events silently
and the read never settles (measured: hung 3 runs in 6, with a 155-request
retry storm; 6/6 clean with the shim). This is load-bearing, not defensive.

### Prompting inside embedded contexts (git remote helpers)

A remote helper's stdin and stdout belong to git: stdout carries the helper
protocol and stdin delivers git's commands, not keystrokes. Pass
`input: "tty"` and each prompt opens the controlling terminal instead, the
same way ssh, sudo and git itself ask:

```ts
const presenter = createTerminalPresenter({ input: "tty" });
```

Progress and prompt text still render on stderr, which git forwards to the
user's terminal. The question and answer go through `/dev/tty`, opened per
prompt and released after. Without a controlling terminal (CI, daemons)
nothing is approved, as in every other case where the host cannot ask.

## What the host owns beyond the callbacks

Each of these is a measured finding against the core, not a guess:

- **Pairing presentation.** The deeplink arrives via `AuthState.Pairing`
  before any socket opens, so the QR renders instantly and offline.
- **The silent `Authenticating` window.** The People-chain statement
  round-trip runs ~20s with no callback in between. The presenter shows
  elapsed progress so the host does not look hung.
- **Clearing product storage on logout.** Core product-storage keys are
  scoped by product id, NOT by account, so the next identity would inherit the
  previous one's data. `disconnectSession()` clears the store, and a
  different identity connecting clears it as a crash-safe backstop.
- **Pooling chain connections.** The core opens a socket per need (three
  People-chain sockets during pairing alone). The pool shares sockets per
  genesis hash with per-lease id rewriting, capped leases per socket (default
  2, below substrate's per-connection `chainHead_v1_follow` limit), and
  strictly order-preserving delivery.
- **Parked `theme`/`preimage` streams.** Both are emit-once-then-stay-open
  subscriptions. Returning early reads as end-of-stream to the core.
- **Translating the SSO timeout.** A wallet that never answers yields a bare
  `TxError` after ~180s with no message. `explainProductError` turns it into
  "no response from your phone" guidance. The core's own diagnosis is only a
  `tracing` warning, which is why `logLevel` defaults to `warn`.

## Security model: where authority lives, per review kind

`confirmUserAction` prompts are **deliberately modest**. The host cannot
decode what it approves: `CreateTransaction` carries opaque `callData`. A
prompt that pretended to summarize
undecodable bytes would be a false trust surface. What the prompt states is
the action kind and the typed metadata the host actually knows (account,
chain, sizes, the watermark discriminant of `SignRaw`).

Two kinds of prompt differ in where the real decision happens:

- **Wallet-verified reviews** (`SignRaw`, `SignPayload`, `CreateTransaction`,
  `SignVrf`, `StatementStoreProductSign`, allocations): the paired wallet
  decodes and displays the authoritative content before signing, so the
  terminal prompt is a local pre-confirmation and defers to the phone. The
  core raises no terminal prompt when a product signs with its own account;
  the phone still reviews it.
- **Locally-final permissions** (`PreimageSubmit`): Bulletin uploads raise
  no review of their own. The `PreimageSubmit` permission authorizes them,
  `AllowAlways` for every upload and `AllowOnce` for one. The core signs
  each upload with the app's Bulletin allowance key, so the phone sees only
  that allowance being set up or renewed, never the uploads. Answering that
  permission at the terminal IS the decision.

Consequences to accept knowingly:

- **Authority originates on the wallet, always.** The core exposes no local
  keypair API. A signature either round-trips to the paired phone, or runs
  under a scoped capability a human approved on that phone earlier (the
  app's Bulletin allowance). With no wallet ever paired, nothing signs,
  so there is no from-scratch CI path.
- **Non-interactive terminals approve nothing.** When stdin is not a TTY or
  no controlling terminal exists, even with `defaultYes` set, reviews are
  denied and permission prompts are left unanswered: the core stores
  nothing, and the app may ask again on the next run.
- **Permission answers last.** At a permission prompt `o` or `y` allows
  once, `a` always and `n` never, and a bare Enter allows once under
  `defaultYes`. The core keeps "always" and "never", and this host offers no
  way to undo either short of removing its storage directory. Any other
  answer stores nothing. A presenter that answers only yes/no can do
  neither: its yes allows once and its no stores nothing.

## Known seams (candidate upstream asks for `@parity/truapi-host`)

- The typed-to-raw adapter (`createWasmRawCallbacks`) is not in the package's
  exports map. It is reached by **file URL** relative to the exported wasm
  path (`src/wasm.ts`).
- `@parity/truapi-host/node` runs the same core in a `worker_threads`
  thread behind `createProvider`. This package keeps the core on the calling
  thread, instantiated with `initSync` from bytes, and so still needs the
  raw runtime and the adapter.

## Versioning and releases

The package is versioned with changesets like the repo's other `@parity`
packages, starting at 0.1.0. It is not published yet:
`.github/workflows/release.yml` has no entry for it, and no CI job runs its
tests. See `CHANGELOG.md`.
