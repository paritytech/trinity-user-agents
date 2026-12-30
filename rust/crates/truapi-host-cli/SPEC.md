# TrUAPI Headless Host CLI v0.1 specification

- Status: as-built behavior reference
- Binary: `truapi-host`
- Implementation: `rust/crates/truapi-host-cli/`
- Protocol implementation: `truapi`

This document specifies the first complete version of the native headless
TrUAPI host CLI. It was derived from the Rust and TypeScript implementation,
the test suite, the checked-in compatibility reports, and observed runs of both
host roles.

The crate [README](README.md) is the user guide. This document is the complete
behavioral and engineering reference. It describes what v0.1 does, including
its operational limits; it does not contain a roadmap or requirements for
unimplemented features.

## 1. Purpose and scope

`truapi-host` runs real TrUAPI host roles without a browser UI, desktop shell,
phone automation service, or external signing bot. It is intended for:

- local product development;
- protocol and host diagnosis;
- direct signing-host tests;
- paired end-to-end tests; and
- generation of CLI host compatibility reports.

It embeds the real `truapi` dispatcher and host logic. Product scripts
use the public `@parity/truapi` client and exchange the same SCALE protocol
messages as a product connected to another host.

The CLI replaces the platform/operating-system seam with native implementations
for persistence, chain RPC, approvals, notifications, navigation, theme, and
terminal presentation. It also owns account onboarding, process orchestration,
the product-frame WebSocket bridge, and the Bun script runner.

It is local test infrastructure, not:

- a production wallet or secure custody product;
- a general-purpose mnemonic manager;
- a mock protocol server;
- a replacement for dot.li or Polkadot Desktop;
- a Chat, Coin Payment, or Payment backend; or
- an arbitrary-network RPC proxy.

## 2. Roles and runtime topologies

### 2.1 Pairing host

The pairing host is seedless and product-facing:

```text
product script or client
       │
       │ TrUAPI SCALE frames over WebSocket
       ▼
pairing-host
       │
       │ People-chain Statement Store / SSO
       ▼
signing-host
       │
       └── wallet entropy, product accounts, signing, aliases, proofs
```

The pairing host:

- serves product connections;
- starts SSO login and emits a `polkadotapp://pair?...` deeplink whose
  handshake names its stack when the stack has a link;
- persists the paired session and product state;
- receives a root entropy source from the signing host;
- delegates signing and other authority operations over SSO; and
- can run scripts before, during, or after pairing.

It never stores the signing host's raw mnemonic or raw root entropy.

### 2.2 Direct signing host

The signing host can also be product-facing:

```text
product script or client
       │
       │ TrUAPI SCALE frames over WebSocket
       ▼
signing-host
       │
       ├── local wallet entropy and product authority
       ├── People-chain Statement Store
       └── Bulletin and optional product-chain RPC
```

This path is used for focused diagnosis without SSO. It uses the same Rust
signing, account, entropy, Statement Store, Bulletin, and product runtime logic
as the paired path.

### 2.3 Ownership boundaries

`truapi` owns:

- protocol dispatch and SCALE encoding;
- product and role semantics;
- product-account derivation;
- signing and transaction construction;
- product-scoped entropy derivation;
- Ring-VRF aliases and proofs;
- SSO request/response encoding and transport;
- Statement Store proof, submission, and allowance logic;
- Bulletin preimage submission and resource allocation;
- subscriptions and runtime errors; and
- typed unavailable behavior for unsupported services.

`truapi-host-cli` owns:

- argument and slash-command parsing;
- the built-in networks (`paseo-next-v2`, `previewnet`, `pcf-devnet`) and `--stack`;
- local signer selection and onboarding;
- local persistence and account-store locking;
- approvals and `--auto-accept`;
- the terminal UI and plain output;
- local pairing QR acquisition;
- product-frame WebSocket listening;
- session and product switching;
- child editor and Bun processes; and
- CLI-specific diagnostics.

Product scripts own:

- the TrUAPI calls under test;
- assertions over typed results;
- test output; and
- success or failure through normal completion or a thrown error.

## 3. Build, installation, and runtime dependencies

### 3.1 Build

From the repository root:

```sh
make headless
```

This builds:

- the Rust `truapi-host` binary; and
- the generated `@parity/truapi` TypeScript client used by the script runner.

The direct Cargo equivalent for the binary is:

```sh
cargo build -p truapi-host-cli
```

### 3.2 Installation

The published route is the installer script, which needs no Rust toolchain:

```sh
curl -fsSL https://raw.githubusercontent.com/paritytech/trinity-user-agents/main/scripts/truapi-host-installer.sh | bash
```

It resolves the current stable version from the `truapi-host-cli-stable`
release pointer, downloads the archive for the detected target
(`aarch64-apple-darwin`, `x86_64-unknown-linux-musl` or
`aarch64-unknown-linux-musl`), verifies its SHA-256, and lays out:

```
$XDG_DATA_HOME/truapi-host/versions/<version>/truapi-host
$XDG_DATA_HOME/truapi-host/versions/<version>/runner.js
$XDG_DATA_HOME/truapi-host/versions/<version>/script-types.d.ts
$XDG_DATA_HOME/truapi-host/current -> versions/<version>
~/.local/bin/truapi-host -> $XDG_DATA_HOME/truapi-host/current/truapi-host
```

`TRUAPI_HOST_VERSION`, `TRUAPI_HOST_INSTALL_DIR` and `TRUAPI_HOST_BIN_DIR`
override the version, the version store and the `PATH` directory.

The source route:

```sh
make headless install
```

The `install` target depends on `headless` and runs:

```sh
cargo install \
  --path rust/crates/truapi-host-cli \
  --bin truapi-host \
  --locked \
  --force
```

### 3.3 Runtime dependencies

Host-only commands need the installed Rust binary. Product scripts additionally
need `bun` on `PATH`, plus a runner (see below). A source build also needs the
repository's generated `@parity/truapi` TypeScript sources. Dev uses an existing
browser and the container bundle generated by `make headless` or `make cli-runner`.

The runner is resolved in this order: `TRUAPI_HOST_RUNNER`, then `runner.js`
next to the running binary, then `js/runner.ts` in the source checkout
(compiled from `CARGO_MANIFEST_DIR`). A managed version with a missing runner
fails instead of falling back to source code. After an update moves `current`,
the running binary continues using the runner from its own version directory.

A release archive ships `runner.js` and `script-types.d.ts` beside the binary.
The runner has `@parity/truapi` and the shared web API permission checks bundled
in, and the declaration file contains the matching generated client and
injected-global types, so an installed copy runs product scripts with no source
tree. New projects install their own SDK and editor dependencies. A source build
has no runner bundle and falls back to the checkout copies, whose relative
`@parity/truapi` import means the runner only works from a built tree.

The archive also ships `sandbox-assets/container.js` for dev. Source dev reads
that asset from `target/dist/sandbox-assets`; installed dev reads it beside the
runner. Scripts require neither browser assets nor a browser installation.

A `TRUAPI_HOST_RUNNER` override must provide a compatible
`script-types.d.ts` beside the selected runner when bare `/script` needs to
create an editor project.

Bun executes both the runner and the user script.

The binary has `--help` and `--version`.

### 3.4 Self-update

An install laid out by §3.2 keeps itself current. Every command except
`update` and `stack`, which runs inside builds and publish jobs, spawns a
background check that:

1. does nothing unless the running executable resolves inside
   `<root>/versions/`, so a `cargo install` copy or a source build is never
   modified;
2. does nothing when `TRUAPI_HOST_NO_UPDATE` is set;
3. takes a non-blocking `<root>/update.lock`, and gives up if another process
   holds it;
4. does nothing if `<root>/update-check.json` records a check within the last
   four hours, and records the attempt *before* the network request so an
   unreachable release host is not retried on every invocation;
5. reads the published version from the `truapi-host-cli-stable` pointer and
   stops when `current` already selects it;
6. downloads the archive and its `.sha256`, refuses a digest mismatch, unpacks
   into `versions/<version>`, and renames a new symlink over `current`.

The running process is never replaced. A new version takes effect on the next
run, and the CLI logs one line when one is waiting. Versions other than the
running one and the active one are pruned.

The check runs alongside the command rather than delaying it, and the process
waits for it before exiting, so even a one-shot command completes the download
it started. A download in progress is announced, because an otherwise quick
command would seem to hang. That wait is bounded at 150 seconds, so a stalled
network cannot hold the CLI open; a download cut short leaves only a
`versions/.<version>.incoming` directory that the next attempt removes.

`truapi-host update` performs the same work synchronously, ignores the
four-hour throttle, and reports the outcome on stdout.

A binary outside that layout logs one line at startup naming itself a local
build and giving the installer command, because it never updates and is
otherwise indistinguishable from a managed install that is up to date.

The two routes shadow each other depending on `PATH` order, so each clears the
other: the installer removes a `cargo install` copy (via `cargo uninstall
truapi-host-cli`, falling back to deleting `$CARGO_HOME/bin/truapi-host`), and
`make headless install` runs the installer's `--uninstall` first. `--uninstall`
removes the version store and the `PATH` symlink, and only removes that symlink
when it points inside the version store.

## 4. Top-level command line

```text
truapi-host [--log-level <level>] [--debugger <url>] [--chain-backend <backend>] <command>
```

Commands:

| Command | Purpose |
| --- | --- |
| `pairing-host` | Run the seedless product-facing host. |
| `dev` | Run a development command against a loopback signing host and browser bridge. |
| `signing-host` | Run the wallet-local signing host. |
| `identity-check` | Probe dotNS identity records on Asset Hub for a mnemonic. |
| `register-name` | Register a full-person username via `DotnsGateway.register_name`. |
| `alloc-check` | Inspect or submit Statement Store allowance registration. |
| `pgas-check` | Inspect or submit an Asset Hub PGAS allowance claim. |
| `attest` | Attest a given mnemonic's identity, wait for its ring membership, and print it as JSON. |
| `network-check` | Resolve the network and print its routing as JSON, without contacting a chain. |
| `stack` | Create, publish, check and bundle Trinity stack descriptors (section 6.7). |
| `materials` | Resolve a card face's materials as a phone would (section 6.8). |

### 4.1 Global logging option

`--log-level` accepts:

- `error`
- `warn`
- `info`
- `debug`
- `trace`

The option is global and is accepted before or after a subcommand.
`TRUAPI_HOST_LOG` supplies the same per-process override. Without either, the
CLI restores the level saved by `/log` under `<base-path>/v2`, then falls
back to `info`. Command-line and environment overrides do not rewrite the saved
level.

If `RUST_LOG` contains a valid tracing filter, it takes precedence at startup
and the status bar shows its trimmed value. The interactive `/log` command
atomically saves the selected CLI level, replaces the active filter, and
updates the status bar to that level.

### 4.2 Global wire-debugger option

`--debugger <url>` streams every product frame to a wire debugger at a loopback
`ws://` address. `TRUAPI_DEBUGGER_URL` supplies the same value; clap resolves an
explicit flag over it.

The option is global, but only `pairing-host`, `dev` and `signing-host` resolve
it: the remaining commands emit no frames and open no sink. Resolution happens
before the frame listener binds, so a URL that is not `ws://` on `127.0.0.1`,
`localhost` or `[::1]` fails startup. A reachable debugger is not required, since
the sink dials lazily and reconnects.

Each of those three commands reports the outcome once, as a lifecycle event
rather than a log line: `Streaming wire frames to a debugger` with the endpoint
and the switch clap read it from, or `Wire debugger off`.

Each accepted connection gets its own channel id, `<product-id>#<n>`, so
concurrent peers under one host do not share a trace key.

### 4.3 Global chain-backend option

`--chain-backend <rpc|light-client>` selects how chains are reached, `rpc` by
default (§14.3). `TRUAPI_CHAIN_BACKEND` supplies the same value; clap resolves an
explicit flag over it. The option is global. A stack whose descriptor names no
light spec for a chain the light client runs fails when the command resolves
its network, before it starts.

### 4.4 Global stack option

`--stack <descriptor URL | stack link | file>` runs a command against a Trinity
stack instead of a built-in network (§14.1). `HOST_CLI_STACK` supplies the same
value when the flag is absent, and a blank value is unset. The option is global.
`stack` and `update` do not run against it, but still refuse it next to
`--network`.

`--allow-reserved-values` lets that stack name Polkadot's genesis hashes or the
`dot` TLD, as a fork of Polkadot does (§14.1). `HOST_CLI_ALLOW_RESERVED_VALUES`
sets it when the flag is absent. It is refused without a stack, for a `--stack`
that is a built-in network, which has its own policy, and for a stack that
names neither. The error names the flag or the variable, whichever set it.

### 4.5 Global network option

`--network <paseo-next-v2|previewnet|pcf-devnet>` selects the built-in network
every command that resolves one runs against, `paseo-next-v2` when neither it
nor a stack is given (§14.1). Combined with `--stack` or a non-blank
`HOST_CLI_STACK` it fails at startup, for every command, on whichever side of
the subcommand each is given. The option is global, so it is accepted before or
after the subcommand.

## 5. `pairing-host`

```text
truapi-host pairing-host [options]
```

| Option | Default | Behavior |
| --- | --- | --- |
| `--script <path>` | none | Run one JS/TS product script and exit with its status. |
| `--product-id <id>` | `headless-playground.dot` | Initial product scope. |
| `--frame-listen <socket>` | none | Opt into a TCP product WebSocket listener. When omitted, use a private per-process Unix socket. Port `0` selects an available TCP port. |
| `--base-path <path>` | section 12.1 | Base directory; managed state lives under its `v2/` subdirectory. |
| `--auto-accept` | off | Approve platform confirmations automatically. |

Without `--script`, both stdin and stdout must be terminals. The command enters
the full-screen terminal UI and remains active until `/quit`, idle Ctrl-C, or
terminal input ends.

With `--script`, the command:

1. builds the pairing runtime;
2. binds and reports the product-frame listener;
3. starts the frame accept loop;
4. starts Bun with inherited stdio;
5. keeps the host alive until Bun exits;
6. stops the accept loop; and
7. exits with the child status.

The script must call `truapi.account.requestLogin()` or the operator must use
`/login` in interactive mode to initiate pairing.

There is no pairing-host `exec` subcommand.

## 6. `signing-host`

```text
truapi-host signing-host [options] [exec '<slash-command>']
```

