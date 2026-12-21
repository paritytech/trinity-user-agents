# truapi-host-cli

Headless TrUAPI hosts for local end-to-end testing, built on `truapi`.
They replace the external signing-bot service: two CLI processes take the two
host-spec §B roles and pair over the **real People-chain statement store** (the
same node an iOS/web client uses), so tests run against a real signer with no
Novasama-operated dependency.

See [SPEC.md](SPEC.md) for the complete as-built v0.1 behavior and engineering
contract.

Either host can be driven by a **product script** you write: a JS/TS file that
receives a global `truapi` (the `@parity/truapi` client, scoped to a product id)
and calls it like any product would. With `--script`, the CLI runs the script
and exits with its status. Without `--script`, both roles open a full-screen
terminal UI when stdin and stdout are TTYs.

One binary, `truapi-host`:

| Command | Role |
| --- | --- |
| `pairing-host` | Seedless host: serves product frames, emits pairing deeplinks, and can run product scripts. |
| `signing-host` | Wallet-local host: owns signer identity, can run product scripts, decodes copied pairing QR images or accepts deeplinks, registers statement allowance on-chain, signs. |
| `dev` | Run a local development product with the shared container loaded by a script tag. |
| `identity-check` | Probe the root and the network's `peopl.<tld>` identity account for a registered username (read from the dotNS contracts on Asset Hub). |
| `register-name` | Register a full-person username via `DotnsGateway.register_name` on Asset Hub, linked to a lite username or standalone with a chat key. |
| `alloc-check` | Diagnose (or `--submit`) on-chain statement-store allowance: ring membership, chosen slot, and the `set_statement_store_account` extrinsic. On a full period it prints each occupied slot's age and which one would be replaced. |
| `pgas-check` | Diagnose (or `--submit`) an Asset Hub PGAS allowance claim: ring membership on People, whether Asset Hub has imported that ring revision, the day's first unclaimed slot, and the `Pgas.claim_pgas` extrinsic. |
| `attest` | Attest a given mnemonic's `peopl.<tld>` identity for a lite username, wait for its ring membership, and print `{address, publicKey, liteUsername}` as JSON. For e2e suites that hold their own mnemonics. |
| `network-check` | Resolve the network (`--network` or `--stack`) and print it as JSON, without contacting a chain. |
| `stack` | Trinity stack descriptors: `keygen`, `publish` a model to `.well-known/trinity-stack.json`, `verify` a link, URL or file, `bundle` the copy a host build ships, and print a pointer's `link` and QR code. The rules come from the [`trinity-stack`](../trinity-stack) crate. |
| `materials` | `resolve` a card face's materials as a phone would: each node loading, ready with its shaders, or drawn plain and why. Checks a material end to end without a phone. |

The repository's `make e2e-dotli` target builds this binary and runs the
dotli/playground Diagnosis suite with a non-interactive signing-host responder.
It verifies the initial pairing, remote signing, host sign-out, and
same-account reconnect without the external signer-bot service.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/paritytech/trinity-user-agents/main/scripts/truapi-host-installer.sh | bash
truapi-host signing-host
```

Prebuilt binaries exist for `aarch64-apple-darwin`,
`x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`. The Linux
binaries are statically linked, so they run on any distribution. The installer
puts each version in `$XDG_DATA_HOME/truapi-host/versions/<version>/` and
symlinks `~/.local/bin/truapi-host` through a `current` link, so an update only
moves that one link.

| Variable | Effect |
| --- | --- |
| `TRUAPI_HOST_VERSION` | Install this version instead of the current stable one. |
| `TRUAPI_HOST_INSTALL_DIR` | Version store, default `$XDG_DATA_HOME/truapi-host`. |
| `TRUAPI_HOST_BIN_DIR` | Directory the `PATH` symlink goes in, default `~/.local/bin`. |
| `TRUAPI_HOST_PRESERVE_CARGO_INSTALL` | Leave a `cargo install` copy in place instead of removing it. |

Product scripts (`--script`, `/script`) work from an installed binary: the
archive ships a self-contained `runner.js` with the `@parity/truapi` client and
shared web API permission checks bundled in, plus `script-types.d.ts` for the
globals it injects. You still need `bun` on `PATH`, since it executes the runner
and your script. The development container is shipped separately as
`sandbox-assets/container.js`.

Product frames use a private, per-process WebSocket-over-Unix-domain-socket by
default, so starting either host does not reserve a TCP port. Pass
`--frame-listen 127.0.0.1:0` to expose an ordinary loopback WebSocket instead;
this is required for browser clients, which cannot open filesystem sockets.

### In GitHub Actions

```yaml
- uses: paritytech/trinity-user-agents/.github/actions/install-truapi-host@truapi-host-cli-v<version>
- run: truapi-host --version
```

Every CLI release tags the action as `truapi-host-cli-v<version>`, and the
action installs the CLI version of the commit it is checked out at, so that tag
installs that release. On a branch it installs the version that branch's
`Cargo.toml` names, which only exists once that version is published. Pass
`version: latest` to install the current stable release instead, or any
published version such as `version: 0.29.0`. The action works on the same
platforms as the installer, puts `truapi-host` on `PATH` for the rest of the
job, sets `TRUAPI_HOST_NO_UPDATE=1` so the binary does not update itself
mid-job, and outputs the installed `version` and the binary's `path`. A remote
`uses:` downloads the repository at that ref, about 25 MB, so a job with a
large matrix pays that per job.

### Staying current

A managed install checks for a new release at most once every four hours,
alongside whatever command you ran rather than delaying it, and installs it into
the version store. A command that finishes first waits for the download, so even
a one-shot run lands the update; it prints a line while downloading. The running
process is never replaced underneath itself: the new version takes effect the
next time you start `truapi-host`, and the CLI says so when one is waiting.
`stack` skips the check, since it runs inside builds and publish jobs.
Every archive is checked against its published SHA-256 before it is unpacked.

```bash
truapi-host update            # check and install now
truapi-host --version         # what is running
TRUAPI_HOST_NO_UPDATE=1 ...   # never check
```

Binaries that the installer did not put in place — a `cargo install` copy, a
source build, a distro package — are detected and never modified. A local build
says so on every run and prints the install command, since it otherwise looks
identical to a managed install that is quietly up to date.

The two install routes shadow each other depending on `PATH` order, so each one
clears the other: installing removes a `cargo install` copy, and
`make headless install` removes a prebuilt install first. To remove a prebuilt
install without replacing it:

```bash
curl -fsSL https://raw.githubusercontent.com/paritytech/trinity-user-agents/main/scripts/truapi-host-installer.sh | bash -s -- --uninstall
```

`make e2e-cli-update` exercises the whole chain locally: it packages the binary,
serves a fake release over loopback, installs it with the real installer, and
updates it. Nothing contacts GitHub.

### State directory

Reserved identities derive under `peopl.paseo` on `paseo-next-v2`,
`peopl.testnet` on `previewnet`, and `peopl.dot` on `pcf-devnet`.
Managed host state lives under `<base-path>/v2`, including accounts,
sessions, pairings, core and product storage, and log
preferences. The CLI appends `v2` to both the default base path and a path set
through `--base-path` or `TRUAPI_HOST_BASE_PATH`. For example,
`--base-path ./truapi-host-paseo` uses `./truapi-host-paseo/v2`.
The state holds keys and mnemonics, so on Unix only its owner can read it;
[SPEC.md](SPEC.md#138-write-and-corruption-behavior) says which files that
covers and what an install made by an older version keeps.
New script projects live separately under `<base-path>/scripts` so clearing
host sessions does not delete them.

Each stack has its own directory under `v2`. A built-in network uses its name,
such as `v2/paseo-next-v2`, also when `--stack` gives its link or URL. Any other
stack gets `stack-` plus a hash of its key, or of its URL or file path when it
has no key. So a fork starts with none of its source's sessions, accounts,
pairings or stored data.

A local file is identified by its full path. Moving or renaming it, or using a
copy in another checkout or a temporary file, starts from scratch, and the CLI
does not say why. The default session's accounts are in
`v2/<state_directory>/signing-host/accounts.json`. An `accounts.json` directly
under `v2`, from earlier releases, is not read. `truapi-host network-check`
prints the directory name as `state_directory`, and SPEC.md §13.1 has the rest.

The CLI leaves previous host state outside `v2` untouched and unused, and starts
normal onboarding automatically. There is no state migration. Pair devices
again; sign out first on any paired host that still uses an old identity.
Existing `.dot` personhood membership does not transfer to the new keys.

Each signing-host session keeps a core database, `core.sqlite3`. When a newer
truapi-host wrote that file, or it is damaged, the signing host stops and prints
the `rm -f` command that deletes it. Running that command starts the session
with an empty core database and keeps its accounts and pairings.

### Building from source

A source build resolves the product-script runner from the checkout, so it also
needs the generated `@parity/truapi` sources. (An installed release ships its
own bundled runner and does not.) Dev also needs the container bundle generated
by `make headless` or `make cli-runner`. To build and install the CLI yourself:

```bash
make headless install  # build dependencies and install truapi-host once
truapi-host signing-host
```

Requires stable Rust, nightly Rust with rustfmt, Node.js 22 or newer, and Bun. The target installs missing workspace
build tools and regenerates Rust and TypeScript sources on every run, including after updating an existing checkout.

### Browser products

`truapi-host dev` is one command for "run this product as if it were inside a
host". It starts a signing host on loopback, waits for the signer, then runs the
wrapped development command with the host already live:

```bash
truapi-host dev -- yarn dev
```

The product reaches it through a development-only tag, which the host serves
itself:

```jsx
{process.env.NODE_ENV === "development" && (
  <script src="http://127.0.0.1:9955/bootstrap.js" />
)}
```

That script installs the SDK bridge and the shared `js/container` sandbox
synchronously. Keep it before application scripts, without `async` or `defer`.
Each SDK builds its own client over the injected `__HOST_API_TRANSPORT__`
and keeps it across reconnects. SDK calls and sandbox permission checks share
one host WebSocket and its temporary permissions.
`/script` uses the same fetch and WebSocket permission checks in Bun, and the
XHR wrapper when that API is available. Dev keeps automatic approvals, and the
app server handles assets and hot reload. `--app-port` names the development
server's port when it is not 3000, and the product id defaults to that origin, so the host and the
product cannot disagree about who they are. `--port` changes the bridge and
frame port, but the development-only tag must change to the same value.

On Unix the development command starts in a process group owned by the CLI. If
the direct launcher exits, or the CLI receives SIGINT or SIGTERM, the CLI sends
SIGTERM to the complete group, waits up to five seconds, then sends SIGKILL if
anything remains. This catches the intermediate processes that package
managers put in front of the actual dev server. A natural launcher exit keeps
its exit status; an interrupted run exits with status 130. Non-Unix platforms
stop and reap the direct child.

A host that should outlive the development server, or one whose confirmations
you want to approve by hand in the terminal UI, is the same host started
directly with your development server run separately. Every host mode serves the
bridge script, so the product tag is unchanged:

```bash
truapi-host signing-host --frame-listen 127.0.0.1:9955 --product-id my-product.dot
```

For an API connection without installing the container, a product can call
the SDK directly before anything else touches the client:

```ts
import { connectWebSocketHost } from "@parity/truapi/sandbox";

