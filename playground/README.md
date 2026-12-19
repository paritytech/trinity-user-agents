# TrUAPI Playground

_Browse, edit, and call App-compatible TrUAPI methods live against a connected Polkadot host._

The playground is an interactive reference for the App-compatible TrUAPI surface: methods are grouped by domain, with live request payload editing, one-click calls, and live subscriptions. Production builds run inside a TrUAPI host. Local development can also use the CLI browser bridge in a plain browser tab.

**Live app:** [https://truapi-playground.paseo.li/](https://truapi-playground.paseo.li/)

## Features

- **Execution-aware method browser**: every TrUAPI service available to an `App` execution, each with a description and a Request / Response or Subscription badge.
- **Live calls**: edit a JSON request payload and fire the call against the connected host.
- **Subscriptions**: open and close streaming methods and watch events arrive in real time.
- **Auto-test view**: runs every listed method and reports pass / fail in one pass.
- **Diagnosis view**: runs the App surface and produces a copy-pasteable markdown report per host. The explorer's Compatibility page aggregates those into a cross-host matrix. See [Diagnosis](#diagnosis).
- **Wiring status**: methods that are not yet bound are flagged "Not supported" so you can see protocol coverage at a glance.
- **Chat diagnosis**: the same build emits `out/worker/index.js`, a `Worker`
  executable that tests room creation and idempotency, bot registration and
  idempotency, live room-list updates, text and renderer-drawn messages, user
  actions, and host-initiated `Renderer` streams. It displays live results in
  Chat and posts a Chat-only Markdown report after `!diagnose` completes the
  action check.
- **Host store test**: the same worker runs a manual acceptance test of the
  rooms the host stores, on `!test-host-store` only. See
  [Host store test](#host-store-test).

## Local development

```bash
yarn install --frozen-lockfile
truapi-host dev -- yarn dev
```

Open [http://localhost:3000](http://localhost:3000). `truapi-host dev` starts a
signing host on `127.0.0.1:9955`, waits until its signer is ready, then starts
the playground. The development-only tag in `src/app/layout.tsx` loads
`http://127.0.0.1:9955/bootstrap.js`, which installs the same
`window.__HOST_API_TRANSPORT__` used by native webview hosts. The production build
checks that this bridge URL is absent from `out/`.

The source tag and the CLI use fixed port `9955`. If you pass a different
`truapi-host dev --port`, update the tag to match. The CLI accepts frame
connections only from local TCP peers. Browser WebSocket origins must also be
`localhost` or a loopback IP. Local non-browser clients may omit `Origin`.

To exercise a real host instead, run `yarn dev` and open the dev server inside
the Polkadot Desktop Host:

```
https://dot.li/localhost:3000
```

Opening the page directly without either host does not work.

The plain-browser Playwright suite starts the installed CLI and owns the whole
stack:

```bash
yarn e2e:cli
TRUAPI_HOST_BIN=../target/debug/truapi-host yarn e2e:cli
```

`TRUAPI_HOST_BIN` selects a checkout build when needed. Existing listeners are
rejected so the suite cannot silently test a partial or unrelated stack.
`yarn e2e:cli-diagnosis` runs the longer compatibility diagnosis. It records
failed and skipped methods as findings and exits nonzero only when the run
itself breaks or the page raises an error. The CLI Playwright suite is the
regression gate.

`yarn build` produces both the static app under `out/` and its `Worker` executable
at `out/worker/index.js`. Both resolve `@parity/truapi` from the linked
workspace package in `../js/packages/truapi`.

The browser and Chat diagnoses are intentionally separate. Generated service
metadata carries `requiredExecution`; the browser omits services requiring
`Chat`, while the worker tests only the Chat service in its trusted Chat
connection.

## Adding a method

Methods reach the playground via codegen — there is no per-method wiring file to edit. The flow:

1. Edit the trait in [`rust/crates/truapi/src/api/<service>.rs`](../rust/crates/truapi/src/api/) and include a ` ```ts ` rustdoc block on the method. That block becomes the playground's runnable example (the editor contents you see in the **Example** tab).
2. From the repo root, run [`../scripts/codegen.sh`](../scripts/codegen.sh). This regenerates the TS client, the playground metadata re-exported from [`src/lib/services.ts`](src/lib/services.ts), and the per-method example files under `test/generated/examples/`.
3. Rebuild the client and refresh the playground's `file:` snapshot of it:

   ```bash
   ( cd ../js/packages/truapi && npm run build )
   ( cd . && rm -rf node_modules/@parity && yarn install )
   ```

A method without a `ts` rustdoc block shows up with a "Not supported" badge — there is no example to run until you add one.

### Example conventions

An example **passes** when its promise resolves and **fails** when it throws. Use the ambient `assert(condition, ...message)` (no import) to fail explicitly — `assert(false, ...)` throws. `console.*` is pure output. For a `Result`, write `assert(r.isOk(), "<step> failed:", r)` (narrows `r` to `Ok`, includes the result in the failure message). Await subscriptions with `firstValueFrom(from(<observable>))`.

## Diagnosis

The Diagnosis view exercises every App-compatible TrUAPI method against the connected host and emits a per-host pass/fail report you can copy out. Per-host reports feed the explorer's **Compatibility** page, which renders the host × method matrix; aggregation lives in the explorer (see [`explorer/README.md`](../explorer/README.md#host-compatibility-matrix)). Chat APIs are diagnosed separately by the `Worker` executable.

The iOS host's native Chat diagnosis widget provides **Copy report**; save the
result as `explorer/diagnosis-reports/chat/ios.md` to update the explorer's
separate Chat compatibility section.

Open the playground inside a TrUAPI host (it cannot run standalone in a browser tab):

- **Web host:** [https://truapi-playground.paseo.li/](https://truapi-playground.paseo.li/) opened inside dot.li.
- **Desktop host:** the Polkadot Desktop app pointed at the playground URL.

Before you start:

- Make sure you are **logged in** to the host.
- Keep your **phone nearby** — the disruptive methods (signing, permission requests) will prompt the Polkadot mobile app and the diagnosis will wait for you to approve each one.

Then, in the playground:

1. Click **Diagnosis** in the left sidebar (below Auto-Test, above the service list).
2. Read the instructions on the screen, then click **Run diagnosis**.
3. Wait for the run to finish. Non-disruptive methods run in parallel first, then disruptive methods run one at a time — approve each pop-up on your phone as it appears. A live log updates per method (`queued → processing… → success / failed`).
4. When the run finishes, a **Report** panel appears above the log. Click **Copy report**.
5. Click **Submit report ↗** to file a pre-filled GitHub issue that the `diagnosis-report` workflow turns into a per-host PR under `explorer/diagnosis-reports/`. (Or click **Copy report**, save the markdown to a host-named file like `spa/web.md`, and update the matrix by hand — see [`../explorer/README.md`](../explorer/README.md#updating-the-matrix).)

The report looks like this:

```markdown
## Truapi Web Diagnosis

| Method                      | Status |
| --------------------------- | ------ |
| `Account/get_account`       | ✅     |
| `Account/get_account_alias` | ❌     |
| `System/handshake`          | ✅     |

...
```

| Icon | Meaning                                                                                                   |
| ---- | --------------------------------------------------------------------------------------------------------- |
| ✅   | The method ran and returned a successful result.                                                          |
| ❌   | The method failed — it errored at runtime, the host returned an error, or it has no runnable example yet. |

The host mode in the title (`Web` / `Desktop`) is detected automatically — Electron in the user-agent or the native-webview marker ⇒ Desktop, browser iframe ⇒ Web.

## Host store test

A manual test of what a native host keeps for a room it stores
(`productSource: false`): the pin, the host's own unread count, the empty-room
text, the footer card, feed updates, and a clean room after delete and
recreate. It runs on Android and iOS from the same `Worker` executable as the
Chat diagnosis.

The main run declares no badge, so the chat list shows the unread count the
host computes. An optional `badge` step checks a product badge override in a
separate room.

The worker writes only when you send a `!test-host-store` command in the
**TrUAPI Playground** chat. Commands sent in any other room are ignored. It
writes only to its own rooms, **Host Store Test**, **Host Store Compare** and,
after the optional `badge` step, **Product Badge Test**, which it names by fixed
sources, so a command can never name
another room. It also keeps their ids under one key of the product's own
local storage. Starting or resuming the worker writes nothing for this test.

The worker cannot see the screen or the host database, and it cannot tell that
the app restarted. Each reply gives the API result, where accepted only means
the host took the call. A visual check stays `pending` until you confirm or
reject it. Nothing passes without your confirmation.

### Run it

1. Build the worker with `yarn build` (or only the worker:
   `npx vite build --config vite.config.worker.ts`) and load
   `out/worker/index.js` into the host as you load the Chat diagnosis.
2. Note the commit the host app was built from. The hosts do not show it.
   `!test-host-store status` prints the worker revision, the commit of the
   worker build with `-dirty` for uncommitted changes. Compare the two on each
   platform before you trust a result.
3. In the TrUAPI Playground chat, send each command, check the screen, then
   record what you saw before the next command:

| Command                        | Check                                                                                                                                     |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `!test-host-store setup`       | Host Store Test is above the newer Host Store Compare (pinned), with no badge. Inside: `No messages yet` and a `Test footer` card instead of the text field. |
| force-stop and reopen the app  | Before any other command: the same pin, no badge, `No messages yet`, and `Test footer`. Record it as `restart`.                           |
| `!test-host-store new`         | Send it from this chat, so Host Store Test stays closed. Do not open it: in the chat list it shows unread badge 1.                         |
| open the room, then go back    | Inside: one `Hello` bubble, `No messages yet` gone. Back in the chat list: no badge. Record it as `read`; the worker writes nothing for it. |
| `!test-host-store edit`        | The same bubble reads `Updated`. No second bubble.                                                                                        |
| `!test-host-store react`       | The same bubble shows one 👍.                                                                                                             |
| `!test-host-store delete`      | The bubble is gone and `No messages yet` shows again.                                                                                     |
| `!test-host-store delete-room` | Host Store Test is gone from the chat list.                                                                                               |
| `!test-host-store recreate`    | Host Store Test is back like a fresh room: no pin, no badge, no old message or preview, no `No messages yet`, the text field instead of `Test footer`. |
| `!test-host-store badge`       | Optional, any time: Product Badge Test shows product badge 3 although it has no messages. Host Store Test does not change.               |

If you opened Host Store Test before you checked the list after `new`, reject
`new`: the count may already be cleared.

Record each check with `!test-host-store confirm <checkpoint>` or
`!test-host-store reject <checkpoint> <what you saw>`. The checkpoints are
`setup`, `restart`, `new`, `read`, `edit`, `react`, `delete`, `delete-room`,
`recreate` and `badge`. Each step reply is three lines: the API result, what to check, and
the exact command to send next. A step refuses to run while the previous check
is still pending. `!test-host-store` alone lists the commands.

`!test-host-store status` posts one table in the style of the Chat diagnosis
report, with a count line and one row per step:

```markdown
**Seen: 6 ✅ · 1 ❌ · API: 6 ✅**

| Step     | API | Seen | Note                                                                         |
| -------- | --- | ---- | ---------------------------------------------------------------------------- |
| restart  | –   | ✅   |                                                                              |
| recreate | ✅  | ❌   | expected text field, saw Test footer; host drew "Test footer" for the new room ×1 |
```

API ✅ means the host accepted the call; ❌ failed; ⏭ a guard stopped the step
before it wrote. Seen is only what you recorded: ✅ confirmed, ❌ rejected, ⏳
pending, ⏭ skipped, ⛔ blocked because the API step failed. The table covers
only the current worker process; results from before a restart stay in the chat
above it.

### Restart

A new worker process remembers nothing in memory. Until you record `restart` it
runs no step except `setup` and `cleanup`, so the restart check sees only what
the host kept. If you did not restart, send `!test-host-store skip restart`. The
host asks for the `Test footer` card again after a restart, and the worker
draws it without setting the footer again.

The worker records the ids of its two rooms, and nothing else, in the product's
own TrUAPI local storage (key `truapi-playground.host-store-test.rooms`). After
a restart a step reads them back and uses an id only while the host room list
still shows that room as a room of this product. These reads are the only calls
a step makes before its own write. No step after setup ever creates a room to
find an id: if the record is missing or the room is gone, the step fails before
any write and says so.

`setup` writes nothing when the recorded Host Store Test still exists, so a
second `setup` or a `setup` after a restart does not hide what the host kept. A
host refusal fails only the step that made the call, and its check shows
`blocked`.

If the record is lost (for example, a host that clears product storage),
record the restart check first, then send `!test-host-store setup`. While Host
Store Test exists, setup only calls `createRoom` with the same arguments to get
its id back and records it; a host may rewrite the room name and configuration
with the same values. If Host Store Test does not exist, setup creates the
rooms again. The id of Host Store Compare cannot be recovered this way, so
`cleanup` then reports it as not deleted and leaves it in the chat list.

### Clean up

Send `!test-host-store cleanup` when you are done, or to start again. It
deletes Host Store Test, Host Store Compare and Product Badge Test by their
recorded ids, only when the host still lists them, and nothing else. If the id
of Product Badge Test was lost, `!test-host-store badge` records it again. It never creates a room. It runs
even while a check is pending. `recreate` does not clean up: a host that kept
the footer of the deleted room still shows `Test footer`, and the worker draws
it and notes each request in the `recreate` row of the report so the leak stays
visible.

## Conversation between two devices

A development worker can hold a real conversation between two test devices,
each with its own account, in a room each host stores. The worker registers
the room for user actions, hands each message, edit, reaction and seen mark of
its user to the other device, and writes what that device sends into its own
room, with delivery and read receipts. Nothing in it answers for the other
person. The deployed worker leaves the room out, and `yarn build` checks that.

Events go through a relay on your machine only, so no public service sees
them:

1. Start the relay: `bun scripts/peer-relay.ts 9977`.
2. Build the worker with a channel both devices share:
   `PLAYGROUND_PEER_RELAY=ws://127.0.0.1:9977/<channel> npx vite build --config vite.config.worker.ts`.
3. Load `out/worker/index.js` on each device as you load the Chat diagnosis.
   An Android device reaches the relay after `adb reverse tcp:9977 tcp:9977`;
   the iOS simulator reaches it directly. A physical iPhone does not: its
   `127.0.0.1` is the phone itself.
4. The host asks whether the product may reach `127.0.0.1`. Choose **Allow
   Always**: **Allow once** asks again each time the worker reconnects. After
   a refusal the worker tries again only when its user sends something.

If Pocket starts the worker first, it serves Pocket while it waits for the
first Chat room list. It runs the diagnosis and registers the conversation
once, even if the host sends more lists.

`TrUAPI Playground · conversation` then appears on both devices. A host that
does not send user actions leaves the room one-sided and logs a warning.

The host can send a message of the user again under the same id, for example
after an answer was lost and the worker started again. The worker keeps the
newest 256 ids it handed to the other device in product storage and answers a
repeat of one without handing it on again. This narrows repeats; it does not
stop them. A worker that stops after the link took a message and before it
kept the id, a storage write that fails, and an id older than the newest 256
all hand a repeat on. The other device's room keeps each id once and sends its
delivery receipt again for a repeat.

A message over 16 KiB of text, more than the other device's host keeps, is
refused for good. When the link cannot reach the relay, the worker refuses an
edit, a reaction or a seen mark, and the host undoes it. It answers a message
with an error that leaves it open, so a host with an outbox sends it again
under its id. Edits and reactions carry no id, so the worker hands on each one
it gets and the host never sends one again after it may have arrived.

Nothing here is exactly once. The relay confirms nothing and keeps only the
last 200 frames for a device that is away, and nothing on disk. A message the
link took can still be lost: only the other device's receipt says it arrived,
and nothing sends a message again after the link took it.

Add `PLAYGROUND_PEER_STORE=product` to the build to hold the conversation in a
room whose product keeps the messages, `TrUAPI Playground · product
conversation`. The worker keeps the history in memory for its life, answers
the host's pages from it, and answers each message of its user with the
message it created under the host's id. It does not register the room: a room
whose product keeps its messages takes the user's actions without that. The
host keeps no message of the room, so the worker sets the room's chat list
line and unread badge with `setRoomPreview`. It talks on its own relay channel
(`<channel>/product`), so it never mixes with a room the host stores. A host
that does not show such rooms refuses the room, and the worker logs a warning
without making another room.

The product room guards against repeats the same way, under its own storage
key and with the same limits. Its answer to a repeat is the message it keeps.
A worker that starts again has lost the history, so for a repeat of an id it
handed on before it keeps the message again from the repeat, under its id and
time, without handing it on. It does not acknowledge the id alone, which would
tell the host it keeps a message it no longer has. The worker also remembers
the newest 256 deleted ids under a separate key. It ignores repeats of those
ids from either the host or the peer, even after a restart. Older deletions,
interrupted or failed writes and failed reads can let a message come back.
The link and failure rules are those of the room the host stores: a message too long is
refused for good, and a link that is down leaves a message open and refuses
an edit or a reaction.

Each message the worker gives the host carries what its reply quotes, as that
message is now, so the host draws a quote outside its window. A reply to a
deleted message carries no quote. To test how a host follows a room whose
messages move while its screen is open, send `!source host` in the room: the
worker declares it again without `productSource` and registers it, so the host
stores what the user writes from then on and the other device hears none of
it. `!source product` declares it the product's again, and the host shows the
worker's history, which never held what the host stored meanwhile.
While the host stores messages, incoming peer messages stay in the worker's
history. They do not enter the host's database.

Run `bun test tests/unit/product-kept-room.test.ts` from `playground/` for a
local check without accounts. Two instances of the conversation worker's
room use the WebSocket relay on a temporary loopback port. The test checks
delivery, read receipts, paging and a quote outside the newest page. It
supplies the host callbacks, so it does not test the native screens or SQL.

For the iOS simulator test `HostStoredRoomWorkerTests.productRoomRoundTrip`,
start the relay and build a separate worker from `playground/`:

```bash
bun scripts/peer-relay.ts 19773
# In a second terminal:
PLAYGROUND_PEER_RELAY=ws://127.0.0.1:19773/pr3-local PLAYGROUND_PEER_STORE=product \
  yarn vite build --config vite.config.worker.ts --outDir "$PWD/.next/product-worker"
```

Run the simulator test with `TEST_RUNNER_PLAYGROUND_PRODUCT_PEERS=1` in the
`xcodebuild` environment. It uses two local test sessions, two WebViews and
separate chat databases. It checks a reply and a read receipt across the
relay and verifies neither host stored the conversation. Keep the development
bundle outside `out/`, which is published.

## Deploy

Pushes to `main` deploy automatically via the [Deploy Playground workflow](../.github/workflows/deploy-playground.yml). The steps below mirror that workflow and let you ship out-of-band, for example to test a branch against the live DotNS name.

### Prerequisites

- Node.js 22 (matches CI).
- `bulletin-deploy` installed globally: `npm install -g bulletin-deploy`.

### Deploy from local

```bash
yarn install --frozen-lockfile
yarn build
bulletin-deploy ./out truapi-playground.paseo --js-merkle
```

The build output goes to `./out`. The deploy can fail on transient network errors; CI retries up to 3 times, and you can simply rerun the command locally.

The name carries its TLD because [`bulletin-deploy.config.ts`](bulletin-deploy.config.ts) is present: the deploy then also publishes the product manifest, and the publisher requires the name passed here to match the config's `domain` exactly. `.paseo` is the TLD of the default environment (`paseo-next-v2`); for another environment, pass the matching name and set `PLAYGROUND_DOTNS_NAME` to the same value so the config follows, as [the workflow](../.github/workflows/deploy-playground.yml) does.

Publishing the manifest registers the `app.` and `worker.` subnames, so the signer has to own the base name and cover the registration deposits. Pass `--content-only` to update the site alone and leave the manifest untouched.

### Quick iteration

`deploy:test` skips `--js-merkle`, stays content-only, and cleans up the generated `out.car`:

```bash
yarn deploy:test
```

## License

[MIT](../LICENSE)