| Option | Default | Behavior |
| --- | --- | --- |
| `--script <path>` | none | Run one direct product script and exit with its status. |
| `--product-id <id>` | `headless-playground.dot` | Initial product scope. |
| `--deeplink <url>` | none | Answer a pairing deeplink after initialization. |
| `--mnemonic <phrase>` | none | Use raw BIP-39 entropy as an ephemeral local signer. |
| `--account <name>` | none | Use one named account from the default account store. |
| `--session <name>` | remembered session | Select an exact username or the newest local session for a username base; restore or provision at interactive startup. In `exec`, select the command's session. |
| `--reserved-username <label>` | none | Full-person base name a newly created auto account reserves on dotNS alongside its lite username (§12.3). |
| `--base-path <path>` | section 12.1 | Base directory; managed state lives under its `v2/` subdirectory. |
| `--frame-listen <socket>` | none | Opt into a TCP product WebSocket listener. When omitted, use a private per-process Unix socket. Port `0` is allowed. |
| `--auto-accept` | off | Approve platform confirmations automatically. |
| `--serve` | off | Run without a terminal UI, restore every paired host saved for the selected managed session, and stay up until stopped. |

`HOST_CLI_SIGNER_MNEMONIC` supplies `--mnemonic` when the option is omitted.

### 6.1 Argument conflicts

The CLI rejects these combinations with invocation status `2` before runtime
startup:

- `--script` with `exec`;
- `--serve` with `--script` or `exec`;
- `--mnemonic` with `--account`;
- `--mnemonic` with `--session`;
- `--mnemonic` with `--reserved-username`;
- `--account` with `--session`;
- `--account` with `--reserved-username`; and
- a `--reserved-username` that is not a full-person base label (lowercase ASCII
  letters only, 6 to 32 bytes).

The same conflicts apply when the mnemonic came from
`HOST_CLI_SIGNER_MNEMONIC`.

An explicit session name is validated before startup. Empty strings are treated
as absent after trimming.

### 6.2 Interactive mode

When `--script`, `--serve`, and `exec` are all absent, stdin and stdout must be
terminals. The signing host:

1. resolves the selected session and any locally cached signer;
2. creates the signing runtime;
3. activates a cached signer without a network onboarding round trip;
4. binds and reports the product-frame listener;
5. restores a responder for every paired host saved in the selected managed
   session when its signer is ready;
6. runs `--deeplink` as a `/pair` operation when supplied, otherwise restores or
   provisions an explicitly named `--session`; and
7. enters the command loop.

The startup operation runs through the interactive operation loop, with progress,
cancellation, and error reporting. Pairing prepares the selected signer itself;
cancelling startup does not queue another attempt.

Signer provisioning is otherwise lazy. Starting the UI without `--session`,
using `/help`, using `/product`, or inspecting sessions does not create a new account.

### 6.3 One-shot `--script`

The host binds its product listener, optionally starts a background responder
for the explicitly supplied `--deeplink`, ensures and activates a signer, runs
Bun with inherited stdio, stops that responder after the script, and exits with
the child status. It does not restore saved responders.

### 6.4 `signing-host exec`

```sh
truapi-host signing-host [parent options] exec '<slash-command>'
```

`exec`:

- parses exactly one slash command;
- starts the same signing runtime and product-frame listener;
- does not enter raw mode or the alternate screen;
- writes human output to normal stdout/stderr;
- optionally runs `--deeplink` in the background for the command lifetime;
- does not restore saved responders;
- stops the explicitly started responder when the command completes; and
- exits after the command.

Parent options must appear before `exec`.

`--session` selects the command's context without provisioning by itself.
Inspection, listing, help, and clearing stay local. `exec '/session <name>'`
explicitly restores or provisions that signer, including an unfinished current
session. An explicit `--deeplink` still performs its requested pairing operation.

For example:

```sh
truapi-host signing-host --session alice.01 exec '/devices'
truapi-host signing-host --session alice.01 exec '/devices --list'
truapi-host signing-host --session alice.01 exec '/devices --remove 0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'
truapi-host signing-host --session alice.01 exec '/devices --remove 0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef --force'
```

`exec '/script'` needs a TTY because it opens an editor. In non-TTY execution,
use `exec '/script <path>'` instead. `/copy` and `/approval` are unavailable.
`/clear` and `/quit` are successful no-ops in one-shot mode.

`exec '/devices'` and `exec '/devices --list'` inspect the selected session's
saved pairings without starting their responders. `exec '/devices --remove
<statement-account-id>'` is an explicit removal and does not ask for another
confirmation. It submits `Disconnected` directly and removes local state only
after the statement store accepts it. Appending `--force` still attempts that
submission, but warns and continues with local cleanup if it fails.

### 6.5 `--serve`

`--serve` needs no TTY. It ensures and activates the signer, restores every
paired host saved for the selected managed session, optionally adds the host
from `--deeplink`, and serves product frames until Ctrl-C or external process
termination. `--auto-accept` is needed for confirmations because this mode has
no terminal prompt. An Honour sheet still prompts on the terminal when stdin is
one, and is declined otherwise (section 17.2).

### 6.6 Top-level `dev`

```sh
truapi-host dev [options] [-- <development-command>...]
```

`dev` is the plain-browser development topology built on the signing host. It
needs no TTY, ensures and activates a signer, auto-accepts confirmations except
Honour sheets (section 17.2), binds the loopback frame server and browser
bridge, then starts the wrapped command. When no command follows `--`, it
serves the host until stopped.

| Option | Default | Behavior |
| --- | --- | --- |
| `--app-port <port>` | `3000` | Port of the development server. The default product id becomes `localhost:<port>`. |
| `--port <port>` | `9955` | Loopback port for product frames and `/bootstrap.js`. A product tag using another port must change with it. |
| `--product-id <id>` | `localhost:<app-port>` | Override the product scope. |
| `--session <name>` | remembered session | Restore or create a persistent signing-host session. |
| `--mnemonic <phrase>` | none | Use a disposable testnet signer instead of the managed session. `HOST_CLI_SIGNER_MNEMONIC` supplies the same value. |
| `--base-path <path>` | section 12.1 | Base directory; managed state lives under its `v2/` subdirectory. |

The product includes a development-only blocking tag before product code:

```html
<script src="http://127.0.0.1:9955/bootstrap.js"></script>
```

The script installs the shared browser container and publishes
`window.__HOST_API_TRANSPORT__`, a frame channel the SDK builds its own client
over. SDK calls and authorization requests share one WebSocket and one Rust
execution. The container consumes `window.__truapi_localhost` during startup.
HTTP and WebSocket share the same TCP port. After a disconnect, the host
replaces the socket. Calls and subscriptions already sent fail and are not
replayed. Calls not yet sent go out on the replacement once its handshake
completes.
Production builds must omit the tag.

On Unix the wrapped command is the leader of a process group retained by the
CLI. A natural direct-launcher exit preserves its status and still cleans up
descendants. On CLI SIGINT or SIGTERM, cleanup reports status 130. Both paths
send SIGTERM to the group, wait up to five seconds while reaping the direct
child, then send SIGKILL and wait again if any group member remains. On
non-Unix platforms the CLI stops and reaps the direct child.

The first blocking bridge tag installs the shared `js/container` bundle before
application code. Existing SDKs can start without a product dependency update;
recovery through a retained client requires the updated SDK. SDK calls and
authorization requests share one WebSocket and Rust execution. `/script` imports
the same web API permission wrappers
into Bun. Dev preserves the app server URL, native assets and hot reload; no
app proxy is involved.

### 6.7 Top-level `stack`

```sh
truapi-host stack <keygen|publish|verify|bundle|chain-facts|link> [options]
```

`stack` works with Trinity stack descriptors as the
[descriptor RFC](../../../docs/rfcs/trinity-stack-descriptor.md) defines them.
Every rule comes from the `trinity-stack` crate, so the CLI accepts and refuses
the same descriptors as `@parity/trinity-stack` and the host core. Refusals
print the rule's code, such as `refused (bad-signature): ...`.

| Subcommand | Behavior |
| --- | --- |
| `keygen --out <file>` | Creates `<file>` readable by its owner only, refusing an existing file, writes a new 0x-prefixed secret key and prints its public key. |
| `publish <model> --generation <g> --out <dir>` | Renders the model as a `$v: 1` descriptor, checks it, signs it with `--signing-key-file` when given, and writes `<dir>/.well-known/trinity-stack.json`. With `--url` it checks the URL first and prints the stack's link. |
| `verify <stack> [--key <k>]` | Reads a link, URL or local file and prints a JSON report: `signed`, `envelope`, `stale`, `expired` and the `descriptor`. Exits non-zero when a rule is broken or the stack is past `expiresAt`; a stale copy only reports. |
| `verify --config <file>` | Checks a host build config together with the descriptor copy it names, `<name>.json` in the same directory, without the network. Refuses a config that is not version 1 of the format: a field the format does not define or a missing required one, a `name` outside `[a-z0-9][a-z0-9-]*`, a `link` that does not parse, a `chainIds` that gives two roles the same id, an extra genesis hash that is not 32 bytes of 0x-prefixed hex, or a `paymentAssetIds` that gives a chain `assetId` 0, which the apps keep its native token under. Then refuses what the core's `Stack::bundled` refuses for the config and copy together: a link without a key while the config allows reserved values, a copy that does not verify under the link's key when it carries one, a policy the core refuses, such as `allowed` with extra values, and a copy that names a value the policy reserves. Also refuses a config that allows reserved values for a stack naming none of Polkadot's genesis hashes or the `dot` TLD, which the core accepts but then pins to its bundled copy. Refuses a `chainIds` or `paymentAssetIds` role the copy has no chain for, and a `paymentAssetIds` under which the core would keep no payment asset, as when it leaves out the chain that runs Coinage. Refuses a copy that lacks a service a native app launches with (the DUB with a TURN service, an IPFS gateway, the dotNS content resolver or the Coinage instance), since a fresh install of that app stops at launch. Otherwise prints the same report as `verify <stack>` and fails the same way on a copy past `expiresAt`. It does not check the link's URL, which the copy does not hold. A config with the right key and a wrong URL passes, and a build that ships it fetches newer copies from that URL. |
| `bundle <stack> --key <k> --out <file> [--skip-same-projection] [--light-specs <specs>]` | Fetches and verifies a stack and writes the copy a host build ships. Without `--key` or a key in the link the stack is unsigned, which only a build that does not allow reserved values may ship. The existing `<file>` counts as the stored copy, so a lower `sequence` of a signed stack is refused as a rollback, and an expired copy is refused. A fetched copy whose `tld` differs from `<file>`'s is refused, since every derived account changes, and so is one whose `id` differs, since the CLI names the network by it, also when `<file>` was signed with another key; a `<file>` whose `tld` cannot be read is refused too. Remove `<file>` to bundle such a copy on purpose. With `--skip-same-projection`, a fetched copy that a `<file>` that verifies matches in every field the CLI or the core reads (§14.1), its light specs, `expiresAt` and `validUntil`, and every field the core pins for a stack its build allows reserved values, leaves `<file>` untouched and reports it as current, even when `sequence`, `name`, `network`, a chain's `paraId` or the `web-gateway` service differs; a copy the CLI cannot run on is always written. `scripts/update-stacks.sh` passes it. With `--light-specs`, the light specs the copy names for the relay, People, Asset Hub and Bulletin are fetched, checked against it and written to `<specs>` as a JSON object from `sha256` to spec text; a spec that is not named, cannot be fetched or fails the check writes nothing. The script passes it for each stack with a `stacks/light-specs/<name>.json`, which the binary ships (§14.3). |
| `chain-facts --config <file> --out <facts>` | Reads the chains of the stack a host build config names, from the descriptor copy next to it, and writes to `<facts>` what they say of themselves: each chain's native token and address prefix, and the payment asset's symbol and decimals and the index of the pallet that issues it. A host build ships the file beside its copy. The app takes the address prefixes only from it, and the tokens until the core has read the chains. Reads each chain over one of its RPC nodes and checks its genesis hash. An attempt fails when a chain cannot be read within 60 seconds, and the next one uses every chain's next node. After three failed attempts the command fails and leaves `<facts>` as it was. `scripts/update-stacks.sh` runs it for each config in `stacks/` and writes `stacks/chain-facts/<name>.json`. |
| `link <url> [--key <k>]` | Prints the `polkadotapp://stack` link that carries the pointer, and its QR code. |

`publish` keeps `sequence` in the `--state` file: unchanged content keeps it,
and new content raises it to the larger of the previous one plus one and the
current time in seconds. The state file is written before the descriptor, and
both writes are atomic. Keep it outside anything a wipe deletes.

Fetches refuse redirects, time out after ten seconds and read at most 1 MiB.

### 6.8 Top-level `materials`

```sh
truapi-host materials resolve <face.json> [--materials <dir>] [--metal] [--out <dir>] [--base-path <dir>]
```

`materials resolve` reads a card face as the generated client writes a renderer
tree and prints what its `Materials` nodes resolve to, with the same core a
phone uses: one `materials:` block each time that changes, with one line per node
(`node <n>: loading`, `node <n>: ready, 1 layer`, `node <n>: ready, <k> layers`
or `node <n>: plain, <reason>`). It exits once no node is loading. A material Bulletin does not
answer within 30 seconds draws plain as `NotFound`.

| Option | Behavior |
| --- | --- |
| `--materials <dir>` | Keeps each file in `<dir>` first, as a fetch from Bulletin would, printing `kept <file> 0x<id>` or `refused <file>: <reason>`. A file the database cannot save stops the command with an error. A face naming only kept materials resolves without Bulletin. |
| `--metal` | Builds Metal shaders, as iOS draws, instead of GLSL ES 3.00, as Android does. |
| `--out <dir>` | Writes each ready layer's shaders as `node<n>-layer<k>.vert` and `.frag` (or `.vertex.metal` and `.fragment.metal`), and what feeds them (uniform blocks, uniforms, textures) as `node<n>-layer<k>.txt`. |

The face is resolved on a Pocket card, the only surface that draws materials in
this release, with shaders that filter 32-bit float images themselves. Kept
materials live in their own core database under
`<base-path>/v2/<network>/materials`, apart from every signing host's, so a
later run draws them without the files or Bulletin.

## 7. Product identifiers and switching

Accepted product identifiers are:

- a name ending in `.dot` or in the TLD of the stack the host runs;
- `localhost`; or
- a string beginning with `localhost:`.

Identifiers are trimmed, Unicode-NFC normalized, and lowercased. For example,
`" Dotli.DOT "` becomes `dotli.dot`.

On a stack whose TLD is not `dot`, a name ending in `.dot` selects the same
name under the stack's TLD, because the stack's own dotNS registry resolves it:
on `paseo`, `dotli.dot` is the product `dotli.paseo`. The host shows that id,
and it is the id that scopes everything below.

Other identifiers, including an ordinary `example.com`, are rejected.

The product id scopes:

- product accounts and signatures;
- Ring-VRF context and cross-product policy;
- derived entropy;
- local product storage;
- permissions and authority checks;
- product-frame runtime context; and
- `host.productId` and `host.productAccount()` in scripts.

`/product` prints the current normalized id.

`/product <id>` changes only the process-local product selection. It does not
change:

- the network;
- the active signer or paired user;
- the signing session;
- the SSO relationship; or
- another product's stored data.

Changing the product invalidates all active product WebSockets. Reload browser
dev pages; new connections receive the new product context. Selecting the
already-current normalized id does not reset connections.

Product-scoped entropy is intentionally different for different product ids
even when the account and caller context bytes are identical.

## 8. Slash commands

Commands start with `/`. There are no `q`, `quit`, `exit`, or non-slash aliases.

| Command | Pairing host | Signing host | Behavior |
| --- | :---: | :---: | --- |
| `/script` | yes | yes | Edit and run the remembered script, creating a project when needed. |
| `/script <path>` | yes | yes | Remember and run an existing JS/TS script. |
| `/script --run` | yes | yes | Run the remembered script without editing. |
| `/script --edit` | yes | yes | Edit without running. |
| `/script --new [directory]` | yes | yes | Create a project in a new directory, then edit and run. |
| `/login` | yes | no | Start or join pairing for the current product, show its QR code, and copy the new link. |
| `/logout` | yes | no | Disconnect and clear the old pairing identity/history. |
| `/pair` | no | yes | Wait for a pairing QR image from Ctrl-V, terminal paste, or drag-and-drop. TUI only. |
| `/pair <image-path>` | no | yes | Decode a pairing QR from a PNG, JPEG, or WebP image. |
| `/pair <url>` | no | yes | Validate and answer a `polkadotapp://pair?...` link. |
| `/devices` | no | yes | List paired devices saved for the active managed session. |
| `/devices --list` | no | yes | List paired devices saved for the active managed session. |
| `/devices --remove <statement-account-id>` | no | yes | Disconnect and remove one paired device by its 32-byte statement account ID. |
| `/devices --remove <statement-account-id> --force` | no | yes | Attempt to disconnect one paired device, then remove its local pairing even if notification fails. |
| `/approval` | no | yes | Print the current manual or automatic approval mode. TUI only. |
| `/approval manual` | no | yes | Prompt for every future confirmation. TUI only. |
| `/approval automatic` | no | yes | Approve every future confirmation automatically. TUI only. |
| `/product` | yes | yes | Print the current product id. |
| `/product <id>` | yes | yes | Switch product and reset product connections. |
| `/session` | no | yes | Show current session, user, and path. |
| `/session <name>` | no | yes | Switch to or create and provision a session. |
| `/session --mnemonic "<phrase>"` | no | yes | Import an existing ring member into a durable local session. |
| `/session --list` | no | yes | List network-scoped user sessions and mark the active one. |
| `/session --clear <name>` | no | yes | Permanently clear one network-scoped signing session. |
| `/session --clear-all` | no | yes | Permanently clear all signing sessions for the current network. |
| `/log <level>` | yes | yes | Save and replace the runtime log filter. |
| `/help` | yes | yes | Show role-specific commands and key bindings. |
| `/clear` | yes | yes | Clear the retained visible transcript. |
| `/copy` | yes | yes | Copy the retained, redacted transcript. TUI only. |
| `/quit` | yes | yes | Leave the command loop. |

The shared parser recognizes every command, then the active role rejects
commands it cannot execute. `/pair <url>` performs a fast prefix check; the
Rust core then fully decodes and validates the V2 handshake. Any other single
quoted or escaped `/pair` argument is treated as an image path.

`/devices` and `/devices --list` are equivalent. They sort peers by statement
account ID and print each ID with any available host and platform metadata.
`/devices --remove` accepts exactly one 32-byte hexadecimal statement account ID
with an optional `0x` prefix and an optional trailing `--force`. Interactive
removal uses the `[y/N]` approval and describes that only the selected peer is
affected. `exec` removal runs directly. Both modes submit one `Disconnected`
message before local cleanup, allowing up to 30 seconds for the statement store
to accept it. This does not wait for a peer acknowledgement. If submission fails
or times out, ordinary removal preserves the saved pairing, responder, and
allowance-renewal target. Forced removal emits
an unfiltered warning and continues with local cleanup, so the remote host may
continue to show stale connected state, but it cannot reach a responder on this
signing host.

Unknown commands, missing required arguments, invalid log levels, invalid
products, invalid session names, and arguments passed to no-argument commands
produce explicit errors.

### 8.1 Pairing QR image input

Bare `/pair` is available only in the interactive signing-host TUI. It starts a
terminal waiting state that accepts Control-V or the terminal's normal paste
shortcut. In both cases the TUI reads RGBA pixels directly from the
operating-system clipboard. A bracketed text paste triggers that clipboard read
rather than carrying the pixels itself, so image paste continues to work through
tmux without a terminal-specific image escape protocol.

A dropped file is accepted as a raw, quoted, shell-escaped, or `file://` path.
Bracketed path paste starts decoding immediately. A terminal that inserts the
path as individual key events leaves it in the command bar for Enter to submit.
Text that is neither backed by an image clipboard nor a readable file leaves
`/pair` waiting with recovery instructions.

`/pair <image-path>` reads a PNG, JPEG, or WebP file in either interactive or
one-shot mode. Clipboard and file pixels remain in memory and are not written to
a temporary file.

Before decoding, the implementation enforces all of these boundaries:

- nonzero dimensions of at most 8192 pixels per edge;
- at most 24 million pixels and an exact four RGBA bytes per pixel;
- at most 64 MiB for an encoded image file; and
- at most 256 MiB of image-decoder allocation.

Alpha is composited over white before conversion to grayscale. The normal QR
detector runs against both polarities. A bounded fallback recognizes horizontal
and vertical finder-pattern ratios, groups the three axis-aligned finder marks,
samples module centers, and passes the sampled matrix through the same QR error
correction and payload decoder. This fallback supports the circular finder marks
and light-on-dark presentation used by Polkadot app screenshots without a native
or platform-specific barcode library. Candidate lines, finder groups, dimensions,
and QR versions are bounded before combinatorial work.

The result distinguishes no QR code, an unrelated QR code, and multiple distinct
valid pairing codes. Exactly one decoded value must begin with
`polkadotapp://pair?handshake=` and pass the Rust core V2 handshake decoder. It is
then passed directly to the same pairing responder used by `/pair <url>` and is
never logged. QR decoding runs on the blocking-task pool rather than the
asynchronous I/O executor.