connectWebSocketHost("ws://127.0.0.1:9955");
```

TCP frame connections are accepted only from loopback peers. Browser WebSocket
requests must also carry a `localhost` or loopback-IP `Origin`. WebSocket is not
subject to CORS, so without both checks another page or remote non-browser
client could drive a host that auto-approves confirmations. Unix-socket clients
and loopback TCP clients that send no `Origin` are treated as local processes.

The product is then detected as hosted and holds the real product account for
its own name, so signing, statements, entropy, permissions and storage
all take their production code paths with no phone involved. `--product-id` is
not optional: the host derives the product account from it and refuses to _sign_
for any other product id, and a mismatch only surfaces later, as a
`PermissionDenied` on the first signature.

Two players on one machine means two hosts, each with its own session and port
(`--session bobsmith --frame-listen 127.0.0.1:9956`), and a second product instance
pointed at the second port. Sessions isolate the signer, the storage and the
permissions.

The signing host opens an interactive terminal where you can type `/pair` and
press Ctrl-V, use the terminal's paste shortcut, or drop an image file. You can
also provide an image file or deeplink with `/pair <value>`, run `/script`, or
use `/help` to discover the available commands. It uses `--mnemonic` /
`HOST_CLI_SIGNER_MNEMONIC` if set.
Otherwise it auto-selects or creates a stored account under `<base-path>/v2`
(default `$XDG_STATE_HOME/truapi-host/v2` or `~/.local/state/truapi-host/v2`),
attests it through the identity backend, waits for ring readiness, and rotates
when the current account exhausts Statement Store slots and no saved pairing
depends on its identity. A full period replaces the oldest slot past the runtime's
replacement cooldown, so rotation only happens when no slot is replaceable.

#### Chat workers

A chat product ships a headless worker beside its app, and on a phone the
worker talks to people through Chat. `dev` plays that phone too. It serves Chat
from a chat store of the core, as iOS and Android do, created empty for the run
and removed when it ends. An `App` connection is still refused Chat by the
core, so the app is unaffected. Point `--worker-bundle` at the worker's built
ESM file and open the chat page the CLI prints:

```bash
truapi-host dev --worker-bundle apps/worker/dist-dev/index.js -- yarn dev
# Chat surface: http://127.0.0.1:9955/chat
```

The frame port then also serves:

| Route                      | What                                                                                                                      |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `GET /chat`                | The chat page. It boots the worker from the two routes below when a bundle is configured.                                 |
| `GET /worker/bootstrap.js` | The bridge script, pointed at `/worker`.                                                                                  |
| `GET /worker/index.js`     | The bundle, read from disk on every request so a `vite build --watch` output is always current. A 404 when it is missing. |
| `WS /worker`               | A product frame socket for the same product and session, opened as the core's `Worker` (see below).                       |
| `WS /chat/ws`              | The page's view of the chat, as JSON text frames.                                                                         |

The newest page starts the worker. Its bridge gets a page-specific `/worker`
URL so a displaced tab cannot reconnect and replace it. Reload the page to
restart the worker. The connection holds the worker open in the core. The
header shows the connection count and the core's state: `Pending` until the
handshake succeeds, then `Running`. When the connection closes, the worker
returns to `Idle` unless another consumer, such as an open room, still needs
it. In that case the core waits for a new connection.

The page subscribes to `SqliteChatStore::observe_revisions` before reading
its snapshot. Commits from the worker, page or core outbox refresh the
view. A burst can produce one update. The CLI sends the room list when it
changes and reports individual message changes. Product-kept rooms use the
core's open window for message updates. The page and worker disconnect when
the runtime loses the store. A change of signing session also closes the
page socket. Deleting or redeclaring a room ends the open screen and pending
lookups, even if the product reuses the same room ID.

Only `dev` opts into `SqliteChatStore::with_reaction_details`. In either
storage mode, **Who reacted** asks the ready worker for the current room
and session. This does not enable `reactionDetails` on iOS or Android.

The page is the chat screen of a phone, drawn from what the store keeps for the
product that `dev` serves:

- **Chat list.** Each room with its name, icon and description, in the order
  the core gives a phone: pinned rooms first, then newest first. The line is
  an activity such as "Ben is typing", a newer reaction, the message the
  product's preview names, or the newest message the store holds ("You: " for
  your own). A heart marks unseen reactions. The badge is the one the product
  declared, or the count of unread messages.
- **Room.** `Text` and `RichText` (plain text with its links, and media as
  their HOP file, which the page does not claim), an `Event` as a centred line,
  a `Call` and a `Payment` as one line each, and a `Custom` body by its `alt`.
  Messages show "edited", status ticks, reactions (yours highlighted, click to
  toggle) and a reply quote that jumps to its message. A room with no messages
  shows the empty-room text of the product.
- **Menus.** The message menu has Copy, Reply, Edit for your own text and
  React. In a product-sourced room it also has Delete for your own message.
  **Who reacted** asks the worker for details in either kind of room when
  the room declares `reactionDetails`. The answer belongs to the current
  signed-in session. This option is specific to the CLI, not mobile hosts.
- **Footer.** `TextInput`, `Empty`, or a docked `Card`, which the page shows
  as no input.

In a host-stored room the product registered with
`chat.registerUserActions()`, the core sends your message, edit, reaction or
`Seen` to the worker as a `userAction`, and your message stays `Preparing`
until the worker answers. A refusal fails the message or undoes the change,
and the page shows the reason the product gave while the room is open. In
other host-stored rooms, the store keeps your change and the page sends your
message to every live worker as `MessagePosted` on `chat.actionSubscribe()`,
with peer `native`. `?room=<id>` opens a room as soon as the product declares it.

For a `productSource` room, the core requests pages from the worker and the
browser shows the resulting messages in order. Scroll to either end or use the
buttons there to load another page. A failed page offers Retry. Click a reply
quote to load and show its message. If the quoted message is unavailable,
the composer keeps your text. Pending sends appear at the newest end of the
window. Your edits and reactions show at once and are undone when the worker
refuses them. The page shows the reason of a refusal, and says so when the
host cannot tell whether the worker took an action. When the worker does not
answer, the room keeps the messages on screen and offers to ask again. These
rooms need no `chat.registerUserActions()`.

The core dispatches outbox messages for the signed-in account. If the user
signs out, a registered room cannot fall back to `MessagePosted`. For a
failed send, the message menu offers **Discard** and, when
applicable, **Retry** (same ID after the core gave up) or **Send as new**
(new ID for stale text after the room changed). A refusal shows the app's
reason if it gave one. The CLI does not run a sender or infer delivery from
the absence of an outbox entry.

The store keeps what a chat store of the core keeps. It refuses a
first-version `Actions`, `RichText`, `File` or reaction message from the
product, so the page draws no action buttons, and it sends no
`ActionTriggered` or `Command` to the worker.

Set `TRUAPI_CHAT_LOG=<file>` to have `dev` write what the store took from the
core (rooms, bots, messages, declarations and feed updates) and the messages
you send from the page, one JSON object per line. Each line names the product
it belongs to. A request the store refused is not written. For product rooms,
an accepted send is logged with `messageId: null` because the core returns an
outcome, not an ID. Acceptance can mean queued, not delivered. Without the
variable, `dev` writes no such file.

The worker runs as a module script in the page, so its console is the page's.
The **Logs** pane shows it: every line levelled from its `[INF]`/`[WRN]`/`[ERR]`
tag, filtered by substring, following the tail unless paused. Rooms, chat and
log are each a pane to show, hide or resize from the header, and the layout is
remembered across reloads.

On `/chat/ws` the host sends a `snapshot` (the rooms with their declarations
and chat list row, and their messages) first, then `rooms` when a room or the
list changes, `message` or `messageDeleted` as messages change, `refusal` for
the room the page opened, `window` for an open room whose product keeps its
messages, `roomClosed` when the open room is redeclared or deleted, `workers`
whenever a worker connects or disconnects, and `workerState` as the core's
state of the Worker changes. The page sends one operation per thing a person
does: `post` (with an optional `replyTo`), `edit`, `react`, `seen`, and `open`
for the room on screen. Both kinds of room accept `reactions` for a room
that declares details, plus `retry`, `sendAsNew` and `discard` with `roomId`
and `messageId`. For these outbox actions the answer's `applied` is false if
the choice no longer applies. An open product-sourced room also accepts
`older`, `newer`, `jump`, `reload` and `delete`. Each operation
but `open` carries the page's `reqId`, and so does its `answer`. In a room the
host stores, the answer of a post or an edit carries the stored message, and
the answer of a post also the `route` the store chose; a post the host sends
itself also carries the number of workers that took it, where 0 means none is
connected. In a room whose product keeps its messages, a message action
carries its `outcome` (`Done`, `Refused` with the reason, `QuoteUnavailable`
or `Unknown`). `Done` does not mean delivered. A
refusal of the host is an `error` with the same `reqId`. Without
`--worker-bundle` the page still shows the chat, but no worker serves it.
Other host modes serve none of these routes, and every plain HTTP route
refuses a peer that is not on this machine.

With `--execution-kind worker`, `signing-host` and `pairing-host` use an
in-memory chat host. Each product can configure its rooms, set metadata,
footers and previews, update the feed and delete rooms. A change of storage
mode clears the room's history and preview. Product-sourced updates leave
no local history. Neither role serves the browser page.

To test the page on macOS, use a checkout build (`make headless`), the
Playground's local dependencies and Playwright Chromium. From the repo root,
run `node scripts/cli-chat-e2e.mjs` with Node 22.13 or newer and Bun. The test
uses `sandbox-exec` to restrict network access to loopback, builds the
Playground Worker, and checks `!echo`, receipts, quotes and room isolation
with a scripted local peer. It uses a public test mnemonic and prints the
temporary directory that holds the isolated state. Set `CHROMIUM_PATH` to
use a local Chromium executable. Add `--product` for a product-kept room,
`--log` to check the transcript or `--retry` to stop the local relay and
retry the failed send under the same ID. Run with `--reactions` separately
to check **Who reacted** in both kinds of room with a test Worker that
declares `reactionDetails`.

### Interactive terminal UI

In a TTY, both hosts open the same scrollable transcript above a single command
bar. Host lifecycle events, tracing logs, every incoming SSO request, script
stdout/stderr, commands, and approval prompts all use that transcript, so
background output cannot overwrite input. The status bar shows the active log
value. On
`signing-host`, `--deeplink URL` opens the UI and starts the pairing response
after initialization.

Commands always start with `/`:

| Command | Result |
| --- | --- |
| `/pair` | Wait for a pairing QR image from Ctrl-V, terminal paste, or drag-and-drop (signing host). |
| `/pair <image-path>` | Decode a pairing QR from a PNG, JPEG, or WebP image (signing host). |
| `/pair <url>` | Validate and answer a `polkadotapp://pair?...` deeplink (signing host). |
| `/devices` or `/devices --list` | List every paired device saved for the active signing-host session. |
| `/devices --remove <statement-account-id>` | Disconnect and remove one paired device by its 32-byte statement account ID. |
| `/devices --remove <statement-account-id> --force` | Attempt to disconnect one paired device, then remove its local pairing even if notification fails. |
| `/approval` | Show whether signing-host confirmations are manual or automatic. |
| `/approval manual` | Prompt for every future signing-host confirmation. |
| `/approval automatic` | Approve every future signing-host confirmation automatically. |
| `/script` | Edit and run the remembered script, creating a project when needed. |
| `/script <path>` | Remember and run an existing JS/TS product script through the public frame endpoint. |
| `/script --run` | Rerun the remembered script without opening the editor. |
| `/script --edit` | Edit the remembered script without running it. |
| `/script --new [directory]` | Create a project in a new directory, then edit and run it. |
| `/login` | Start pairing for the selected product, show its QR code, and copy its deeplink to the clipboard. |
| `/logout` | Disconnect the pairing host and discard its old pairing keypair. |
| `/log <level>` | Save tracing as `error`, `warn`, `info`, `debug`, or `trace`, and apply it now. |
| `/product` | Show the currently selected product. |
| `/product <id>` | Switch the product used by future scripts and frame connections. |
| `/profile` | Resolve the active identity's public avatar metadata from dotNS (signing host). |
| `/profile <username>` | Resolve another username's public avatar metadata without provisioning an identity (signing host). |
| `/profile upload <image>` | Publish a local PNG, JPEG, GIF, or WebP image as the active identity's avatar (signing host). |
| `/search <prefix>` | List the usernames the network's identity backend holds under a prefix, with what Asset Hub records for each: the `DotnsGateway` pallet's `LiteLabelOwner` and `AccountNames` entries, and the username the dotNS contracts resolve for the account (signing host). Apps only find names whose `AccountNames` entry matches. |
| `/session` | Show the current session name, path, and user id (signing host). |
| `/session <name>` | Restore or create an isolated signing-host session, retrying unfinished setup even for the current name. |
| `/session --mnemonic "<phrase>"` | Import an existing signer as a durable session. |
| `/session --list` | List user sessions for the current network. |
| `/session --clear <name>` | Permanently clear one signing-host session. |
| `/session --clear-all` | Permanently clear every signing-host session for the current network. |
| `/help` | Show commands and keyboard shortcuts. |
| `/clear` | Clear the visible transcript. |
| `/copy` | Copy the retained transcript to the system clipboard. |
| `/quit` | Shut down cleanly. |