Before the responder sends anything, `/pair` refuses a deeplink that names a
stack the signing host cannot pair with, by the rules in
[Inter-host SSO](../truapi/RUNTIME.md#inter-host-sso). The error gives the
signing host's stack link to open on the pairing host, or says to run the
signing host with `--stack <link>` when its stack has no link.

A clipboard access or conversion error leaves `/pair` waiting so the operator
can copy another image and paste again. Ctrl-C cancels the waiting state and
returns to the command bar. Non-interactive `exec '/pair'` fails with
instructions to provide `/pair <image-path>` or `/pair <url>` instead.

## 9. Terminal UI

### 9.1 Layout

Both roles use the same full-screen ratatui/crossterm surface:

```text
scrollable transcript

command completion list, when open
› command input or idle placeholder
TrUAPI <role> host · 👤 <state-or-name> · 🌐 <network> (<chain-backend>) · 📦 <product> · log <value>
```

`<chain-backend>` is the `--chain-backend` value in use, `rpc` or `light-client`.

The role label is omitted at narrow widths so user, network, and product remain
visible. The user, network, and product are ellipsized to fit, with the product
consuming the remaining space after the user, the network, and the chain backend
and log value, which are not shortened. Below the width those need, only the log
value is shown. The session name is not shown
separately from the resolved user. Idle command guidance appears as a dim
placeholder inside the empty prompt instead of consuming status-bar space.
Operational hints temporarily use the right side of the status line while a
command, approval, completion menu, or scroll is active.

The composer:

- has one column of horizontal padding when width permits;
- adds vertical padding on terminals at least seven rows high;
- blends a subtle surface color from `COLORFGBG`;
- uses true color when `COLORTERM` is `truecolor` or `24bit`;
- falls back to an ANSI-256 approximation; and
- becomes unstyled when `NO_COLOR` exists.

### 9.2 Transcript

The transcript contains:

- host lifecycle events;
- submitted commands;
- script stdout and stderr;
- approvals;
- SSO request/response summaries; and
- tracing output allowed by the active log filter.

Submitted commands become bold, full-width divider titles. `/pair` arguments
are rendered as `/pair <pairing link>`.

Status symbols are:

| Symbol | Meaning |
| --- | --- |
| `•` | informational |
| `◌` | running |
| `✓` | success |
| `!` | warning |
| `×` | failure |
| `–` | cancelled |

Running activities are keyed and updated in place. For example, `Script
running` becomes `Script finished` or `Script failed`, and pairing progresses
from link generation through authentication to its final state.

### 9.3 Input and completion

- Typing `/` opens role-specific completion.
- Up/Down cycles completion while it is visible.
- Up/Down navigates process-local command history when completion is closed.
- Tab accepts the selected completion.
- Enter first accepts a differing selected completion; a later Enter submits.
- `/script` followed by a space completes actions and filesystem entries.
- `/devices` followed by a space completes `--list` and `--remove` for the
  signing host.
- `/approval` followed by a space completes `manual` and `automatic` for the
  signing host.
- `/session` followed by a space completes known signing sessions, `--list`,
  `--mnemonic`, `--clear`, and `--clear-all`; `/session --clear ` completes
  known names.
- Left/Right, Home/End, Backspace, and Delete edit by Unicode character.
- Long input scrolls horizontally and retains a native terminal cursor.
- Bracketed paste is enabled; pasted control characters are discarded.
- At most eight completion rows are visible.

Command history is in memory only and disappears when the process exits.
Mnemonic import commands are excluded from history, debug rendering, busy
labels, and transcripts. Their phrase is masked character-for-character in the
command bar. `exec` cannot hide a phrase from the invoking shell's history or
the operating system's process arguments.

### 9.4 Scrolling and cancellation

- Ctrl-U scrolls up by half the transcript viewport.
- Ctrl-D scrolls down by half the viewport.
- End moves the input cursor to the end and resumes latest-output view.
- Esc dismisses completion.
- Ctrl-C clears non-empty input.
- Idle Ctrl-C exits the command loop when input is empty.
- Busy Ctrl-C drops the active operation future.

Only one operator command runs at once. Input may be prepared while a command
runs, but Enter reports that another command is active. Host events and
approval input continue to be processed during the operation.

Captured script children use `kill_on_drop`, so cancelling an interactive
script terminates Bun. Pairing-host `/login` additionally calls the core's
pairing cancellation method.

### 9.5 Approvals in the TUI

An approval temporarily saves and clears the command draft. The operator can:

- press `y` to approve an action;
- press `o` for Allow once or `a` for Allow always on a permission;
- press `n` or Esc to reject; or
- type the corresponding word and press Enter. Letter shortcuts accept either case.

Invalid typed answers show the available choices. The saved draft is restored
after the decision. Approval requests are serialized by the platform prompt
lock.

### 9.6 Clipboard and redaction

`/copy` lazily opens the system clipboard and copies plain transcript text
without the full-screen UI. Complete pairing links are replaced by
`<pairing link>`.

Operator `/login` copies the first generated pairing link automatically. A
clipboard failure is reported as a warning and does not cancel pairing.
Product-driven `requestLogin()` does not automatically copy its link.

Every pairing link received by the interactive UI is followed by a solid
half-block QR code that encodes the exact deeplink, at error correction level L
so that it stays small. Each terminal cell carries
one module column and two module rows. QR rows use an explicit white background,
black modules, and a four-module quiet zone. If the terminal cannot fit the QR
without wrapping or clipping, the UI keeps the raw link and reports the
required columns and rows. Encoding failure is reported without cancelling
pairing. Streaming output and copied transcripts remain text-only.

### 9.7 Output safety and bounds

Captured script and log text is sanitized before rendering:

- CSI escape sequences are removed;
- OSC escape sequences are removed;
- other control characters are removed except newline and tab; and
- individual child-output lines are truncated at 16 KiB.

Consequently Chalk color, bold, and other ANSI styling are not rendered inside
the TUI. One-shot `--script` inherits stdout and can render ANSI normally.

The retained transcript is pruned from the oldest item when any limit is
exceeded:

- 10,000 feed items;
- 10,000 logical lines; or
- 1 MiB of retained plain text.

Adjacent output is chunked at 256 lines or 64 KiB.

## 10. Product scripts

### 10.1 Execution contract

A product script is a JavaScript or TypeScript ES module executed by Bun.
Before importing it, the runner:

1. reads its required environment;
2. opens the product-frame WebSocket over its Unix or TCP endpoint, with a
   15-second connection timeout;
3. creates the public `@parity/truapi` client and exposes the standard host
   discovery interface for SDK imports;
4. injects the script globals;
5. installs the shared container's fetch and WebSocket permission wrappers,
   plus its XHR wrapper when that API exists; and
6. switches to the managed project root, or restores the caller's working
   directory for an unmanaged script, and imports the absolute script URL.

Top-level module code is awaited. If the module's default export is a function,
the runner calls and awaits it with the host context.

Public SDK calls and authorization requests share one transport and Rust
execution, preserving Allow once, Allow always and Deny semantics. These wrappers
are also used by the full browser container loaded by dev's first blocking
bootstrap tag.

The runner exposes `window.__HOST_WEBVIEW_MARK__` and `__HOST_API_TRANSPORT__`
over that same connection. Published Product
SDK imports discover the host automatically. The injected transport serves one
client, so a script that imports an SDK built on it takes the connection over
from the `truapi` global.

Scripts retain Bun/Node filesystem, environment, subprocess and module imports.
Native networking APIs can bypass the web API wrappers; this is not
operating-system isolation. No browser runtime or product bundler is involved.
The transport and provider are disposed on success or failure.

### 10.2 Injected globals

```ts
declare const truapi: TrUApiClient;

declare const host: {
  productId: string;
  productAccount(index?: number): ProductAccountId;
};

declare function assert(
  condition: unknown,
  ...message: unknown[]
): asserts condition;
```

`host.productAccount()` defaults to derivation index `0` and uses the exact
active product id.

`assert` joins string arguments directly and formats other values with
`node:util.inspect` without color. A false condition throws either the joined
message or `assertion failed`.

### 10.3 Internal child environment

The Rust parent sets:

| Variable | Meaning |
| --- | --- |
| `TRUAPI_FRAME_URL` | Bound product-frame endpoint: `ws+unix:/path` by default or `ws://address` in TCP mode. |
| `TRUAPI_PRODUCT_ID` | Normalized active product id. |
| `TRUAPI_SCRIPT` | Canonical absolute script path. |
| `TRUAPI_CLI_HOST_ROLE` | `pairing-host` or `signing-host`. |
| `TRUAPI_SCRIPT_CWD` | Managed project root, or caller working directory for an unmanaged script, selected before importing it. |

These variables are runner internals, not CLI configuration inputs.

The launcher runs from its trusted directory with automatic Bun config,
dotenv loading, and macros disabled. `--install=fallback` uses installed
packages first, then downloads missing npm imports into Bun's cache.
Product-side configuration cannot run code before the web API wrappers are
installed. Editor types still require dependencies installed in the project.

### 10.4 Script status

- Successful completion exits `0`.
- A thrown error or rejected promise is printed as `[script error] ...` and
  exits `1`.
- Failure to open the product socket within 15 seconds exits `2`.
- Failure to locate the runner or its declaration bundle, canonicalize the
  script, or spawn Bun is a CLI error.

The CLI emits `Script running` before Bun starts and `Script finished` or
`Script failed` afterward.

One-shot `--script` preserves the child's normal numeric status. Interactive
script failures are displayed and the TUI remains active. `exec '/script
<path>'` reports the child code but returns the CLI's general error status when
the child failed.

### 10.5 Remembered scripts and editor behavior

`/script <path>` resolves a relative path against the CLI process's current
working directory, remembers the resulting absolute path in the current host
session, and runs it.

A later bare `/script`:

1. reuses the remembered file when it still exists;
2. otherwise creates a unique project under `<base-path>/scripts/`, where
   base-path is the configured/default base before the `v2` suffix;
3. stores that selection;
4. installs missing managed dependencies with visible progress, then leaves the TUI;
5. opens the file in the configured editor;
6. restores the TUI; and
7. runs the script when the editor exits successfully.

Editor selection order:

1. non-empty `VISUAL`;
2. non-empty `EDITOR`;
3. `notepad` on Windows; or
4. `vi` elsewhere.

The editor specification is parsed with shell-like quoting but is launched
directly, without a shell. Values such as `EDITOR='code --wait'` work.

An editor failure retains the script and does not run it.

Legacy session-local scripts still store their filename in `session.json`.
Managed projects and other external scripts store absolute paths. Projects
survive both session promotion and clearing. Mnemonic sessions also create
durable projects, but remember their selection only for the current process.
A missing managed entrypoint can be recovered through the project's
`truapiHost.script` metadata after an intentional rename. Otherwise bare
`/script` creates a new project; `--run` reports a missing selection instead.

A new project contains `script.ts`, `script.types.d.ts` copied from the
selected runner, `package.json`, and `tsconfig.json`. The manifest marks the
project with `"truapiHost": { "script": "script.ts" }`. This entry must name
a relative path inside the project. When the nearest package.json carries
this metadata, its directory is the execution cwd, whether invoked explicitly
or through remembered state.
Ordinary package directories without this metadata retain the inherited cwd
and are never installed or modified by the CLI.

The starter uses the Product SDK quickstart unchanged: `createApp` with
`name: "my-app"` and `logLevel: "info"`, `wallet.connect()`, and a local-storage
write and read of `lastVisit`. The host product id must match `my-app.dot`.
Default cloud storage uses Paseo, also the CLI's default network. A signed-out
wallet can return an empty account list.

The template requests `latest` for the Product SDK, TypeScript, and Bun editor
types, with resolved versions recorded in the project's lockfile. It has no
protocol override. Users can choose their SDK version with `bun add`.
SDK imports resolve from the local installation, which also provides editor
types and `bun run typecheck`. The editor opens from the managed project root.
Raw TrUAPI scripts can import the adjacent declarations locally, allowing
multiple scripts to compile together.

Dependency setup runs `bun install`, with `--frozen-lockfile` when a Bun
lockfile exists. Only a successful installation records its manifest and
lockfile fingerprint under `node_modules`; missing packages, a changed
manifest/lockfile, or an interrupted install triggers setup again. Reopening
a complete installation does not invoke the package manager. Failed or
cancelled setup preserves source files and remains retryable. Host updates
never rewrite existing manifests, lockfiles, scripts, or declaration files.

`--edit` stops after the editor closes. `--new [directory]` creates another
project and refuses to overwrite an existing destination. Recognized flags
are reserved; `/script -- <path>` selects a path that begins with one.
Path arguments retain spaces without shell tokenization.

The top-level `--script` option does not update remembered `/script` state.

### 10.6 Shipped scripts

`rust/crates/truapi-host-cli/js/scripts/` contains:

| Script | Purpose |
| --- | --- |
| `battery.ts` | Run every generated Playground example and write the role-specific compatibility report. |
| `whoami.ts` | Print the primary username. |
| `signing-smoke.ts` | Focused product-account signing test. |
| `ring-vrf-smoke.ts` | Verify RFC-0024 registration, listing, alias, non-membership proof, and direct signing behavior. |
| `preimage-smoke.ts` | Exercise Bulletin preimage submission and lookup. |
| `smart-contract-allowance-smoke.ts` | Requests a PGAS allowance for product account index 0 and reports the outcome. |
| `chat-battery.ts` | Run host-backed Chat screening diagnostics and write a report. |

`battery.ts` writes to `explorer/diagnosis-reports/spa/<role>-cli.md` unless
`TRUAPI_BATTERY_REPORT_PATH` overrides the destination. `scripts/battery.sh` in
the repository root produces both reports in one invocation: it runs the direct
signing-host phase, then starts a pairing host and answers its emitted link
with a second signing host using the same product id and forwarded host flags
so the paired phase can complete. Known unsupported service families remain
reported as failures but do not fail the process; any other generated-example
failure is a nonzero exit. Its custom reporter uses terminal color when stdout
is a TTY or `FORCE_COLOR` is nonzero, unless `NO_COLOR` exists.

Beyond the generated examples, `battery.ts` runs one hand-written
`Resource Allocation/auto_signing_e2e` case: it allocates `AutoSigning`, then
requires two `sign_vrf` calls for the granting product to succeed without any
confirmation being consulted. When `TRUAPI_APPROVALS_LOG` names a file, every
host process appends one `<approved|denied> <action>` line per decided
confirmation there before the confirmation resolves; the case reads the file
to prove the prompt-free window (and is reported as skipped when the variable
is unset). `scripts/battery.sh` exports the variable for each phase, sharing
one file across both paired-phase host processes.

## 11. Pairing lifecycle

### 11.1 Login

Login may start from:

- a product calling `truapi.account.requestLogin()`;
- operator `/login`; or
- an already-running product script.

The pairing host generates or reuses its current pairing device identity,
publishes the handshake proposal through the People-chain Statement Store, and
emits a `polkadotapp://pair?...` link.

The observable states are:

```text
disconnected
  -> pairing link ready
  -> authenticating
  -> paired with <user>
```

Failures become `Pairing failed`. A rejected login returns `Rejected`; a
connected session can return `AlreadyConnected`.

`/login` uses the product selected at the moment the command starts. Ctrl-C
cancels that login attempt.

### 11.2 Signing-host response

Before a signing host answers a link, it:

1. ensures a signer;
2. decodes the V2 handshake;
3. derives its RFC-0028 `peopl.<tld>` identity account;
4. reads the pairing device Statement Store account from the proposal;
5. finds the signer's rings through the pairing-attestation bootstrap `peopl.<tld>`
   keys, index 0 for `People` and index 1 for `LitePeople`, scanning back from
   the current ring in each (RFC-0024 operational key selection uses the
   registry instead);
6. grants or reuses Statement Store allowance for the identity account;
7. grants or reuses allowance for every saved pairing device and the
   candidate;
8. submits the encrypted handshake response;
9. after a successful submission, stores the candidate for a managed session;
   and
10. starts the resumable SSO responder.

For a managed session, `/pair` stores the candidate in `paired-hosts.json`
after the handshake succeeds and before starting the resumable responder. The
statement account ID is the key. Pairing the same host again updates its public
key and display metadata and replaces only that host's responder. Responders for
other statement accounts keep running.

Interactive mode and `--serve` restore every saved peer for the selected
session. Background responders treat transient failures and ended subscriptions
as retryable, with exponential backoff capped at 30 seconds. After a session
that ran for more than 30 seconds, the backoff starts again at one second. When
the People chain cannot be reached, a responder sends an acknowledgement, a
pairing answer or a disconnect notice again for about 15 seconds before it
fails. It sends a response again until the People chain takes it, because the
request behind it has already run and is not run again. A responder whose
session cannot be served at all, such as one without an active local session,
reports why and stops instead of restarting. A remote
`Disconnected` protocol message stops retrying and removes only that peer from
`paired-hosts.json` and allowance renewal. Other peers remain saved and active.

Each responder uses a durable, versioned replay ledger scoped by the root
public key, peer statement account ID, and peer encryption public key. A
request is acknowledged, then recorded as started before its messages execute
and as completed afterward. A request whose acknowledgement fails is not
recorded, so it runs when it is delivered again. Either state suppresses
execution of an unexpired duplicate while still publishing the statement-level
success acknowledgement. When the People chain refuses an answer to a request
that ran, the responder keeps the answer in memory and publishes it again, with
a fresh expiry, when the request is delivered again. A peer's request channel
holds only its newest statement, so only the newest such request per peer is
kept, and kept answers do not survive a process restart. A duplicate
`Disconnected` request still terminates and removes that peer. Expired entries
are pruned. Missing or overly distant peer expiry is retained for at most the
seven-day SSO statement lifetime. At 1,024 live entries the ledger rejects a new
request before acknowledging or executing it instead of evicting an unexpired
replay marker.

In `exec`, `/pair` waits for the responder to finish. It restarts the responder
after a failure, like a background responder, and finishes when the paired host
disconnects. A session that cannot be served at all fails `/pair` with that
reason. With `--deeplink` plus
another `exec` command or a script, the responder runs only for that command's
lifetime and is then stopped. One-shot `exec` and `--script` do not restore
other saved responders.

### 11.3 Logout and re-pairing

Pairing-host `/logout`:

- invalidates an in-flight login;
- disconnects the active account-authority session;
- clears the persisted auth session, its times and any unanswered key change;
- tries to publish the disconnected SSO message;
- deletes `PairingDeviceIdentity`; and
- deletes `LastProcessedPairingStatement`.

The next login generates a fresh pairing keypair/topic and can pair with a
different signing host.

Logout does not clear:

- product storage;
- non-auth core state;
- scripts;
- the selected product; or
- another user's identity-scoped directory.

## 12. Signing identities, accounts, and sessions

### 12.1 Base path

Host commands choose their base path in this order:

1. explicit `--base-path`;
2. `TRUAPI_HOST_BASE_PATH`;
3. `$XDG_STATE_HOME/truapi-host`;
4. `$HOME/.local/state/truapi-host`; or
5. `.truapi-host`.

The CLI appends `v2` to the selected base path before accessing any managed
state, including accounts, sessions, pairings, core and product storage,
managed scripts, and log preferences. This applies to custom base paths too.
The signing session catalog converts the resulting relative path to an
absolute path at startup. Pairing storage uses the resulting path directly.

Previous state outside `v2` is left untouched and unused. The CLI starts normal
onboarding with fresh identities and pairings because the previous `.dot`
identities cannot be reused with network-specific reserved keys. There is no
state migration; see the [state directory guide](README.md#state-directory).

### 12.2 Signer selection

Signing-host signer selection order is:

1. explicit `--mnemonic` or `HOST_CLI_SIGNER_MNEMONIC`;
2. explicit `--account`;
3. the first attested, non-exhausted auto account for the network and current
   Statement Store period;
4. the first pending auto account for the network; or
5. a newly generated auto account.

Explicit mnemonic mode:

- parses a 12/15/18/21/24-word BIP-39 phrase;
- uses the raw BIP-39 entropy, not the PBKDF2 seed;
- does not read or write an account record;
- has no cached username;
- reports the session as `ephemeral`; and
- disables commands that switch or import managed sessions.

It can answer a deeplink for the current process, but it has no managed profile
in which to save the peer. It does not restore paired hosts, and `/devices` is
unavailable.

Explicit account mode looks up a named record in the default account store and
ensures its on-chain identity and ring readiness. It is not considered
auto-managed for slot rotation.

### 12.3 Auto-account onboarding

A new auto account:

1. acquires `accounts.json.lock` and validates its username base before onboarding;
2. generates a 12-word mnemonic;
3. derives the RFC-0028 `peopl.<tld>` index-0 sr25519 identity account;
4. chooses `auto-<n>` as its local name;
5. checks that the requested Lite username base has an available numerical
   alias;
6. saves a pending account record;
7. builds and submits identity-backend registration proofs, including the dotNS
   gateway reservation signature timestamped with Asset Hub chain time. A
   reserved base name (`--reserved-username`) must be a full-person label and
   unminted on the dotNS registrar (`DotnsRegistrar.ownerOf` reverts for its
   node under the network TLD): a reservation for a registered name could never
   be claimed and would hold that stem's reservation queue for the whole
   reservation window. Each account signature follows the runtime of the
   chain that checks it, read from that chain's metadata at this step: a
   runtime that publishes a `SigningContext` constant on the verifying pallet
   (`PeopleLite` on People for the candidate and consumer registration
   signatures, `DotnsGateway` on Asset Hub for the reservation signature)
   checks the signature over that context followed by the message. A runtime
   without the constant checks the message alone;
8. polls the dotNS contracts on Asset Hub for the final `name.discriminator`;
9. waits for inclusion in a personhood ring; and
10. marks and saves the account as attested.

Identity and ring polling each allow 30 attempts with four seconds between
attempts. Identity-backend HTTP clients use a 30-second timeout.

The backend's username routes are bearer-gated. Unless
`HOST_CLI_IDENTITY_BACKEND_TOKEN` supplies one, the CLI mints an access token
for the mnemonic's RFC-0028 `peopl.<tld>` account. It takes a challenge from
`auth/challenges`. It answers `auth/token` with an sr25519 proof over
`SHA256(challenge || clientId || SHA256(body))`, signed by that identity key.
The backend requires the JWT subject to equal `candidateAccountId` on
`POST /usernames`; using the same key for availability and registration also
prevents a pre-registration request from caching a token for another subject.
Tokens are cached per backend and identity account. A cached token rejected with
401 is evicted and minted again for the same account before the request is
retried once. The CLI accepts both the legacy flat availability map and the
dotSpark v1 envelope whose per-name value carries a `status` field.

The default Lite username prefix is `headless`. For a non-default session, the
prefix is its lowercase ASCII letters with digits and separators removed. A new
account requires at least six letters in that base. `/session foo` fails
immediately with a too-short username-base error, before network onboarding.
`--session` selects the base; there is no separate username-prefix option.
This validation applies to account creation; existing saved accounts and
aliases still restore by their original names.

The backend assigns the numerical alias. An available base is used unchanged;
the CLI does not append random suffixes or try alternative bases. It saves the
base in the pending account before registration, so retries reuse it. Exhausted
bases report an error. Invalid or unexpected availability responses are errors.

### 12.4 Cached startup

An attested account with a resolved Lite username can be loaded and activated
from `accounts.json` without contacting the identity backend or checking ring
membership on every restart. The current Statement Store period is still used
to skip locally marked exhausted accounts.

Imported accounts are stored with an explicit `imported` origin and are never
eligible for the auto-account pool or slot rotation. `session.json` binds a
durable session to its exact local account name even when it has no dotNS
username, so restart selects the imported record instead of whichever auto
account happens to appear first.

### 12.5 Statement Store slot rotation

Before pairing, allowance is registered for both the signing wallet and device
accounts. If registration reports no free slot, the signer is auto-managed, and
the session has no saved pairing, the CLI:

1. records the current Statement Store period in that account;
2. selects or creates another account;
3. activates the new signer; and
4. retries pairing preparation.

At most eight rotations are attempted. Explicit mnemonic and explicit account
modes return the slot error instead of changing identity. A managed session
with one or more saved pairings also preserves its signer. Pairing another
device returns the slot error with guidance to remove a paired device or wait
for a new allowance period. An exhausted background renewal leaves the current
auto-managed account eligible because the saved peers depend on that identity.

### 12.6 Session identity and naming

Managed session names must:

- contain 1 to 64 ASCII characters;
- start with a lowercase letter or digit;
- contain only lowercase letters, digits, `.`, `_`, and `-`; and
- not be `.` or `..`.

At startup the initial session is:

1. `ephemeral` for explicit mnemonic mode;
2. explicit `--session`, resolved by full username, username base, or a promoted
   session's original name;
3. `default` for explicit `--account`; or
4. the network's remembered `current-session`.

`--session workbench` and `/session workbench` select the most recently created
local session whose username base is `workbench`. Creation order uses the stored
account creation timestamp, not the numerical alias. `workbench.07` can be newer
than `workbench.42`; `--session workbench.42` selects that exact session. A missing
numbered username is an error and does not create another account. Base matches
compare the complete username base, so `workbench` does not select
`workbenchtest.42`. If the newest matches have equal creation timestamps, the
caller must select an exact username. With no saved base or alias match, a base
name supplies the base for a new account.

A missing or stale `current-session` resolves against the provisioned sessions
rather than falling back to `default`: exactly one session holding an account
store is selected, and several are refused with their names so `--session` can
choose. A session directory without an account store is not provisioned and is
never selected this way.

`default` is a compatibility/bootstrap session. Once an auto-managed signer is
known, the public and durable session name becomes its Lite username and its
directory becomes `<username>_signing_host`. The bootstrap name is not
user-selectable and is omitted from session completion and listing.

### 12.7 Session inspection, switching, and clearing

`/session` reports:

- `ephemeral` or the profile name;
- `<not provisioned>` or the known Lite username; and
- `<none>` or the filesystem path.

When a managed session has no connected user, startup and bare `/session` add
an actionable transcript notice directing the user to `/session <name>`.

`/session --list` includes the network directories ending in `_signing_host`.
The active session is marked with `*`.

`/session <name>` restores or provisions the target before replacing the current
runtime. Selecting the current name only returns immediately when its signer is
ready; an unfinished session retries setup. A saved account binding selects that
exact account, including imported accounts without usernames. Ready local
accounts are activated from disk without repeating network onboarding.

1. validate and create its provisional profile;
2. restore its bound or cached signer, or provision it if needed;
3. promote it to the resolved username directory;
4. load its remembered script and storage;
5. build and activate the replacement runtime;
6. persist `current-session`;
7. stop every responder for the old session;
8. swap the runtime;
9. disconnect product WebSockets using the old runtime;
10. update status and completion; and
11. restore every paired host saved for the target session.

If activation fails, the previous `current-session` pointer is restored and the
old in-memory runtime remains active. Files created while preparing the target
may remain.

`/session --mnemonic "<phrase>"` is an import-only flow:

1. parse and normalize the BIP-39 phrase;
2. derive the RFC-0028 `peopl.<tld>` identity;
3. read its optional full or Lite dotNS username from Asset Hub;
4. when no dotNS mirror exists, search the identity backend's assigned username
   records for the derived candidate account;
5. confirm membership in a People or LitePeople ring;
6. use that username as the session name, or derive a deterministic
   `imported-<key fingerprint>` name when neither source has a username;
7. build and activate a replacement runtime off-side;
8. persist the mnemonic as the named `imported` account and atomically write
   the session's account binding plus its username when present;
9. persist `current-session`;
10. stop every responder for the old session;
11. swap runtimes and disconnect old product connections; and
12. restore every paired host saved for the imported session.

The backend fallback uses authenticated, cursor-paginated, prefix searches
because the backend has no account-indexed read route. It only accepts an
`ASSIGNED` row whose candidate account equals the derived identity and it never
calls a registration route. A username missing from both dotNS and the backend
does not prevent local activation; the connected session simply has no primary
username for `account.getUserId()`. A mnemonic without ring membership on the
selected network is rejected and the old in-memory runtime remains active. The
phrase is not written locally until the replacement runtime activates
successfully.

`/session --clear <name>` resolves `<name>` once, as `--session` does (§12.6):
a full username, the newest session for a username base, or a promoted
session's original name. It removes the session that name resolves to, its
identity directory, and the account in the default session's store whose Lite
username is that session's name. The interactive prompt names the resolved
session; `exec` asks nothing, so `/session --clear workbench` there clears the
newest `workbench.NN`. `/session --clear-all` removes every listed session and
the network's signing-host bootstrap state, the default session's accounts
included. It does not remove pairing-host state, another network's state,
externally referenced scripts, or on-chain usernames.

The interactive UI describes the data loss and uses the existing `[y/N]`
approval. `exec` executes these explicit one-shot commands without another
flag or prompt. Clearing an inactive named session updates completion and keeps
the current runtime active. Clearing the active session or all sessions first
ends the command loop, aborts the frame server, drops the runtime, and only then
deletes the data; the signing host exits afterward. Before it stops anything, a
clear takes the lock of the default session's account store and of each
cleared session's (§13.7). Every one belongs to this network, so a host on
another network never refuses the clear. When another process holds one, the
clear is refused and nothing is removed: the interactive host keeps running,
and under `exec` the command fails. The default session's records go before
the directories. Session clearing is unavailable in explicit-mnemonic mode.

## 13. Persistence

### 13.1 Current layout

The layout may contain compatibility paths as well as identity-owned paths:

```text
<base-path>/v2/
  log-level

  <network>/
    stack-record.json                 # newest verified descriptor copy
    signing-host/
      current-session
      accounts.json                   # default/bootstrap accounts
      accounts.json.lock
      session.json                    # default/bootstrap metadata, when used
      paired-hosts.json               # default/bootstrap paired hosts, when used
      paired-hosts.json.lock
      core-storage.json               # default/bootstrap core state
      device-storage.json
      cleartext-storage.json          # NFT secrets
      scripts/
      storage/
        default/
          <product-file>.json

    pairing-host/
      current-user
      session.json                    # bootstrap script metadata, when used
      core-storage.json               # bootstrap auth/core state
      device-storage.json             # shared across pairing users
      scripts/
      storage/
        <product-file>.json

    <username>_signing_host/
      accounts.json
      accounts.json.lock
      session.json
      paired-hosts.json
      paired-hosts.json.lock
      core-storage.json
      device-storage.json
      cleartext-storage.json          # NFT secrets
      scripts/
      storage/
        <product-file>.json

    <account>_pairing_host/
      session.json
      core-storage.json
      scripts/
      storage/
        <product-file>.json
```

`<network>` is the name everything the CLI stores for a stack is kept under. A
built-in network's is its name, such as `paseo-next-v2`, also when `--stack`
gives its link or URL. Any other stack's is `stack-<tag>`, where `<tag>` is the
first 32 hex digits of the SHA-256 of the stack's id (§14.1). It follows the
stack's id and not what its descriptor calls itself, so a fork starts with none
of its source's sessions, accounts, pairings, or core or product storage, and a
stack named once by a link with its key and once by its bare URL is two stacks,
except a built-in network's, whose bare URL is read with its key. A local
file's id is its canonical path, so a file that moves starts with new state.
Every account store and its lock belong to one stack: the default session's is
`<network>/signing-host/accounts.json` (§13.7). An `accounts.json` directly
under `v2`, where earlier releases kept every stack's default session accounts,
is left in place and not read. `network-check` prints the name as
`state_directory`. `stack-record.json` is the core's record of the newest copy
of the stack's descriptor it verified, which the next command starts from
(§14.1); a local file has none.

An explicit mnemonic has no account profile, but its signing runtime uses the
default/bootstrap signing storage path for core and product state. It does not
read or write that path's paired-host store.

### 13.2 Pairing-user storage switching

Before the first resolved user, pairing state uses
`<network>/pairing-host`. On connection:

- storage identity is the account: the hex root public key of the session;
- display identity prefers the full username and falls back to the Lite
  username;
- the target is `<account>_pairing_host`; and
- `pairing-host/current-user` is updated atomically.

For the first bootstrap migration, in-memory bootstrap core and product values
move into the resolved user's directory.

When switching from one resolved user to another, only transient authentication
keys move:

- `AuthSession`;
- `SessionTimes`;
- `PairingDeviceIdentity`; and
- `LastProcessedPairingStatement`.

The previous user's product KV and other core state remain in that user's
directory. The new user's existing product/core state is loaded.

When a lookup after a wipe finds a new username for an account, the account
keeps its directory, with its permissions and product KV. Another account that
gets the username has its own directory.

Older releases named the directory by username. On the first start after the
update, `current-user` still holds the username, so the CLI mounts that
directory. When the session connects, the transient authentication keys move to
the account's directory as on any switch, and the user stays signed in. The
permissions, auto-signing keys and product KV stay in the old directory, which
the CLI does not mount again, so products start in the account's directory
without them.

Remembered pairing scripts are scoped to whichever bootstrap/user directory is
active. Resolving another user loads that directory's `session.json`.

### 13.3 Session metadata

`session.json` is version `1` and may contain:

```json
{
  "version": 1,
  "user_id": "alice.dot",
  "last_script": "script-....ts"
}
```

Scratch scripts use a single portable filename and must resolve inside the
session's `scripts/` directory. Explicit external scripts use an absolute path.
Invalid multi-component relative values are rejected. Missing scripts are
treated as not remembered.

### 13.4 Paired-host store

`paired-hosts.json` is version `1`. It contains a list of versioned peer records.
Each record contains:

- the statement account ID used as its unique key;
- the public encryption key needed to resume SSO; and
- sanitized host name, host version, icon, platform type, and platform version
  metadata when the proposal supplied them.

Records are returned and written in stable statement-account order. `/pair`
uses read-modify-write upsert semantics, so it updates the matching statement
account without replacing unrelated peers. Removal deletes exactly one matching
statement account. Both operations hold an exclusive
`paired-hosts.json.lock`. Changes are written to a temporary file and renamed
over the store (§13.8).

### 13.5 Product storage

Each normalized product has one file:

```text
storage/<slug>--<sha256(product-id)>.json
```

The slug:

- retains ASCII letters, digits, `.`, and `-`;
- replaces other characters with `-`;
- is limited to 48 characters;
- trims leading/trailing `.` and `-`; and
- falls back to `product`.

The full SHA-256 digest prevents slug collisions.

The version `1` JSON document is:

```json
{
  "version": 1,
  "productId": "example.dot",
  "values": {
    "raw-product-key": "hex-encoded-value"
  }
}
```

The core has already removed its product namespace before the CLI stores the
raw key. Identity and host role are isolated by the parent directory.

Noncanonical product filenames, unsupported versions, invalid ids, and invalid
hex values are ignored with warnings.

### 13.6 Core storage

`core-storage.json` is a versionless JSON object whose keys and values are hex:

```json
{
  "values": {
    "<SCALE-encoded SettingsKey or SecretKey hex>": "<value hex>"
  }
}
```

The CLI stores settings such as permissions and session times in this file.
It also stores the pairing host's session, pairing identity, allowance keys,
automatic-signing keys and pending session rotation here.

The device encryption key lives in `device-storage.json` in the same format
under key `09`. Pairing hosts keep this file in `pairing-host/` so switching
users preserves the device identity. A signing host keeps its NFT secrets in
`cleartext-storage.json`, a flat map of hex keys to hex values in its session
directory. The CLI is a development host and stores secrets in cleartext.

### 13.7 Account store

`accounts.json` is version `1` and stores records containing:

- local name;
- network id;
- plaintext BIP-39 mnemonic;
- final Lite username;
- RFC-0028 `peopl.<tld>` index-0 public key and address;
- creation timestamp;
- attested state; and
- exhausted Statement Store periods.

Each session has its own store, in its directory under its stack's (§13.1),
so only hosts on the same stack contend for a lock. Promoting the default
session copies its store into the new session.

Account mutations hold an exclusive `accounts.json.lock`, and `accounts.json`
is written as §13.8 describes. The lock file can be created during a read-only
cached-signer lookup.

### 13.8 Write and corruption behavior

The account store, the signing host's cleartext storage, product, core and
device storage, session metadata, paired-host records, the current-user and
current-session pointers, the saved log level, kept light specs and stack
records (`stack-record.json`) are all written the same way:

- create missing parent directories, `0700` on Unix;
- write a new temporary file beside the target, created `0600` on Unix;
- flush file data;
- atomically rename it over the target;
- and sync the parent directory on Unix.

A failed write names the step that failed and the paths it was working on, and
leaves the target as it was. Once the rename is done the write counts as
complete: a directory that cannot be synced is logged as a warning.

The other state directories, from the base path down to the network, session,
pairing-user and materials directories and the script project root, are also
created `0700` on Unix. The core database (`core.sqlite3` and the `-wal` and `-shm` files
SQLite adds) and the lock files get the umask's permissions and rely on those
directories. `installation` is created once, `0600`, and never replaced.

A replaced file does not keep its mode, so a state file readable by other users
becomes owner-only on its next write. A file written only once, such as
`device-storage.json`, and directories that already exist keep their
permissions, so an install made by an older version keeps them until
`chmod -R go-rwx` is run on the base path. Files written for other programs,
such as `stack publish` and `stack bundle` output, take the umask's
permissions.

Malformed account, session, or paired-host JSON is a startup or command error
when that data is loaded. If the CLI cannot read or decode a core or device
storage file, it returns an error and leaves the file intact. This prevents
an unrelated settings write from losing a session or the core from replacing
a device identity. Malformed product files are warned about and skipped.
A malformed saved log level produces a warning and falls back to the selected
override or `info`.

There is no session-wide process lock. Account and paired-host mutations use
separate lock files, but simultaneous processes can still race on session,
core, product, and current selection files.

## 14. Network and transport

### 14.1 Networks and stacks

`--network` selects one of three test networks, each a built-in stack (below).
`paseo-next-v2` is the default. Their identities are disposable, so the account
store may keep their BIP-39 entropy. `pcf-devnet` is PCF's devnet on Paseo and
uses Polkadot's `dot` TLD.

Auto-account onboarding (§12.3) needs an identity backend that records the
lite username on the dotNS gateway. A stack names it as its `dub` service, and
the CLI reports the complete backend response when registration fails.

#### Stacks

Every network comes from a Trinity stack descriptor
(`docs/rfcs/trinity-stack-descriptor.md`), which supplies:

| Network field | Descriptor source |
| --- | --- |
| People, Asset Hub, Bulletin RPC | one entry of `rpc` of the chain with role `People`, `AssetHub`, `Bulletin`, picked at random once per run |
| People, Asset Hub, Bulletin genesis | `genesisHash` of the same chain |
| Identity backend | the `dub` service's first URL with `/api/v1` appended |
| Reserved-identity suffix | `tld` |
| `DotnsPopController` | `dotns.popController` |
| Light specs (§14.3) | `lightSpec.sha256` of the relay, People, Asset Hub and Bulletin |

The fields the CLI reads are these, `id` (the product namespace), `generation`,
and the full `rpc` list of People, Asset Hub and Bulletin; the full list is
compared because the Polkadot comparison below contacts the reference's nodes.
The core of every host also reads `contracts`, which the host builds bundle from
the same copies, so it counts as read too. `name` does not count, since it is a
label for people and changes nothing the core runs on. A published copy that
changes none of these makes no notice print (below), whatever its light specs: a
relay's spec rotates with every fresh checkpoint, and the light client fetches
the one the descriptor names itself.

A descriptor that lacks one of the three roles, gives two of them the same
genesis hash (the host routes each role by its genesis), has a `tld` that is not a
lowercase DNS label, has the id `polkadot`, or has no `dub` service or no
`dotns.popController` is an error for every command. The
CLI's own username reads (`register-name`, `identity-check`, `attest`) go
through that controller without looking it up on chain; the signing host's
core still discovers its controller on chain.

The binary also ships real Polkadot's signed descriptor, from PCF's pointer, as
`stacks/polkadot.json` with the link of the known stack `polkadot` (see
[the trinity-stack crate](../trinity-stack/README.md#known-stacks)). It is not a
network `--network` selects: it lists Polkadot's chains, among them these, and
the RPC nodes that tell a fork of Polkadot from Polkadot itself:

| Polkadot chain | Genesis |
| --- | --- |
| People genesis | `0x67fa177a097bfa18f77ea95ab56e9bcdfeb0e5b8a40e46298bb93e16b6fc5008` |
| Asset Hub genesis | `0x68d56f15f85d3136970ec16946040bc1752654e906147f7e43e9d539d7c3de2f` |
| Bulletin genesis | `0x2761c95259d59e55ae3daf756c1413b46e45a5a2987299f8ef8e5d8e4776cbc4` |

Only the shipped copy is read, without a fetch; `scripts/update-stacks.sh`
refreshes it with the built-ins. A fork of Polkadot keeps Polkadot's genesis
hashes and may use the `dot` TLD. The core runs a stack that names either only
when it is allowed reserved values: pcf-devnet, the one built-in network that
is, or a `--stack` given with `--allow-reserved-values` (§4.4). The core pins
such a stack to its first copy, the shipped one or the first one it fetched, as
`ReservedValuesPolicy` in the truapi crate describes: a newer copy that changes
the chain roles, a chain's genesis hash, `assets`, `contracts`, `dotns` or
`coinage` is refused, and the light
client runs the light specs of the copy the command started from. Before a
command runs, every endpoint the network routes whose genesis is one of the
shipped copy's, from a built-in or a `--stack`, is compared with real Polkadot,
in parallel with the other
checks. Every RPC node the Polkadot descriptor lists for the same chain is
contacted at once, and the first to answer is used. The endpoint and that node
each report their finalized block number; at the lower of the two, both report
their block hash. Equal hashes are an error that names the endpoint: it is
Polkadot itself, or a fork that has not finalized past its fork point. The
endpoint, or every Polkadot node, not answering within 3 seconds at a step is an
error that names that side and node, since the endpoint is then not shown to be
a fork. A fork made less than Polkadot's finality lag ago therefore cannot run
until Polkadot finalizes past the fork. An endpoint with no Polkadot genesis is
not compared. `network-check`, which contacts no chain, does not compare.

A stack with the id `polkadot` cannot run, since the CLI would present it as
Polkadot.

`paseo-next-v2`, `previewnet` and `pcf-devnet` are built-in stacks. The binary
ships a signed copy of each from the repository's `stacks/<name>.json`, with the
link that carries its pointer from the trinity-stack crate's known stack of the
same name. A command starts the core with `StackRefresh::load` on that link and
copy. The core runs the newer of the shipped copy and the copy kept in the
stack's state directory (`stack-record.json`, §13.1). Before a command runs, the
CLI fetches the published descriptor when that copy was last fetched over an
hour ago or never, as a shipped copy is, logging that it does and waiting up to
3 seconds; RFC 1 lets a tool fetch before it runs. A failed or refused fetch
leaves the copy's age as it was, so until a fetch brings the current copy or a
newer one, every command fetches again. A newer copy the fetch stores is run at
once; without one the command runs on the copy it holds, so a server that does
not answer stops nothing. Each command also refreshes the descriptor in the
background while it runs, and a host that runs logs when a newer copy changes a
chain, the network or the `generation` and needs a restart, and when one no
longer lists the endpoint a run over RPC picked for a chain or moves the `dub`
service or `dotns.popController`, which the host reads only when it starts. A
copy that changes the `tld`, one that changes a field the core pins on a stack
allowed reserved values, or one that the CLI cannot run on (for instance one
without a `dub` service, `dotns.popController` or People, Asset Hub or Bulletin,
or on the light client one without those light specs), is refused with a warning
and the copy in use stays. A copy past `expiresAt` is kept, and commands fail on
it until a newer one is published. A copy past `validUntil` is used with a
warning.
`scripts/update-stacks.sh` refreshes the shipped copies, and the daily
`update-stacks.yml` workflow opens a PR with the refresh and its changeset.
`truapi-host stack bundle` refuses a copy that changes the `tld` of the copy at
`--out`, and a built-in network's copy the CLI cannot run on over either chain
backend, so a shipped copy runs on both.

Before a command runs on a stack-derived network (a built-in or a `--stack`)
reached over RPC, the CLI asks the endpoint the run picked for each chain for
its genesis, all in parallel, and People, on the same connection once its
genesis matches, for its `NetworkSuffix`. An endpoint that reports another
genesis fails the checks, since its chain may have restarted from genesis after
the descriptor in use was published. The CLI then fetches the descriptor once
(10-second timeout), and when that brings another copy it starts the core on
it, picks its endpoints again and repeats the checks once; otherwise the first
error stands. A local file is not fetched again. A `NetworkSuffix` other than
the `tld` fails the checks the same way, with an error that prints both. An
endpoint that does not answer within 3 seconds, or a People chain without the
storage item, is logged and left to fail on first use.

With `--chain-backend light-client` the endpoints are not used, and the light
specs are checked instead (§14.3). A spec whose bytes differ from the
descriptor's `sha256`, that implies another genesis hash than its chain's, or
that is larger than 1 MiB is an error handled like an endpoint's wrong genesis:
the descriptor is fetched once more. So is a
relay spec that cannot be fetched, since every chain syncs through the relay.
Another spec that cannot be fetched is logged, and fetched again when a command
connects to its chain. People's `NetworkSuffix` is not compared with the `tld`
on the light client: reading it needs a synced chain, which takes longer than a
command may wait before it starts.

`--stack` (§4.4) replaces the network with another stack. A link on any scheme or
domain is read for its `url` and `key`; a URL is read as a pointer without a
key; any other value is read as a local descriptor file, signed or not, with no
key checked. A link or URL that is not a built-in's is imported through
`StackRefresh::import`: the first command fetches it and keeps it in the stack's
state directory, and later commands start from that copy and fetch it before
they run as for a built-in. A link with a built-in network's key and another
URL is that network, fetched from the URL given. A stack without a key has no
rollback protection, as RFC 1 says: a copy with a lower `sequence` is taken
too. A local
file is read on every run and never refreshed. A stack that cannot be fetched
while none is kept, a
descriptor that breaks a rule and one past `expiresAt` are
errors that name the stack; one past `validUntil` is used with a warning. Its endpoints and People's
`NetworkSuffix` are checked as above, or its light specs with `--chain-backend
light-client`. `get_chain_info` reports the descriptor's `network`. The product
namespace, the name the CLI prints for the network, is the descriptor's `id`
without a trailing `-fork`, which must be a lowercase label; the `polkadot-fork`
namespace is its full `id`, so it is not the `polkadot` namespace. Nothing is
stored under the namespace: a stack's state is in its own directory (§13.1).

The stack's id, which the core takes with the descriptor's `generation`, is the
key of the link when it has one, and otherwise the URL. The URL of a built-in
stack with no key is read with that stack's key, so it is verified and is the
same stack as under its network name. A local file's id is `file:` followed by
its canonical path: two files are two stacks, and a file that moves becomes
another stack. A path that is not a regular file, such as the pipe `<(curl …)`
gives or a fifo, is refused, since one such path can carry any descriptor.

#### `network-check`

A stack is the only source of a network's routing: a fork or a local network
runs as a `--stack`, for instance a local descriptor file whose `rpc` and `dub`
URLs are `ws://` and `http://` on loopback. An error about a stack names where
it came from, `--stack` or `HOST_CLI_STACK`.

`network-check` resolves the network as any command does, fetching the
descriptor before it runs as above, and prints as JSON `schema_version`, `network` (the product
namespace), `state_directory` (the name the stack's state is kept under,
§13.1), `namespace` (the network's TLD), `identity_backend_base`, and `ws` and
`genesis` for `people`, `asset_hub` and `bulletin`. Each run picks its own `rpc`
entry, so where a chain lists several, a session started afterwards may connect
to an endpoint other than the printed `ws`.

#### `pcf-devnet`

PCF's devnet: Paseo's relay and Asset Hub with PCF's own People and Bulletin
chains, from the descriptor PCF signs (the known stack `pcf-devnet`). Reserved
identities derive under `.dot`. The identity backend is the descriptor's `dub`
service.

Sessions and accounts are per stack (§13.1), so a signer provisioned on one
network is not visible from another. Each network means
its own identity on one machine, which is deliberate: the lite username and the
statement-store allowance are per chain.

The backend's username routes are bearer-gated; the CLI mints the access token
itself through the backend's `auth/challenges` → `auth/token` handshake
(§12.3), or takes one from `HOST_CLI_IDENTITY_BACKEND_TOKEN`, so auto-managed
account creation works here.

There are no endpoint override flags or variables besides `--stack` and
`HOST_CLI_STACK` (§21).

Every role the network serves (People, Bulletin and Asset Hub) is always routed,
because host internals require all three: statement-store traffic addressed to the
People genesis, preimage submission, and PGAS claims plus dotNS username reads
respectively. The SSO sentinel is
a separate case (an unmapped genesis) and reaches People through the fallback
below, not through People's own route.

The all-zero SSO sentinel and every genesis hash not present in the active
route map fall back to People, on either chain backend (§14.3).

### 14.2 Product-frame WebSocket

The listener uses plain `ws://`. Any `SocketAddr` accepted by the OS can be
bound, but a TCP frame connection is accepted only when its actual peer IP is
loopback. A browser WebSocket handshake must also carry an `Origin` whose host
is `localhost`, a loopback IPv4 address, or a loopback IPv6 address. Malformed
and non-loopback origins are rejected. Unix-socket connections and loopback TCP
clients without `Origin` are treated as local non-browser clients.

For a TCP listener, `GET /bootstrap.js` on the same port returns the development
bridge and shared container as a plain HTTP JavaScript response with `no-store` and connection-close
headers. Other HTTP paths return 404. The bridge embeds the endpoint that was
actually bound, so `--frame-listen` and its generated WebSocket URL remain
consistent. The HTTP response does not grant cross-origin access; browser frame
access is enforced during the later WebSocket handshake.

The browser SDK and sandbox permission checks share one WebSocket and its
`ProductRuntime`, as `/script` does. The shared SDK transport owns the socket
and uses `host:` request IDs for public calls and internal authorization methods.
The compatibility MessagePort cannot send or receive frames using those IDs.
Generated internal methods and their shared JavaScript dependencies are frozen
before product code runs; public SDK methods remain mutable. The CLI remains a local
development tool; `/script` retains its Bun/Node capabilities.
Each page load, reconnect or script run opens a fresh connection with independent
temporary permissions.

Each accepted WebSocket:

- snapshots the current normalized product;
- creates one `ProductRuntime`;
- forwards each incoming binary message as one protocol frame;
- also forwards a text message's UTF-8 bytes as a protocol frame;
- sends each emitted runtime frame as one binary message;
- disposes the runtime on close/error/reset; and
- closes on product selection or signing-runtime replacement.

Product WebSocket connections do not survive `/product` or signing-session
switches.

The frame writer uses an unbounded channel. The accept loop retries listener
accept errors. Each connection runs independently on the Tokio worker pool;
the shared service-trait contract requires dispatch futures to be `Send`.

### 14.3 Chain JSON-RPC

Every chain connection the CLI makes goes through `CliChainProvider`
(`src/chain.rs`) over `truapi-provider`, on the backend `--chain-backend` selects
(§4.3). Routing (§14.1) is the same on both. Neither backend resolves a genesis
from the bundled catalog, so the light client runs only the chains of the
selected network. The genesis check of a stack's endpoint (§14.1) uses a
provider for that endpoint alone, over RPC. A request from one of the CLI's own
commands, or the setup of a subscription, fails once its connection has
delivered nothing for 30 seconds while it waits.

With `rpc`, each routed chain is registered as its endpoint's RPC node, and every
connect opens a fresh WebSocket. [`ws.rs`](../truapi-provider/src/ws.rs) sets
the limits and timeouts. The connection sends a ping after the keepalive
interval without an outgoing request, and is treated as dead if no byte arrives
within the read timeout. The 30-second limit above also counts a byte of a
message that is still arriving, so a large message, such as a Bulletin block
body on a slow link, keeps both the connection and the request waiting on it
alive. Keepalive pings and pongs do not count toward that limit. The response
stream ends when the socket closes or
dies, a send fails, the queue fills, a message exceeds the size limit, or
`close()` is called. The core's chain runtime then opens a new connection on its
next call for that chain.

With `light-client`, the embedded smoldot light client syncs the chains from
the light specs the stack's descriptor names, so it runs every built-in network
and any `--stack`. The CLI fetches the `lightSpec.url` of the relay, People,
Asset Hub and Bulletin with the descriptor's fetch rules (1 MiB, no redirects),
and `truapi-provider` checks each against the descriptor's `sha256` and the
chain's genesis hash before it loads it. The descriptor also gives the relay
each parachain syncs through and the chains that run the statement-store
protocol. The binary ships the light specs each built-in network's shipped
copy names (`stacks/light-specs/<network>.json`, by `sha256`), so a built-in
starts without the spec servers, and any stack naming one of them uses it. A
checked spec it does not ship is kept in `light-specs/<sha256>.json` under the state
directory (`$XDG_STATE_HOME/truapi-host`), outside any `--base-path`, and a
later run reads it from there while it still passes the check. Keeping a spec
removes the kept ones no run has read for 30 days. Each chain's spec is fetched
on its own, so one that does not answer delays no other chain. A fetch that
fails is the answer for every connect waiting on that spec, and for those of
the next 60 seconds, so the parachains waiting on their relay's spec do not
each fetch it again. A connect fails as a transport failure, which the chain
runtime retries, only when the spec cannot be fetched; a spec that is wrong or
larger than 1 MiB is refused. One light client per
resolved stack serves the process and keeps each chain running after its last
connection closes, so a chain syncs once per process. It stores no
database, so every process syncs from the specs' checkpoints.

CLI commands wait for the chain to sync before their first request, since
smoldot sends nothing until then and the 30-second limit above would fail it.
The wait fails if the chain or its relay stalls.

The light client drops PGAS claims on Asset Hub. Before broadcasting, smoldot
validates the claim, which checks that the PGAS asset exists. Asset Hub's nodes
prove that with the asset's trie entry, which holds only the hash of its value,
but smoldot reads the whole value for the check and refuses the proof.
`pgas-check --submit` refuses to run on the light client.

A statement submitted through the light client is accepted once a gossip peer
receives it. smoldot checks only that it decodes, has not expired, fits the size
limit and carries a proof. The allowance, the account's statement quota and the
proof itself need the statement store and chain state, which a light client does
not have, and the gossip protocol carries no answer from the peer. So a
statement a full node would refuse, such as one rejected as `accountFull`, can
still report success.

`wss://` certificates are verified with the root certificates built into the
binary, on both backends, not with certificate authorities added to the
operating system.

## 15. TrUAPI capability surface

The direct and paired compatibility reports currently expose the same method
surface.

| Service | Implemented behavior |
| --- | --- |
| Account | Connection status, product accounts, aliases, proofs, empty legacy-account list, user id, and login. |
| Chain | chainHead-v1 follow/header/body/storage/call/unpin/continue/stop, chain spec queries, transaction broadcast/stop. |
| Entropy | Product-scoped deterministic entropy from the active account/session. |
| Local Storage | Persistent product-scoped read, write, and clear. |
| Notifications | In-process immediate/scheduled delivery and cancellation with transcript events. |
| Permissions | Device and remote permission approval through the CLI policy. |
| Preimage | Real Bulletin submission/lookup path plus bounded in-core read-after-write cache. |
| Resource Allocation | Real host-managed allocation: Bulletin long-term storage over SSO, and an Asset Hub PGAS claim for `SmartContractAllowance`. |
| Signing | Product and legacy transaction construction, raw signing, and payload signing. |
| Statement Store | Real subscribe, proof, authorized proof, and submit over People. |
| System | Handshake, feature query, and no-op navigation. |
| Theme | One `Dark` subscription value. |
| Chat | Typed unavailable/empty-subscription behavior. |
| Coin Payment | Typed unsupported/interrupted-subscription behavior. |
| Payment | Typed unsupported/interrupted-subscription behavior. |

### 15.1 Exact reported methods

Implemented-success methods in the checked-in direct and paired battery
reports:

- `Account/connection_status_subscribe`
- `Account/get_account`
- `Account/get_account_alias`
- `Account/create_account_proof`
- `Account/get_legacy_accounts`
- `Account/get_user_id`
- `Account/request_login`
- `Chain/follow_head_subscribe`
- `Chain/get_head_header`
- `Chain/get_head_body`
- `Chain/get_head_storage`
- `Chain/call_head`
- `Chain/unpin_head`
- `Chain/continue_head`
- `Chain/stop_head_operation`
- `Chain/get_spec_genesis_hash`
- `Chain/get_spec_chain_name`
- `Chain/get_spec_properties`
- `Chain/broadcast_transaction`
- `Chain/stop_transaction`
- `Entropy/derive`
- `Local Storage/read`
- `Local Storage/write`
- `Local Storage/clear`
- `Notifications/send_push_notification`
- `Notifications/cancel_push_notification`
- `Permissions/request_device_permission`
- `Permissions/request_remote_permission`
- `Permissions/authorize_remote_permission`
- `Preimage/lookup_subscribe`
- `Preimage/submit`
- `Resource Allocation/request`
- `Signing/create_transaction`
- `Signing/create_transaction_with_legacy_account`
- `Signing/sign_raw_with_legacy_account`
- `Signing/sign_payload_with_legacy_account`
- `Signing/sign_raw`
- `Signing/sign_payload`
- `Statement Store/subscribe`
- `Statement Store/create_proof`
- `Statement Store/submit`
- `Statement Store/create_proof_authorized`
- `System/handshake`
- `System/feature_supported`
- `System/navigate_to`
- `Theme/subscribe`

Deliberately unavailable methods:

- all five product-initiated Chat methods, because the CLI installs no
  `ChatPlatform` for the `App` execution kind these reports run under;
- the product-initiated `Renderer/action_subscribe`, because
  `renderer_access_for` grants product Renderer access only to a `Worker`
  execution and these reports run the CLI as `App`; the host-initiated
  `Renderer` render subscription opens only on a signing host serving Pocket,
  which these reports do not run;
- the product-initiated `Renderer/failure_subscribe`, which reports only on the
  Pocket cards a `Worker` execution draws, so these reports never hear from it;
- all nine Coin Payment methods, which answer `CallError::Unsupported`; and
- all four Payment methods, which answer typed `Unknown` domain errors.

A successful `System/feature_supported` call returns `true` for the People,
Bulletin and Asset Hub genesis hashes of the host's stack, the chains
`Chain/get_chain_info` answers for, and `false` for anything else. A materials
question returns `false` here: only a signing host serving Pocket
(`--execution-kind worker` with `TRUAPI_POCKET_CARDS`) answers `true`, because
it resolves the materials of every face its Worker renders as a phone does. The
core answers it. Success means the method is wired, not that every feature is
present.

### 15.2 Platform-specific semantics

Navigation logs the requested URL at debug level and returns success; it does
not open a browser.

Notification ids start at `1` per process. A future `scheduledAt` value is
treated as Unix milliseconds and delivered by a Tokio timer. At most 64
notifications may be pending. Cancelling an unknown/already-delivered id is a
successful no-op.

A preimage lookup the core cannot answer from its own cache goes to the
network's Bulletin node, by CID over `bitswap_v1_get`. A miss is asked again
every 6 s until the blob lands; a request the node can never answer ends the
lookup with an error. The core also owns the real Bulletin client and a
separate 16 MiB insertion-ordered preimage bridge for read-after-write
behavior.

The core keeps up to 64 statements products submitted, shared across the
products of a host and dropped oldest first. A product's own subscriptions see
its kept statements before the Statement Store serves them; other products
never see them. A kept statement is dropped once any remote subscription
reports it or once its expiry passes, and one already expired when submitted
is not kept.

## 16. Entropy, accounts, and authority policy

The signing host uses raw BIP-39 entropy. Product entropy applies three
BLAKE2b-256 layers:

1. keyed root source using domain `product-entropy-derivation`;
2. a product layer keyed by the hash of the normalized product id; and
3. a caller-context layer keyed by 1 to 32 context bytes.

During pairing, only the pre-hashed root entropy source is shared with the
pairing host. Therefore paired and direct hosts derive the same value only
when all three are the same:

- signing account/root entropy;
- normalized product id; and
- context bytes.

Product accounts, entropy, and Ring-VRF contexts reject cross-product use
unless the core policy and any required user confirmation allow it.

Same-product Ring-VRF alias/proof requests follow the signing-runtime policy
and do not add a CLI-only prompt.

## 17. Approvals and security behavior

### 17.1 Prompt policy

Without `--auto-accept`, platform approval is deny-by-default.

The interactive signing host accepts `/approval`, `/approval manual`, and
`/approval automatic`. The bare command reports the current mode. A setter
changes every future platform confirmation except an Honour sheet and remains
active when a session or identity switch rebuilds the runtime. The setting is
process-local and is not written to session state. A new process derives its
initial policy from `--auto-accept` again.

In the TUI it uses the approval card described in section 9. In plain mode:

- stdin must be a TTY;
- action confirmations offer `[y] Approve` and `[n] Reject`;
- permissions offer `[o] Allow once`, `[a] Allow always` and `[n] Deny`;
- full words (`yes`, `once`, `always`, `no`) are also accepted; and
- EOF, invalid input, or non-TTY stdin rejects.

Approval summaries exist for:

- SCALE payload signing;
- raw-data signing;
- transaction construction;
- account alias derivation;
- account proof creation;
- identity disclosure;
- resource allocation;
- preimage submission;
- cross-product account access;
- device permission;
- remote permission; and
- Honour vote, clear and notice.

Remote permission summaries identify the domains or capability requested. Domain
grants cover all ports, including local services. Device prompts identify the
capability. Permission reviews preserve Allow once without writing a permanent
grant; ordinary action confirmations remain Boolean.

Raw signing payloads are hidden from approval summaries. Proof summaries show
only product and message length.

### 17.2 Auto-accept

`--auto-accept` approves actions and returns Allow always for permissions. It emits:

```text
✓ Approved <action> automatically
  <redacted summary>
```

It does not bypass product-id validation or core authorization rules.

No policy answers an Honour sheet: a vote, a clear and a notice always prompt, so without a terminal they are declined. A `test-host` build reads `TRUAPI_APPROVE_ACTIONS` and `TRUAPI_DECLINE_ACTIONS`, each a comma-separated list of approval actions such as `cast Honour vote`. A listed action is approved or declined before any policy applies, and an action in both lists is declined.

### 17.3 Sensitive state and output

The dedicated pairing-link event necessarily prints the complete deeplink in
plain mode and shows it in the live TUI. Treat captured output as sensitive.
Transcript copies and submitted-command dividers redact it.

Mnemonics are never intentionally printed, but auto-managed mnemonics are
stored in plaintext `accounts.json`. That file is local test secret material,
not production custody: every built-in network is a test network (§14.1), and
a `--stack` is assumed to be one.

`debug` and especially `trace` can include decoded product payloads and
transport metadata. Do not publish trace logs from sensitive test accounts
without review.

## 18. Events, output, and logging

### 18.1 Human output

v0.1 has one human output format. There is no JSON or JSONL mode.

Outside the TUI:

- lifecycle and command results use stdout;
- tracing and many diagnostics use stderr through the tracing writer;
- Clap and explicit invocation errors use stderr; and
- script stdio is inherited in top-level `--script` mode.

Representative output:

```text
• Listening for product frames
  ws+unix:/tmp/truapi-host-…/frames.sock
✓ Paired
✓ Signing host ready
◌ Script running
✓ Script finished
```

The same `SystemEvent` presentation code supplies plain and TUI wording.
Passing `--frame-listen 127.0.0.1:0` instead reports
`ws://127.0.0.1:<allocated-port>`.

### 18.2 Lifecycle events

The CLI exposes events for:

- frame listener readiness;
- signing-host readiness;
- exhausted signer-account rotation;
- responder start/stop/failure;
- product connection reset after session/profile replacement;
- personhood ring discovery;
- wallet and device allowance preparation/results;
- notification scheduling/delivery/cancellation;
- pairing link/authentication/connection/disconnection/failure;
- script start/exit;
- session status/create/switch;
- log-level change; and
- transcript copy.

### 18.3 SSO transcript

SSO summaries use a dedicated tracing layer and remain visible at every log
level. Request and response events with the same Statement Store request id
update one transcript row.

When available, rows contain:

- humanized request name;
- statement request id;
- remote/response message id;
- protocol outcome;
- elapsed milliseconds; and
- encoded error reason.

Fallback SSO summary text is still shown when structured fields are absent.

### 18.4 Log filtering

Startup selects an explicit `--log-level` or `TRUAPI_HOST_LOG` value first,
then the level saved by `/log`, then `info`. A valid `RUST_LOG` replaces that
scoped startup filter, and its trimmed value replaces the selected level in the
status bar. `/log` replaces the startup filter and status value with the
selected level, then saves it under `<base-path>/v2` for later launches.

Without `RUST_LOG`, the selected CLI level applies to:

- `truapi`
- `truapi_host`

Other targets remain at `warn`.

The following noisy targets are always hidden from the ordinary CLI log layer:

- `truapi::sso_transcript` (handled by its dedicated layer);
- `rustls` and its children; and
- `tungstenite::protocol` and its children.

Logging ANSI is disabled before messages enter the transcript.

## 19. Diagnostic commands

### 19.1 `identity-check`

```text
truapi-host identity-check \
  --mnemonic <BIP-39> \
  [--network paseo-next-v2]
```

The command derives and queries two accounts:

- root; and
- RFC-0028 `//product//peopl.<tld>/index_bytes(0)`, `<tld>` being the selected
  network's dotNS TLD (`paseo` for `paseo-next-v2`, `testnet` for `previewnet`,
  `dot` for `pcf-devnet`).

For each it prints one of:

```text
IDENTITY_FOUND path=<path> account=<ss58> username=<name>
IDENTITY_NONE path=<path> account=<ss58>
IDENTITY_ERROR path=<path> account=<ss58> error=<reason>
```

Per-path RPC errors are printed and do not make the command itself fail.
Mnemonic parsing failures do fail the command. The mnemonic is not persisted.

### 19.2 `register-name`

```text
truapi-host register-name \
  --mnemonic <BIP-39> \
  --label <base-label> \
  [--network paseo-next-v2] \
  [--link-lite <name.NN> | --chat-key <65-byte-hex>]
```

Registers `label` as the full-person username of the mnemonic's RFC-0022
`peopl.<tld>` identity account, through `DotnsGateway.register_name` on Asset Hub.
The account must be a recognized full person: its ring-VRF key must be built
into a People-collection ring root on People, and Asset Hub's
`members-subscriber` must already hold that root revision (the command waits for
it). The People ring, its members and its root revision are read at one
finalized People block.

`--link-lite` links the new name to a dotted lite username, inheriting that
name's chat key; without it and without `--chat-key`, the account's own lite
username (from dotNS) is linked. `--chat-key` registers standalone with the
given ECDH key. The two are mutually exclusive.

The transaction is a General (v5) extrinsic authorized by the `AsDotnsGateway`
extension: `RegisterFullName { proof, ring_index, revision, signature }`, where
`signature` is the account's sr25519 signature over the inherited-implication
digest and `proof` the ring-VRF membership proof, built for the `revision` read
above. `RestrictOrigins` carries `true`. Success prints:

```text
REGISTER_SUBMITTED label=<label> block=<hash>
REGISTER_ALIAS alias=0x<alias>
REGISTER_CONFIRMED label=<label> full_username=<name>
```

`REGISTER_ALIAS` is printed once `DotnsGateway.AccountAlias` records the
account, `REGISTER_CONFIRMED` once the dotNS contracts return the name (or
`<pending>`). Before signing: the label must be unminted on `DotnsRegistrar`;
another account must not hold the first active reservation in the label's
reservation queue on `DotnsPopController`; the account must not already hold a
`DotnsGateway.AccountAlias`; a linked lite username must be owned by the
account per `DotnsGateway.LiteLabelOwner`; and runtimes whose
`RegisterFullName` shape differs are rejected.

A gateway claim clears at most `MAX_QUEUE_STEPS_PER_CALL` expired or emptied
reservations from the front of the queue, and a reverted claim keeps none of
that clearing. The command reads the queue again after the ring revision wait,
right before the claim. When more of them stand in front of the claim then
(dotNS 1.1.0 and later), it first clears the queue with
`DotnsPopController.expireReservation(label)`, sent as a `Revive.call` signed by
the account, with the weight and storage deposit limits of a dry-run from it.
The fee and the storage deposit are paid in PGAS. When the account holds less
than one claim's worth of PGAS (`Pgas.PgasClaimAmount`), or the dry-run fails
because the account cannot fund the deposit, the command claims PGAS into the
account with the same People ring membership (`Pgas.claim_pgas`, one daily
slot) and dry-runs again. Any other dry-run failure stops the command. After
the call is finalized, it reads the queue again and stops if the claim would
still revert. Clearing prints, before `REGISTER_SUBMITTED`:

```text
REGISTER_QUEUE_BLOCKED label=<label> dead=<count>
REGISTER_PGAS_CLAIMED block=<hash>
REGISTER_QUEUE_CLEARED label=<label>
```

`REGISTER_PGAS_CLAIMED` appears only when a claim was needed.

### 19.3 `alloc-check`

```text
truapi-host alloc-check \
  --mnemonic <BIP-39> \
  [--network paseo-next-v2] \
  [--target <32-byte-hex>] \
  [--submit]
```

It prints:

- runtime spec version;
- transaction version;
- genesis hash;
- per personhood collection, the derived bandersnatch member key;
- per collection, the ring whose root holds the member key, or a single
  onboarding-pending line when no collection's ring holds it;
- current allowance period;
- target account;
- per collection, the free or already-allocated slot, a scan error, or a note that
  the chain does not offer that collection; and
- the submission result, naming the collection the slot was taken in, when
  requested.

Each collection is a separate alias space with its own slot budget, so the scan
reports one table per collection rather than one combined table.

Without `--target`, the target is all zeroes and the command is scan-only.
`--submit` requires an explicit 32-byte target. `0x` is optional on target
hex.

Submission uses the shared metadata-driven `set_statement_store_account`
implementation, pooled across every collection whose membership the signer can
prove. An allocation already held in any collection is reused. When every
collection is full it replaces the globally oldest replaceable slot across all of
them; on-demand allocation for a product reports exhaustion instead.

A registration prints

```text
REGISTERED in <collection> seq=<seq> ring_index=<index> block=<inclusion hash> best=<best hash>
```

only once an allowance that is not depleted (neither `max_count` nor `max_size`
is 0) is readable at the best block of the People node the command is
connected to, the state that node checks a statement against. `best` is that
block. The extrinsic's block may be on a fork the node has not made best yet;
when no best block has such an allowance within 60 seconds the command fails
instead.

## 20. Exit status and shutdown

| Status | Meaning |
| --- | --- |
| `0` | Successful command, diagnostic, or script. |
| `1` | General runtime/state/network error, invalid product at runtime construction, or failed `exec` script. |
| `2` | Clap/explicit invocation error, non-TTY interactive use, malformed slash command passed to `exec`, or runner connection timeout in top-level script mode. |
| child status | Top-level pairing/signing `--script` preserves a normal Bun exit status. |
| wrapped status | `dev` preserves a normally exiting direct launcher's status after descendant cleanup. |
| `130` | `dev` received SIGINT or SIGTERM and completed wrapped-command cleanup. |

Interactive command errors do not terminate the host. They finalize running
activities, display the error, and return to the command bar.

Dropping a `SigningHostSession` stops all of its background responders. Leaving
the TUI restores the cursor, bracketed-paste mode, alternate screen, and raw mode.
The frame accept task is aborted when its owning command body completes.

`dev` owns explicit SIGINT/SIGTERM orchestration and the wrapped-command
lifecycle described in section 6.6. Other commands have no global signal
controller. Interactive Ctrl-C is handled as a terminal key; external process
termination follows normal operating-system behavior.

Top-level `--script` uses `std::process::exit` after the frame-server scope has
ended. This preserves the child status but bypasses later Rust destructors.

## 21. Environment variable reference

| Variable | Scope |
| --- | --- |
| `TRUAPI_HOST_LOG` | Per-process `--log-level` override. |
| `TRUAPI_DEBUGGER_URL` | Default `--debugger` dial. |
| `TRUAPI_CHAIN_BACKEND` | Default `--chain-backend`: `rpc` or `light-client` (§14.3). |
| `RUST_LOG` | Full startup tracing filter. |
| `TRUAPI_HOST_BASE_PATH` | Default `--base-path`. |
| `TRUAPI_HOST_NO_UPDATE` | Any value disables the self-update check. |
| `TRUAPI_HOST_INSTALL_DIR` | Version store for a managed install. Read by the installer; the binary derives it from its own path. |
| `TRUAPI_HOST_BIN_DIR` | Directory the installer puts the `PATH` symlink in. |
| `TRUAPI_HOST_VERSION` | Version the installer installs, instead of the current stable one. |
| `TRUAPI_HOST_RELEASE_BASE_URL` | Release host for the installer and the updater, for mirrors and tests. |
| `HOST_CLI_SIGNER_MNEMONIC` | Mnemonic for `dev`, `signing-host`, `identity-check`, `register-name`, `alloc-check`, `pgas-check` and `attest` when `--mnemonic` is omitted. |
| `HOST_CLI_STACK` | Default `--stack`: a descriptor URL, a stack link or a local descriptor file (§14.1). Blank is unset; combined with `--network`, it is an error. |
| `HOST_CLI_ALLOW_RESERVED_VALUES` | Sets `--allow-reserved-values` (§4.4) unless blank, `0`, `false`, `no`, `off`, `n` or `f`. |
| `HOST_CLI_IDENTITY_BACKEND_TOKEN` | Bearer token for the identity backend's username routes. For registration its subject must be the candidate `peopl.<tld>` account. Unset, the CLI mints one itself through the backend's `auth/challenges` → `auth/token` sr25519 handshake with that identity key. |
| `XDG_STATE_HOME` | Preferred default state parent. |
| `HOME` | Fallback default state parent. |
| `VISUAL` | Preferred script editor. |
| `EDITOR` | Fallback script editor. |
| `TRUAPI_HOST_RUNNER` | Override `js/runner.ts`. |
| `NO_COLOR` | Disable CLI semantic colors and battery reporter color. |
| `COLORFGBG` | Infer TUI background color. |
| `COLORTERM` | Select true-color TUI rendering. |
| `FORCE_COLOR` | Force battery reporter color in non-TTY output. |
| `TRUAPI_BATTERY_REPORT_PATH` | Override battery report destination. |
| `TRUAPI_APPROVALS_LOG` | Append one line per decided confirmation to this file. |
| `TRUAPI_APPROVE_ACTIONS` | `test-host` builds only: approve these comma-separated approval actions before any policy applies (section 17.2). |
| `TRUAPI_DECLINE_ACTIONS` | `test-host` builds only: decline these comma-separated approval actions, also when `TRUAPI_APPROVE_ACTIONS` lists them. |
| `TRUAPI_NAVIGATIONS_LOG` | Append one JSON line `{"url","at"}` (`at` in Unix milliseconds) per `navigate_to` destination the host accepted. Unset, nothing is written; set, a transcript that cannot be written fails that `navigate_to` call. The terminal UI shows each accepted destination either way. |

## 22. Current v0.1 operational constraints

These are part of the as-built specification:

- `--network` selects only `paseo-next-v2`, `previewnet` and `pcf-devnet`; any other network runs through `--stack`;
- product scripts require Bun; installed releases include a self-contained runner;
- there is no structured/JSON output mode;
- there is no `--version`;
- there is no script timeout option;
- commands other than `dev` have no global signal-aware graceful-shutdown controller;
- onboarding can wait for the fixed identity/ring polling windows;
- session/core/product state has no inter-process mutation lock;
- unreadable core storage blocks access to both settings and pairing secrets;
- non-loopback product listeners can bind but reject every TCP frame peer;
- product text WebSocket frames are accepted as protocol bytes;
- product-frame outbound queues are unbounded;
- unknown chain genesis hashes fall back to People;
- interactive child ANSI styling is stripped rather than parsed; and
- pairing and signing state are local plaintext test state.

## 23. Verification contract

The implementation is covered by:

- CLI unit tests for parsing, completion, TUI rendering, storage, accounts,
  products, sessions, approvals, and platform behavior;
- process-boundary tests for help, non-TTY rejection, product reporting,
  session restore, cached signer activation, and bare-script safety;
- `truapi` runtime, protocol, cryptographic vector, and integration
  tests;
- shared container, script-runner/Bun diagnosis and packaged-runtime tests;
- paired and direct `battery.ts` runs, both driven by `scripts/battery.sh`; and
- checked-in compatibility reports:
  - `explorer/diagnosis-reports/spa/pairing-host-cli.md`
  - `explorer/diagnosis-reports/spa/signing-host-cli.md`

The reports currently have identical method results apart from their title:

- 65 rows: 52 succeeding methods and 13 failing ones;
- 9 Coin Payment methods, which answer `CallError::Unsupported`; and
- 4 Payment methods, which answer a typed `Unknown` domain error.

The Chat surface does not appear: it requires a `Chat` execution, and these are
SPA reports. Two caveats on the checked-in reports: the enumeration in 15.1
lists 45 methods and predates later additions to the surface, and only the
signing-host report carries measured `Unsupported` Coin Payment details — the
pairing-host report still records the older `HostFailure` shape, because the
pairing phase needs a personhood ring member before it runs any method. It
refreshes on the next `make e2e-pairing-cli` run from such a signer.

Recommended local verification after CLI changes:

```sh
cargo +$(cat nightly-toolchain) fmt --check
cargo clippy -p truapi-host-cli --all-targets -- -D warnings
cargo test -p truapi-host-cli
cargo test -p truapi-host-cli --bin truapi-host caller_configuration_cannot_execute_before_the_sandbox -- --include-ignored
bun test js/container/src scripts/cli-runner-package.test.ts
git diff --check
```

The launcher regression requires Bun and is ignored by ordinary `cargo test`.
CI runs it explicitly with the same command above.