`/profile upload` requires an existing identity with a username. It accepts the
images the core loads: up to 2 MiB and 4096 pixels on each side. Quote paths
containing spaces, for example `/profile upload "pictures/my avatar.png"`.

The command acts as the identity's Humanity product, `peopl.<network TLD>`. It
calls the core's TrUAPI methods for that product in process, the same calls the
product makes: a smart contract allowance for account 0, then a preimage upload
of the image to Bulletin. Both go through the normal permission and confirmation
flow. It then updates the username's dotNS `profile` text record, signed with the
identity key. Unrelated entries are kept, and the record is not overwritten if it
changed during the upload. Profile reads and uploads also work through
`signing-host exec`, for example `truapi-host signing-host exec '/profile alice.01'`.

### Pasting a pairing QR image

Copy the QR image shown by the app, run `/pair` in an interactive signing host,
then press Ctrl-V or use the terminal's normal paste shortcut, such as Command-V
on macOS. Both forms read image pixels from the operating-system clipboard, so
the image is not converted to terminal text and the flow works inside tmux.

While `/pair` is waiting, you can also drag an image file into the terminal. If
the terminal inserts the path without submitting it, press Enter. Raw, quoted,
shell-escaped, and `file://` paths are accepted. `/pair <image-path>` remains
available for direct file input. PNG, JPEG, and WebP files are supported.
One-shot `exec` mode accepts an image path or deeplink but cannot wait for a
clipboard paste or drop.

Clipboard and file images are decoded in memory and are never written to a
temporary file. The decoder accepts regular and light-on-dark QR codes, including
the circular finder styling used by Polkadot apps. It distinguishes an image
without a QR code, an unrelated QR code, and multiple pairing codes. Copy another
image and paste again after a clipboard error, or press Ctrl-C to cancel.

Images are limited to 8192 pixels per edge and 24 million pixels. Image files are
also limited to 64 MiB. The decoded value must be exactly one valid
`polkadotapp://pair?handshake=...` proposal before it reaches the existing
pairing responder.

Typing `/` opens autocomplete. Up/Down selects a completion; with the menu
closed it navigates process-local command history. Tab inserts a completion,
and `/script` and `/profile upload` complete filesystem paths. Profile uploads
also complete quoted directories containing spaces. Enter submits `/session <name>`
as typed; use Tab first to insert a suggested exact session name.
Mnemonic characters are masked while
typing and mnemonic commands are never retained in command history or the
transcript. Ctrl-U/Ctrl-D scroll by half a
viewport, End restores auto-follow, Esc closes autocomplete, and Ctrl-C clears
input, cancels a running command, or exits when idle. Deeplinks are deliberately
not persisted in history across processes.

On `pairing-host`, `/logout` cancels an in-flight pairing, disconnects the
current signing host, and removes the old pairing identity. The next product
login request or operator `/login` generates a new keypair and emits a fresh
link that can be answered by another signing host. `/login` uses the current
`/product` selection, copies the generated deeplink to the system clipboard,
and remains interactive while the TUI renders a scannable QR code and pairing
progress. Product-driven login requests show the same QR code without changing
clipboard contents. The raw link remains in the transcript, and a terminal
that cannot fit the whole QR falls back to that link instead of wrapping or
clipping it. A clipboard or QR-rendering failure is reported without cancelling
pairing.
Logout does not clear product storage, scripts, or the selected product.

Both `pairing-host` and `signing-host` use the same interactive UI and command
bar. It uses a quiet, command-centered transcript: submitted
commands title full-width dividers, script stdout keeps the terminal's normal
foreground, stderr has a small error gutter, and lifecycle work updates
sentence-case status rows in place. A compact
`TrUAPI <role> host · 👤 <name> · 🌐 <network> (<chain-backend>) · 📦 <product>`
status sits below the writing bar, naming the `--chain-backend` in use; a narrow
terminal shortens the network name rather than the backend. Long product names
are ellipsized, while session and log
level stay out of that bar. A borderless, subtly backgrounded composer anchors
autocomplete and the `›` prompt while keeping the native cursor after the
input. When the input is empty, command guidance appears there as a placeholder
instead of occupying status space. Set `NO_COLOR=1` to remove semantic colors
and the surface fill without losing spacing, status symbols, or wording.

Non-interactive `--script` and `exec` runs use the same sentence-case event
copy and status symbols without the full-screen chrome. This keeps captured
logs readable while pairing URLs remain directly extractable by automation.
`/copy` copies readable transcript text without UI chrome or complete pairing
links. Captured script output is plain text: the host strips terminal control
sequences before adding child output to the transcript. Raw ANSI styling such
as bold is therefore not rendered in the full-screen UI.

Bare `/script` reopens the last script recorded for the active session,
including a path previously selected with `/script <path>`. If that file is
missing or the session has no script yet, it creates a Bun TypeScript project
under `<base-path>/scripts/`, outside the versioned session data. Projects
survive session clearing, including projects created with `--mnemonic`.
Each contains `script.ts`, host declarations, `package.json`, and `tsconfig.json`.
The starter runs the Product SDK quickstart: create an app, connect wallet
accounts, and write and read local storage. The runner supplies the SDK's host
connection automatically. The first open installs SDK and editor dependencies with
Bun. Successful setup saves a lockfile; later opens reuse
the installation without a network request. Setup errors or cancellation keep
the project so you can fix the problem and retry `/script`.

`/script --new my examples` creates another project at that relative path;
the directory must not already exist. `/script --edit` only edits, while
`/script --run` reruns without opening an editor. Paths may contain spaces.
Use `/script -- --run` to select a file literally named `--run`.

Missing npm imports are installed into Bun's cache at runtime. For editor types
and locked versions, add packages locally with `bun add`, plus separate types
when needed (for example, `bun add -d @types/lodash`). Check types with
`bun run typecheck`. The project's `package.json` entry
`"truapiHost": { "script": "script.ts" }` identifies its root, which is also
its execution directory. This remains true when copied or selected through
an explicit path. Update that entry when renaming the main script. Ordinary
existing npm/pnpm/Bun projects keep their dependencies, lockfiles, and the
CLI's original working directory; the host does not install into them.

The TUI temporarily yields the terminal to `$VISUAL`, then `$EDITOR`, or
`vi` when neither is set. After the editor exits successfully, the TUI is
restored and the saved script runs through the public frame endpoint. Editor
settings containing arguments, such as `EDITOR='code --wait'`, are supported.
Configure a waiting editor command: an editor process that returns immediately
also lets execution start immediately. Editor failure preserves the script
without running it. Managed projects open the editor from their project root,
so editor commands such as `bun run typecheck` use that project's dependencies.

New projects request the latest Product SDK, TypeScript, and Bun editor types.
The SDK is installed locally so its dependencies and editor types are available.
Choose your own version with `bun add @parity/product-sdk@<version>`, or remove
it with `bun remove @parity/product-sdk` when your script does not use it.
The project lockfile records installed versions. Host updates preserve existing
project dependencies.

Managed sessions isolate signer accounts, product/core storage, and permissions.
Once a signer identity is known, its public session name is the Lite username
and its files live under
`<base-path>/v2/<network>/<username>_signing_host`. Provisional named sessions
are promoted to that user-owned root. `--session workbench` and `/session
workbench` select the most recently created local session whose username base
is `workbench`. Creation order comes from the stored account timestamp, not the
numerical alias: `workbench.07` can be newer than `workbench.42`. Use the full
username, such as `--session workbench.42`, to select that exact session.
If that numbered username is not saved locally, selection fails without creating
another account.
Promoted sessions also retain their original names as aliases. The selected
username is remembered per network but is not repeated in the status bar as a
separate session field.
`default` remains only as a compatibility/bootstrap location until a username
is resolved. It is hidden from session completion and listing and cannot be
selected with `/session default`. User session names contain lowercase ASCII
letters, digits, `.`, `_`, or `-`; they cannot be paths. Switching prepares the
target while the old session remains active, then stops all responders for the
old session, resets product WebSocket connections, and restores every paired
device saved for the target session. Reload browser dev pages to connect to the
new runtime.

`/session --mnemonic "<phrase>"` brings an already-onboarded account into the
session catalog. The host derives its `peopl.<tld>` identity, reads any existing
full or Lite username from dotNS, falls back to the identity backend's assigned
username records when no dotNS mirror exists, and confirms its People or
LitePeople ring membership. This lookup is read-only and never registers a new
username. On success, the resolved identity username becomes the session name;
only an account absent from both sources uses a deterministic
`imported-<key fingerprint>` name and connects the account without username
metadata. The mnemonic is written to that session's `0600` account store and
the exact account record is restored on restart and when switching sessions.
An invalid phrase or an account without ring membership on the selected network
leaves the current runtime active. A username-less session can sign and connect, but
`account.getUserId()` cannot return a primary username until one source has a
record. Use the interactive command when practical: putting the same command in
`exec` also puts the phrase in your shell's arguments/history.

New auto-managed accounts use the session name as their Lite username prefix;
digits and separators are omitted. The derived base must contain at least six
lowercase ASCII letters. A new `/session foo` fails immediately with a too-short
username-base error, before network onboarding. For example, session `pgtest`
requests the base `pgtest` when no matching local session exists. `--session`
selects this base; there is no separate username-prefix option. `default` retains
the `headless` base. Existing saved accounts and aliases can still be selected
by their original names.
The backend assigns a numerical alias to the unchanged base. An exhausted base
reports an error; the CLI does not generate alternative bases or random suffixes.
The base is saved with the pending account, so retrying unfinished setup keeps
the same identity.
`--reserved-username <label>` additionally reserves a
full-person base name on dotNS for a newly created account, to be claimed later
with `register-name`; the CLI refuses labels the registrar has already minted and,
on dotNS 2.0.1 and later, labels under a live governance grant.
The selected username and last script reference are cached in `session.json`
inside the displayed session path. Legacy session-local scripts use a portable
filename; managed projects and explicit scripts use an absolute path. On restart
or session switching, an already-provisioned local signer is activated from disk without an
identity-backend or ring-membership round trip, and bare `/script` restores that
session's editor context. A session with no signer yet reports
`<not provisioned>` and the transcript prompts the user to run
`/session <name>`. Naming a session creates and connects its user if needed,
including when that name is already selected but setup is unfinished. Selecting
an already-connected session keeps its signer and product connections.
Inspecting with bare `/session` never starts network onboarding.

Each managed session stores all of its paired hosts in `paired-hosts.json`.
Mutations are serialized through `paired-hosts.json.lock`. `/pair` inserts or
updates the host selected by its statement account ID only after the encrypted
handshake response is submitted, and leaves every other responder running.
Interactive mode and `--serve` restore responders for all saved hosts at
startup. Transient responder failures and ended subscriptions are retried with
backoff. A remote `Disconnected` message removes only that peer's saved pairing
and responder.

Handled SSO request IDs are stored per signing identity and paired host. The
signing host records a request before executing it, so restarting or retrying a
responder acknowledges an unexpired duplicate without repeating its side
effects.
Missing or overly distant request expiry is bounded to the seven-day SSO
statement lifetime.

`/devices` and `/devices --list` show the saved statement account IDs in stable
order with available host and platform metadata. Interactive
`/devices --remove <statement-account-id>` asks for confirmation. The same
command through `exec` is an explicit one-shot removal and runs without another
prompt. Removal first submits `Disconnected` to the selected remote host. Only
after the statement store accepts it does it stop that responder, remove the
saved pairing, and stop its allowance renewal. A submission failure preserves all
local pairing state. The other saved pairings and the signing identity are
unchanged. For recovery when notification cannot be submitted, append
`--force`. The command still attempts notification first, but warns and
continues with local cleanup if that attempt fails or times out after 30 seconds.
Submission does not wait for the remote host to acknowledge receipt. The remote
host may continue to show stale connected state, but it cannot reach a responder
on this signing host.

`/session --clear <name>` permanently deletes that session's local signer
keys, session-local scripts, core/product storage, and permissions. Persistent
script projects under `<base-path>/scripts` are preserved. `/session --clear-all`
does the same for every signing-host session on the current network, including
the network's signing-host bootstrap state, while preserving other networks and
pairing-host state. Neither command deregisters an on-chain username. Neither
removes copies of the mnemonics either: a session gets a copy of the default
session's accounts when it is promoted, and an earlier release kept them in
`accounts.json` directly under `<base-path>/v2`. Delete that file by hand once
none is needed. The interactive UI
asks for `[y/N]` confirmation. `exec` treats the explicit one-shot command as
confirmation and runs it immediately. Clearing an inactive named session keeps
the host running; clearing the active session or all sessions stops the signing
host after its runtime and product connections have shut down.

Without `--session`, the session is the one the network's `current-session`
pointer names. When that pointer is missing or names a session that no longer
exists, the provisioned sessions decide instead: a base path holding exactly one
session with an account store reselects it, and a base path holding several is
refused with their names so `--session` can choose, rather than provisioning
another identity. A session directory without an account store is not an
identity and is never reselected. This makes one `--base-path` per caller the
supported way to hold a reusable signer.

Restore or create a signer at interactive startup with:

```bash
truapi-host signing-host --session aliceuser
```

Provisioning runs in the terminal UI, where progress and errors are visible.
If it fails or is cancelled, retry with `/session aliceuser`. Starting without
`--session` restores a cached signer but waits for an operation that needs one
before creating an account. `--serve` and script execution also ensure a signer
is ready.

In `exec` mode, `--session` selects the session for the slash command. Inspection,
listing, help, and clearing do not provision accounts. Use
`signing-host --session aliceuser exec '/session aliceuser'` to explicitly restore or
create the signer without opening the UI.

`--session` cannot be combined with `--account` or `--mnemonic`. A host
started with an explicit mnemonic reports an `ephemeral` session and does not
allow runtime switching.

Only one operational command runs at once, but SSO traffic and approvals keep
flowing while it runs. Without a TTY, use one-shot `exec` mode (parent options
come first):

```bash
truapi-host signing-host exec '/session'
truapi-host signing-host exec '/session --clear alice.01'
truapi-host signing-host exec '/session --clear-all'
truapi-host signing-host --auto-accept exec '/script ./js/scripts/ring-vrf-smoke.ts'
truapi-host signing-host exec '/pair polkadotapp://pair?handshake=...'
truapi-host signing-host --session alice.01 exec '/devices'
truapi-host signing-host --session alice.01 exec '/devices --list'
truapi-host signing-host --session alice.01 exec '/devices --remove 0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'
truapi-host signing-host --session alice.01 exec '/devices --remove 0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef --force'
```

`exec` does not enable raw mode or emit terminal controls. Command results go
to stdout, diagnostics go to stderr, and the process exits when the command
finishes. `/pair` finishes when the paired host disconnects. Until then it
restarts its responder after a failure instead of exiting, so stop it with
Ctrl-C or SIGTERM. It exits with an error when the session cannot be served at
all, for example without an active local session. Starting `signing-host` without `--script` or `exec` while
either stdin or stdout is not a TTY is an invocation error unless `--serve` is
used.
The existing `--script` one-shot mode remains supported. Neither one-shot mode
restores saved responders. Only a deeplink supplied for that run is answered,
and a managed session still saves that pairing for a later interactive or
`--serve` run. By contrast, an explicit startup mnemonic has no managed session,
so its pairing runs only for the current process and `/devices` is unavailable.

## Writing a product script

A product script is top-level JavaScript or TypeScript (an ES module) run by
Bun. It can import npm dependencies available beside the script or in a parent
project. Before importing it, the runner installs the same fetch and WebSocket
permission wrappers used by `dev`, plus the XHR wrapper when that API exists.
Rust decides Allow once, Allow always or Deny; domain grants cover all ports.
Public SDK calls and permission checks share one product execution.

Scripts retain Bun/Node filesystem, environment, subprocess and import access.
Both CLI flows use ordinary SDK authorization requests to test permissions on
patched web APIs. Product code can deliberately bypass these development checks,
including through native networking in Bun. Native hosts retain their separate
authorization protection.

Start the host with the product id used by the SDK quickstart:

```bash
truapi-host pairing-host --product-id my-app.dot
```

Use `/login` to connect a signing host, then `/script` to open the starter:

```ts
import { createApp } from "@parity/product-sdk";

const app = await createApp({
  name: "my-app",
  logLevel: "info",
});

// Connect to host-provided accounts.
const { accounts } = await app.wallet.connect();

console.log("Connected accounts:", accounts);

// Persist a value. Namespaced under the app name in host storage.
await app.localStorage.set("lastVisit", new Date().toISOString());

const lastVisit = await app.localStorage.get("lastVisit");
console.log("Last visit:", lastVisit);
```

The SDK resolves `my-app` to the wallet product `my-app.dot`, so keep the app
name and host product id aligned. The quickstart uses default cloud storage
on Paseo, the CLI's default network. When signed out, wallet connection can
return an empty account list. Existing projects use the same ordinary SDK
imports and their installed dependencies. Check a managed project with
`bun run typecheck`.

Await all work, including subscription completion: the script process exits
when its module and optional default function finish. After losing the host
connection, rerun the script.

For direct TrUAPI calls, the runner also injects three globals:

- **`truapi`** is the `@parity/truapi` client connected to the host and
  scoped to the host's `--product-id`. Call `truapi.account.requestLogin(...)`,
  `truapi.signing.signRaw(...)`, `truapi.localStorage.write(...)`, etc.
- **`host`** provides `host.productId` and `host.productAccount(index?)`.
  Product accounts use the host's `--product-id`; a mismatched id
  fails signing with `PermissionDenied`.
- **`assert`** throws when its condition is false, using any following values
  as the error message.

Declare those globals from the project's generated types when using them in
TypeScript. The declarations stay local to each script:

```ts
import type {
  TrUApiClient,
  HostContext,
  ScriptAssert,
} from "./script.types.d.ts";

declare const truapi: TrUApiClient;
declare const host: HostContext;
declare const assert: ScriptAssert;
```

Write calls at the top level and `throw` (or reject) to fail the run:

```ts
const login = await truapi.account.requestLogin({ reason: undefined });
if (
  !login.isOk() ||
  (login.value !== "Success" && login.value !== "AlreadyConnected")
)
  throw new Error("login failed");

const res = await truapi.signing.signRaw({
  account: host.productAccount(),
  payload: { tag: "Bytes", value: { bytes: "0xdeadbeef" } },
});
res.match(
  (v) => console.log("signature", v.signature),
  (e) => {
    throw new Error(JSON.stringify(e));
  },
);
```

For product-account signing through the SDK, use the `host` and `assert`
declarations above with:

```ts
import { getAccountsProvider } from "@parity/product-sdk/host";

const accounts = await getAccountsProvider();
assert(accounts, "Host accounts API unavailable");
const account = await accounts.getProductAccount(host.productId);
if (account.isErr()) {
  throw new Error("Product account unavailable", { cause: account.error });
}
const signer = accounts.getProductAccountSigner(account.value);
const signature = await signer.signBytes(new TextEncoder().encode("hello"));
console.log("signature", signature);
```

This subscription example awaits the first locale value and unsubscribes before
the script exits:

```ts
import {
  getLocaleProvider,
  type HostSubscription,
} from "@parity/product-sdk/host";

const locales = await getLocaleProvider();
assert(locales, "Host locale API unavailable");
let subscription: HostSubscription | undefined;
let removeInterrupt: (() => void) | undefined;
try {
  await new Promise<void>((resolve, reject) => {
    subscription = locales.subscribeLocale((locale) => {
      console.log("language", locale.languageTag);
      resolve();
    });
    removeInterrupt = subscription.onInterrupt((reason) => {
      reject(new Error("Locale subscription interrupted", { cause: reason }));
    });
  });
} finally {
  removeInterrupt?.();
  subscription?.unsubscribe();
}
```

`--product-id` (a dotNS name ending in `.dot` or in the stack's TLD, or a
`localhost` identifier; default
`headless-playground.dot`) sets the initial product. On a stack whose TLD is
not `dot`, a `.dot` name selects the same name under the stack's TLD, so the
default is `headless-playground.paseo` on Paseo. `/product <id>` changes it
for the lifetime of the process. Switching disconnects active product
WebSockets. Reload browser dev pages to use the new product context. The
network, pairing relationship, signing-host session, and wallet identity stay active.
Product-owned storage, permissions, and derived product accounts are scoped by
the selected id, so the newly selected product sees its own state. The next
`/script` also receives the new id through `host.productId`.

The CLI keeps pairing-host state per account in
`<base-path>/v2/<network>/<account>_pairing_host`, where `<account>` is the
account's root public key in hex, so an account whose username changes, as after
a stack wipe, keeps its state. Until the first account connects, it uses
`<network>/pairing-host`, and that first connection copies what is stored there
into the account's directory. After `/logout`, connecting as another account
switches to that account's core and product storage and carries over only the
session and the pairing state.

Product-local KV is persisted independently under each identity root as
`storage/<safe-product-slug>--<hash>.json`. Each document records its normalized
product id and raw product keys. Product and core JSON writes use a flushed
temporary file and atomic rename.

Scripts under `js/scripts/` include:

- `battery.ts` — the generated full-surface gate. It discovers every method
  from the same code-generated example manifest as the playground Diagnosis,
  attempts all examples (including APIs the browser diagnosis classifies as
  intentionally unsupported), prints test-reporter rows with timings and clean
  failure details, writes the browser-shaped result matrix to
  the role-specific report under `explorer/diagnosis-reports/spa/`, and exits
  nonzero if any example fails. A paired run writes `pairing-host-cli.md`; a
  direct signing-host run writes `signing-host-cli.md`. Override the artifact
  path with `TRUAPI_BATTERY_REPORT_PATH`.

  On top of the generated examples it runs one hand-written
  `Resource Allocation/auto_signing_e2e` case: allocate `AutoSigning`, then
  prove through the hosts' consulted-approval transcript
  (`TRUAPI_APPROVALS_LOG`, exported per phase by `scripts/battery.sh`) that the
  calls the grant covers — `sign_vrf`, `sign_raw`, `sign_payload` and
  `create_transaction` — run for the granting product without a confirmation
  prompt.

  `scripts/battery.sh` at the repo root is the supported entry point. It
  prepares the codegen output and playground dependencies the battery imports,
  builds the host from source, and produces both reports in one invocation: the
  direct signing-host phase, then the paired phase, where it starts a pairing
  host, reads the `polkadotapp://pair?...` link out of its transcript, and
  answers it with a second signing host using the same product id and forwarded
  host flags so the battery can complete:

  ```bash
  scripts/battery.sh                    # both phases
  scripts/battery.sh --signing-host     # direct phase only
  scripts/battery.sh --pairing-host     # paired phase only
  make e2e-signing-cli                  # direct phase only
  make e2e-pairing-cli                  # paired phase only
  make e2e-chat-cli                     # chat phase only
  scripts/battery.sh --pocket-host      # Pocket phase only
  make e2e-pocket-cli                   # Pocket phase only
  scripts/battery.sh --funding-host     # funding phase only, on a test-host build
  make e2e-funding-cli                  # funding phase only
  scripts/battery.sh --release          # release binary
  scripts/battery.sh -- --network foo   # arguments after `--` go to every host process
  ```

  `BATTERY_PHASE_TIMEOUT` (default 900s) bounds each phase and
  `BATTERY_PAIRING_TIMEOUT` (default 120s) bounds the wait for the pairing link.
  Per-phase host transcripts land in `target/battery/`.

  The Pocket phase runs its product as a Worker execution, because that is the
  only execution Pocket is served to. It seeds the in-memory Pocket host from
  `TRUAPI_POCKET_CARDS` (`loyalty,humanity:privileged`), so one card is
  removable and one privileged, and records every removal the host is asked for
  in `TRUAPI_POCKET_LOG`. As the product connects, the host opens a render
  stream for each card, as a phone does when a card comes on screen, and closes
  it when the card is removed. It resolves the materials of every face the
  product draws, reports each fallback through
  `Renderer::failure_subscribe`, and records each result in the same transcript.
  The cases read that transcript, so a pass means the host and the product agree
  rather than resting on the product's word.

  The funding phase builds the host with `--features test-host` and installs
  a scripted funding overlay: each request the product makes is answered with
  the next outcome from `TRUAPI_FUNDING_OUTCOMES`
  (`deliver:900,release:500,fail,dismiss`), and a started session is settled
  through the core's test hook with no chain behind it. Every overlay request
  and session change is recorded in `TRUAPI_FUNDING_LOG`, which the cases read.
  The live on-ramp on Paseo Next is `truapi-host funding-check`.

  The CLI accepts and logs Game reminders on every execution kind, without
  holding or firing them. The core serves Game to the game product (`dim2`)
  alone, so the battery skips it. To try a game product locally, run
  `truapi-host dev --product-id dim2.dot -- <dev command>`; without the flag
  the product runs as `localhost:<port>` and Game answers `Unsupported`.

  Contacts are served on every phase, from `TRUAPI_CONTACTS`
  (`alice=0x<32-byte account>;bob=0x…`) or, unset, from a two-name development
  list so `contacts.pick` has someone to return. Each name is also the username
  `contacts.usernames` serves to the game product, so it is a bare dotNS label
  such as `alice` or `alice.07`, and the core drops any other name. An empty
  spec is an empty list, which is what answers `NoContacts`. `TRUAPI_CONTACT_PICK` names which contact
  the picker offers; the approval surface asks about it like any other action,
  so a headless run approves it and an interactive one does not.

  The CLI has no camera, so `scanner.scan` answers with `TRUAPI_SCAN_TEXT` as a
  QR code, or as a dismissal when it is unset. The core still checks the code
  against the product's request, so a text that misses the prefix answers
  `Unknown`.

  The paired phase gives its pairing host a throwaway `--base-path` under
  `target/battery/pairing-host-state`, so it performs a real handshake on every
  run. A pairing host that restores an earlier session reports
  `AlreadyConnected` and then fails every remote example, because the signing
  host that session was paired with is no longer running. The signing host keeps
  the default base path and reuses its attested account.

  To drive the paired topology by hand instead, start the pairing host and
  answer its emitted link from a second terminal:

  ```bash
  # Terminal 1
  cargo run -p truapi-host-cli -- pairing-host \
    --product-id truapi-playground.dot \
    --script rust/crates/truapi-host-cli/js/scripts/battery.ts \
    --auto-accept

  # Terminal 2
  cargo run -p truapi-host-cli -- signing-host \
    --deeplink '<pairing link>' \
    --auto-accept
  ```

- `device-removal-disconnect.ts`: verifies `Connected` followed by `Disconnected`.
  Run it through `e2e/device-removal-disconnect.sh`, which pairs isolated hosts,
  removes the device interactively, and checks cleared pairing auth storage and
  an empty signing-host device list. Run `make codegen` once in a fresh checkout,
  build `truapi-host-cli`, then run the shell script.

- `whoami.ts` — calls `getUserId` and prints `WHOAMI <primary username>`; this
  remains available as an explicit `/script <path>` example.
- `signing-smoke.ts` — a focused product-account signing check.
- `smart-contract-allowance-smoke.ts` — requests a PGAS allowance for product
  account index 0. Reports `Allocated` against `paseo-next-v2`; a host that serves
  no Asset Hub role reports `NotAvailable` rather than failing. The direct path asks
  for `Increase`, so each run submits a real claim and spends one of the day's slots
  rather than noticing the account is already funded: repeat runs within a day can
  exhaust them and then fail for that reason rather than a regression. The host logs
  the real cause, which the wire value flattens to `NotAvailable`.
- `ring-vrf-smoke.ts` — registers and lists an explicit RFC-0024 key, derives
  its alias, verifies a fresh non-member key returns `NotMember` for a proof,
  and exercises direct ring-VRF signing.
- `preimage-smoke.ts` — a focused Bulletin preimage flow check.

The generated examples are baked to the `truapi-playground.dot` product. With
live routing enabled, `Chain/stop_transaction` uses host-owned operation ids and
treats already-finished provider operations as stopped. `Preimage/*` also uses
the real Bulletin Next chain and asks the signing host to claim People-chain
long-term storage before returning the product-scoped Bulletin allowance key.
It needs the playground's deps (`cd playground && yarn install --frozen-lockfile`;
bun does not resolve the `link:` dependency on `@parity/truapi`). Repeated live
runs can exhaust the signer's per-period Statement Store or Bulletin allocation
slots. Statement Store registration replaces the oldest slot whose replacement
cooldown has elapsed, so exhaustion needs every slot to be within that
cooldown; the signing host rotates auto-managed signer accounts if that
happens.

## Confirmations

Both hosts take `--auto-accept`. Without it, confirmations a web/iOS host would
show as a modal (sign requests, permission prompts, and cross-product Ring-VRF
requests) are rendered prominently in the signing-host transcript. Actions use
`y` to approve and `n` to reject. Permissions use `o` for Allow once, `a` for
Allow always and `n` for Deny. Typed answers plus Enter also work. Approval
cards summarize and redact signing payloads rather than dumping debug objects.
The current command draft is restored afterward; Esc rejects. Concurrent
approvals are serialized. Plain mode offers the same choices when stdin is a
TTY; non-TTY stdin rejects instead of hanging. Same-product Ring-VRF requests do not
prompt, matching the iOS signing host. Pass `--auto-accept` for unattended
runs; every auto-approved decision is still printed.

The interactive signing host can inspect or change its running policy with
`/approval`, `/approval manual`, and `/approval automatic`. A change applies to
future confirmations and survives session switches within that process. It is
not saved, so the next process starts from `--auto-accept` again. These commands
are unavailable on the pairing host and in one-shot `exec` mode.

## Logging

Use the global `--log-level` option (`error`, `warn`, `info`, `debug`, or
`trace`) before or after the subcommand, or `/log <level>` in the terminal UI.
`/log` saves the level under `<base-path>/v2`, so pairing and signing hosts restore
it after restart. A one-off `--log-level` or `TRUAPI_HOST_LOG` value overrides
the saved level for that process without changing it; otherwise the fallback is
`info`.
Every decoded inbound SSO request and every published response is visible
regardless of the selected level. Stable response entries include the request
name, statement and remote message ids, protocol outcome, and elapsed time;
encoded protocol errors include their reason. Response-publication failures
are shown separately. `debug` adds decoded request/response summaries and
`trace` adds complete payload and transport metadata. Undecodable requests are
warnings with the available identifiers so protocol-version mismatches can be
diagnosed.

```bash
truapi-host signing-host --log-level trace --deeplink '<deeplink>' --auto-accept
```

Debug and trace output may contain product signing payloads. `RUST_LOG` takes
precedence at startup and remains available for module-specific filters, except
that the noisy `rustls` and `tungstenite::protocol` tracing targets are always
excluded from CLI log output. The status bar continues to show the selected CLI
level when `RUST_LOG` is absent; otherwise it shows the exact `RUST_LOG` value.
`/log` replaces the startup filter with the selected level. Without `RUST_LOG`,
`--log-level` and `/log` apply to TrUAPI targets while other third-party
dependencies remain at `warn`.

## Wire debugger

`--debugger <URL>` streams every product frame this host sends or receives to a
[`@parity/truapi-debugger`](../../../js/packages/truapi-debugger) listening on a
loopback `ws://` address. `TRUAPI_DEBUGGER_URL` sets the same value; an explicit
flag wins over it.

```bash
# in one shell
( cd js/packages/truapi-debugger && npm run serve )   # 127.0.0.1:9231

# in another
truapi-host dev --debugger ws://127.0.0.1:9231 -- yarn dev
```

The switch is meaningful only on the commands that serve frames: `pairing-host`,
`dev` and `signing-host`. A URL that is not loopback fails startup rather than
warning, since a host that runs on without the debugger it was asked for looks,
from the debugger's side, exactly like a host nobody switched on. Starting the
debugger after the host is fine: the sink dials lazily and reconnects.

Every run says which way it went, either `Streaming wire frames to a debugger`,
naming the endpoint and the switch clap read it from, or `Wire debugger off`.
That report is the reason the flag needs no build gate: a stale exported
`TRUAPI_DEBUGGER_URL` cannot tap a session quietly.

Frames are forwarded whole and the debugger decodes all of them, so a tapped
signing host puts its payloads on that socket. Point it at a debugger you are
running yourself.

## Materials

`truapi-host materials resolve` checks a material the way a phone uses it: fetched
from Bulletin (or kept from a file), checked, limited and built into shaders by
the same core:

```sh
truapi-host materials resolve face.json --out shaders            # fetches from Bulletin
truapi-host materials resolve face.json --materials ./materials  # keeps local files first
truapi-host materials resolve face.json --metal --out shaders    # iOS shaders instead of Android's
```

`face.json` is a card face as the generated client writes a renderer tree, with
`Materials` nodes naming material IDs. Each line of the output is a node:
`ready`, `loading`, or `plain` with its reason. See [SPEC.md](SPEC.md#68-top-level-materials).

## Trinity stacks

`truapi-host stack` publishes and checks the descriptor that tells hosts and
tools which chains and services make up a stack. An operator publishing
previewnet:

```sh
truapi-host stack keygen --out ~/.previewnet/stack.key   # prints the public key
truapi-host stack publish previewnet.json --generation 2026-10-19 --out site \
  --signing-key-file ~/.previewnet/stack.key --state ~/.previewnet/stack-state.json \
  --url https://previewnet.example/.well-known/trinity-stack.json
# deploy site/, then share the printed link or:
truapi-host stack link https://previewnet.example/.well-known/trinity-stack.json --key 0x…
```

`previewnet.json` is a descriptor without `$v`, `sequence` and `generation`: the
[JSON Schema](../trinity-stack/schema/trinity-stack.v1.schema.json) and the
[RFC](../../../docs/rfcs/trinity-stack-descriptor.md) list its fields. Change
`--generation` whenever the chains restart. Keep the key and the state
file outside anything a wipe deletes.

To check a published stack, or ship one in a host build:

```sh
truapi-host stack verify 'polkadotapp://stack?key=0x…&url=…'   # exits non-zero on a broken rule or expiry
truapi-host stack bundle 'polkadotapp://stack?key=0x…&url=…' --out stack.json
```

`bundle` refuses a lower `sequence` than the copy already at `--out`, an expired
stack, one whose `tld` or `id` differs from the copy at `--out`, also when that
copy was signed with another key (every derived account, or the name the CLI
knows the network by, would change; remove the copy to bundle it on purpose),
and a built-in network's copy the CLI cannot run on over either chain backend.
With `--skip-same-projection`, which `scripts/update-stacks.sh` passes, a fetched
copy that differs from the one at `--out` only in fields neither truapi-host nor
the core reads, and names the same light specs, leaves it in place and reports
it as current. A change to a field the core pins for a build that allows
reserved values is written too, whichever stack it is. `--light-specs <file>`
also fetches the light specs of the relay, People, Asset Hub and Bulletin,
checks them against the descriptor and writes them to `<file>` by `sha256`; the
script passes it for each stack with a `stacks/light-specs/<name>.json`, which
the binary ships.
[SPEC.md](SPEC.md#67-top-level-stack) has every option.

A host build config names the one stack a build runs and the build's policy on
reserved values, and sits next to that stack's descriptor copy. `stacks/` holds
Parity's: `nightly.build.json`, `preview.build.json` and `release.build.json`.

```json
{
  "$v": 1,
  "name": "paseo-next-v2",
  "link": "polkadotapp://stack?key=0x…&url=…",
  "reservedValues": { "allowed": false }
}
```

`name` is the copy's file name without `.json`, and `reservedValues` takes the
fields of the core's `ReservedValuesPolicy`: `allowed`, and optionally
`extraGenesisHashes` and `extraTlds`. `truapi-host stack verify --config
stacks/nightly.build.json` checks a config and its copy together without the
network, and exits non-zero on, for instance, a copy the core would refuse
under the config or one past `expiresAt`. It cannot check the link's URL.
[SPEC.md](SPEC.md#67-top-level-stack) lists every check.

## Statement-store allowance

The real statement store enforces per-account allowance. Before pairing, the
signing host grants it on-chain exactly as a real client does: it proves its
personhood ring membership with a bandersnatch ring-VRF and submits an unsigned
General (v5) `Resources.set_statement_store_account` extrinsic for each account
that submits statements — its RFC-0028 `peopl.<tld>` identity account and the
pairing host's per-pairing device key. The shared native implementation lives in
`truapi/src/runtime/statement_allowance/` (metadata-driven
signed-extension encoding, ring fetch, slot scan, ring-VRF proof, extrinsic
assembly, submit). The signing account must be an attested member of at least
one personhood collection, and may sit in an old ring, so the signing host scans
back from the current ring index (slow, one-time per pairing).

Each collection is a separate alias space with its own budget, so a signer with
full personhood has the slots returned by
`Resources.get_stmt_store_slots_per_period` in `People` on top of
`Resources.get_lite_stmt_store_slots_per_period` in `LitePeople`. These dynamic
values and the replacement cooldown are read through runtime view functions and
cached with the runtime metadata. Asset Hub budgets PGAS claims the same way,
through `Pgas.MaxClaimsPerPeriodPerPerson` and
`MaxClaimsPerPeriodPerLitePerson`, and a claim is scanned against the budget of
the collection it is proved against. A PGAS claim proves one collection rather
than pooling across both, so it is bounded by that collection's budget alone.

Registration pools across every collection the signer can prove, and a free slot
anywhere is taken before any live slot is replaced. Whether a live slot may be
replaced at all depends on the caller. The renewal pass, the pairing-time grant,
and `alloc-check --submit` may replace, and then take the globally oldest
replaceable slot across all collections. Allocation on behalf of a connecting
product may not: it reports the period as exhausted, because every entry in the
table is one of this wallet's own products and reclaiming space belongs to the
renewal pass. `alloc-check` prints both collections' member keys, ring indices and
slot tables. Auto-managed accounts are stored in each session's `accounts.json`
under its stack's directory in `<base-path>/v2`, the default session's in
`<network>/signing-host`; mnemonics are plaintext local test secrets and the
file is written with `0600` permissions on Unix. `alloc-check` verifies
membership and can submit a test registration.

When a managed session has saved pairings, Statement Store exhaustion does not
mark its signer as exhausted or rotate to another identity. If there is no slot
for another device, pairing fails and preserves the existing identity and
pairings. Remove a paired device or wait for a new allowance period before
trying again.

## Manual use (two terminals)

```bash
make headless install

# Terminal 1 — pairing host runs a product script and prints its pairing link:
truapi-host pairing-host --product-id myapp.dot --script js/scripts/battery.ts --auto-accept

# Terminal 2 — hand the deeplink to a signing host (registers allowance, signs).
# The wallet mnemonic comes from --mnemonic / $HOST_CLI_SIGNER_MNEMONIC when set;
# otherwise the CLI auto-selects or creates an attested account.
truapi-host signing-host --deeplink '<deeplink>' --auto-accept
HOST_CLI_SIGNER_MNEMONIC="spin battle …" truapi-host signing-host --deeplink '<deeplink>' --auto-accept

# Inspect on-chain statement-store allowance for a mnemonic:
truapi-host alloc-check --mnemonic "spin battle …" --lookback 100
```

Every command takes the global `--network`: `paseo-next-v2` (default), `previewnet`, or
`pcf-devnet` (PCF's devnet on Paseo, on the `dot` TLD). All three are test networks
(SPEC.md §14.1).
The network owns the identity backend URL, the People, Bulletin and Asset
Hub RPCs, and their genesis hashes; there is
no public `--statement-store` flag. Pick `previewnet` when a product's runtime
descriptors target previewnet, so its statements, its host chain routes and its
own chain reads all land on one network. The CLI mints the identity backend's
bearer token itself (SPEC.md §12.3). Sessions and accounts are per stack, so
each network gets its own signer identity on the same machine.

A command reaches its chains in one of two ways:

- **A built-in network** (`--network`, `paseo-next-v2` by default).
  All three are built-in Trinity stacks. The core starts each from the signed copy
  this release ships in `stacks/`, or from a newer copy it verified and kept in the
  network's state directory. Before a command runs, the CLI fetches the published
  descriptor when the copy it holds was last fetched over an hour ago or never, as
  the shipped copy is, saying so and waiting up to 3 seconds. Until a fetch brings
  the current copy or a newer one, for instance while the server is down, every
  command fetches again. A newer copy the fetch stores is run at once. The
  descriptor is also refreshed in the background while a command runs, and a
  running host logs when a newer copy needs a restart, no longer lists the
  endpoint a run over RPC picked for a chain, or moves the `dub` service or
  `dotns.popController`, which it reads only when it starts. A published
  descriptor that changes the stack's `tld` is not kept, since every account
  derives under the TLD, and neither is one the CLI cannot run on, for instance
  one without a `dub` service, `dotns.popController` or one of the chains it
  serves, or on the light client one without a light spec for a chain it runs.
  pcf-devnet runs on `dot`, so it is the one built-in network allowed Polkadot's
  reserved values, and the core pins it to the shipped copy: a published copy that
  changes the chain roles, a chain's genesis hash, `assets`, `contracts`, `dotns`
  or `coinage` is not kept until a release ships it, and the light client runs
  the shipped copy's light specs.
  Each is reported with a warning. A copy past `expiresAt` is kept: the stack has
  shut down, and commands fail until its operator publishes a newer one.
- **Any other Trinity stack** (`--stack <descriptor URL | stack link | file>` or
  `HOST_CLI_STACK`), such as a fork, a staging instance or a local network. It
  replaces `--network`, and the two cannot be combined. A link or URL is fetched by
  the first command and kept like a built-in's copy; a local file is read on every
  run. Details below.

Before anything runs on a stack reached over RPC, the CLI asks the endpoint the run
picked for each chain for its genesis, and People, once its genesis matches, for its
`NetworkSuffix`. An endpoint that reports a genesis other than the one it is routed
as, or a `NetworkSuffix` other than the `tld`, fails the checks. The chain may have
restarted after the descriptor was published, so the CLI fetches the descriptor once
more and, when that brings a newer copy, picks its endpoints again and repeats the
checks on it; otherwise the failed check is an error. An endpoint that does not
answer within 3 seconds is logged and left to fail on first use. On the light client
the light specs are checked instead, and the `NetworkSuffix` is not.
A fork of Polkadot may keep Polkadot's genesis hashes and use the `dot` TLD. Such a
stack runs only with `--allow-reserved-values` (or `HOST_CLI_ALLOW_RESERVED_VALUES`),
which is refused for a stack that names neither. The core then pins the stack to the
first copy it fetched: a newer copy that changes the chain roles, a chain's genesis
hash, `assets`, `contracts`, `dotns` or `coinage` is refused, and the CLI takes it
only once the stack's
`stack-record.json` is removed from its state directory. A newer copy's light specs
are not run either: each command runs those of the copy it started from. Any endpoint
with one of Polkadot's genesis hashes, from a built-in or a stack, is compared with real
Polkadot, whose signed descriptor the binary ships as a reference, with every node the
reference lists for that chain contacted at once. At the lower of the endpoint's and
Polkadot's finalized block, an equal block hash stops the command: the endpoint is
Polkadot itself, or a fork that has not finalized past its fork point. It also stops when
the endpoint, or every Polkadot node, does not answer within 3 seconds at a step, and the
error names that side. A stack with the id `polkadot` cannot run, since the CLI would
present it as Polkadot.

```sh
truapi-host --stack 'polkadotapp://stack?key=0x…&url=https%3A%2F%2Fstack.example%2F.well-known%2Ftrinity-stack.json' \
  signing-host --auto-accept
truapi-host --stack https://stack.example/.well-known/trinity-stack.json network-check
truapi-host --stack ./local-stack.json dev \
  --base-path /tmp/local-stack-host -- npm run dev
```

For `--stack`, a link on any scheme or domain is read for its `url` and `key`, and
a signed stack must verify against the key. A URL alone is read unsigned, and so is
a local descriptor file, signed or not, which suits a local network: its `rpc` and
`dub` URLs may be `ws://` and `http://` on loopback and private addresses. The stack's
People, Asset Hub and Bulletin chains (`genesisHash` and one `rpc` entry of each
role, picked at random once per run), its `dub` service as the identity backend (the
`dub` URL with `/api/v1` appended), its `tld` and its `dotns.popController` replace
the network's. A stack that lacks one of those roles, gives two of them one genesis
hash, has a `tld` that is not a lowercase DNS label, has no `dub` service or no
`dotns.popController`, cannot be fetched while none is kept, or is past `expiresAt`
is an error for every command. The CLI's own username reads go through that `popController` without
looking it up on chain; the signing host's core still discovers its controller on
chain. `get_chain_info` reports the descriptor's `network`. The product
namespace, the name the CLI prints for the network, is the descriptor's `id`
without a trailing `-fork`, except that the `polkadot-fork` namespace is its
full `id`. Nothing is stored under it: the stack's state is in its own
[state directory](#state-directory). Use a
separate `--base-path` and a disposable identity for a local stack. The routing
applies to every chain role the host serves, including the Bulletin node the CLI
asks for preimages (`bitswap_v1_get`), so a local Bulletin node must expose that
RPC.

`truapi-host network-check` prints the resolved routing of either as JSON
without contacting a chain, so a harness can check it before starting a session:
`schema_version`; `network`, the product namespace; `state_directory`, the name
the stack's state is kept under; `namespace`, the network's `tld`;
`identity_backend_base`; and `ws` and `genesis` for `people`, `asset_hub` and
`bulletin`. Each run picks its own `rpc` entry, so where a chain lists several,
a session started afterwards may connect to an endpoint other than the printed
`ws`.

`HOST_CLI_IDENTITY_BACKEND_TOKEN` supplies the identity backend's bearer token
instead of the CLI minting one. For username registration, an injected token's
subject must match the session's `peopl.<tld>` candidate account; the
automatically minted token uses that identity. Both hosts also accept
`--frame-listen <address>` to opt into a TCP product-frame WebSocket; without it,
the CLI creates and cleans up a unique temporary Unix socket.

`--chain-backend light-client` (or `TRUAPI_CHAIN_BACKEND=light-client`) syncs the
chains with the embedded light client instead of dialing the network's RPC nodes,
for when public nodes refuse the host, such as a rate-limited CI runner. Every
command uses the selected backend. The light client takes its chain specs from
the stack's descriptor, so it runs every built-in network and any `--stack`. The
binary ships the specs of the built-in networks, so they need no spec server; a
`--stack` naming other specs fetches them once and keeps them under the state
directory. It is slower than RPC and drops PGAS claims, so `pgas-check --submit` refuses to
run on it (SPEC.md §14.3).

## Serving a dev server (one process, no terminal)

`truapi-host dev` serves the browser bootstrap. Use `--serve` when a separate
process needs the raw product-frame endpoint.

`signing-host --serve` runs the host as a background service instead of a
terminal UI, so a dev server or test harness can supervise it:

```bash
truapi-host signing-host --serve \
  --frame-listen 127.0.0.1:9955 \
  --product-id myapp.dot \
  --auto-accept
```

It needs no TTY, initialises the signer, restores responders for every paired
device saved in the selected session, and stays up until stopped. Output is one
line per event:

```
✓ Paired with headless.43
✓ Signing host ready
• Listening for product frames
  ws://127.0.0.1:9955
• Browser bridge
  http://127.0.0.1:9955/bootstrap.js
  Load it from a development-only <script> tag to run a product in a plain browser tab
• Serving product frames until stopped
  ws://127.0.0.1:9955
  Confirmations are approved automatically
```

Wait for `Serving product frames until stopped` before pointing a product at the
endpoint. That line is last in every case, and it is the only one that means
both halves are up: the frame socket accepts connections well before a signer
exists, and `Signing host ready` can arrive either side of it depending on
whether the session was cached or is being registered. A first run registers a
lite username and the statement-store allowance on-chain, which can take
minutes; it announces `Provisioning a signer` when it starts, so a supervisor
can tell that work from a stalled process. A session with no signer at all
reports `No connected user` here as it does in the terminal.

Stopping it: Ctrl-C is handled, so the host logs its own shutdown. `SIGTERM`
ends the process, which is what a supervising dev server sends.

`--auto-accept` is effectively required, because a process with no terminal has
nowhere to prompt: confirmations are denied instead, and the startup line says
so. `--serve` cannot be combined with `--script` or `exec`, which are the
one-shot modes.

## Scope / gaps

- **Chain methods** route to real `wss://` nodes from the selected `--network`,
  or to the light client (`--chain-backend`). Every role the network serves is
  routed unconditionally.
- **Ring-VRF product-account aliases and proofs** are implemented by the
  signing host via the `verifiable` crate (`get_account_alias` and
  `create_account_proof`).
- **`get_user_id`** resolves the signing account's username from the dotNS
  contracts on Asset Hub. Auto-managed signing accounts register fresh lite
  usernames via the identity backend (`src/attestation.rs`); first registration
  is backend-async and can take minutes (ring onboarding). `truapi-host
identity-check --mnemonic <m>` probes which derivation carries a username.
- `set_statement_store_account`, Bulletin long-term-storage, and Asset Hub PGAS
  resource allocation are implemented over SSO on native headless hosts.
- Everything else the browser host exercises passes: signing (raw, payload,
  create-transaction, and their legacy variants), statement store, entropy,
  aliases, preimage, storage, permissions, notifications, theme, system, chain
  and user id, subject to live chain availability
  and allowance-slot capacity.
