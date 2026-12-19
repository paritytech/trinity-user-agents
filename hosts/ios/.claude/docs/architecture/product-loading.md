# Product loading and refresh

How a product's executables (app, widget, worker) reach disk, how newer releases are found, and how
they reach screens and workers. Code: `Packages/Products/Sources/Products/DotNs/` and
`polkadot-app/Modules/Products/Update/`.

## Storage

| What | Where | Notes |
|---|---|---|
| Archives | `DotNsContent/<hash>/` | Content-addressed, written to a staging folder and moved in place |
| Manifest records | `DotNsContent/Manifests/<base>.json` | Root `manifest` record plus one `executable` record per subname |
| Pointers | `ContentHashCache`: content id → hash | Which archive each executable serves |

A content id (`ProductId`) is the name an executable's archive resolves under:
`app.<base>`, `widget.<base>`, `worker.<base>`, or `<base>` for a legacy product.

Invariants:
- An executable's record and its pointer are applied together (`ExecutableRelease`), so an entry
  point never runs against another release's archive.
- Only `ProductContentLoader.apply` moves an existing pointer. `DotNsResolver.resolveToLocalURL`
  sets one only when none exists.
- Content ids are assumed stable across releases; refresh matches the old and new manifests by
  content id.

## Opening

`ProductContentLoader` is cache first. A surface asks for an `ExecutableKindStrategy`, which
`ResolvedProduct.servedKind(for:)` resolves against the manifest: `.fixed(kind)` serves only that
kind, and `.withAppFallback(kind)` serves the app when the product does not publish `kind`. A
strategy that resolves to nothing the product publishes fails with
`ProductResolutionError.missingExecutable`. The served kind depends only on the manifest, so a
declared executable that fails to download is an error, not a fallback.

- **`open(_:strategy:policy:onPhase:)`**, for an SPA or widget: with a cached manifest and an
  applied archive of the served kind, serves it at once and schedules a background refresh.
  Otherwise fetches the manifest and stages the served kind's archive under `policy`, then adopts
  the manifest and applies the release. The returned content's `kind` is the served kind. SPAs
  pass `.fixed(.app)` and `.untilCancelled`; the prewarmer passes `.fixed(.app)` and
  `.attempts(3)`. An expanded Pocket card's runtime opens `.withAppFallback(.widget)`.
- **`openWorker(_:policy:)`**, for chat bots and workers: with a cached manifest, returns it and
  schedules a refresh. Otherwise fetches the manifest under `policy`. Either way it stages a missing
  worker archive under `policy`, best effort: a failed download is logged, and the worker resolves
  it again when it boots. Callers pass `.attempts(3)`.

The Rust core resolves the worker source from the applied manifest entrypoint and the path of any
script installed through debug settings. The published worker takes precedence. An invalid path
or a missing file fails the launch. The WebView serves the entry and its relative imports from
the selected store only. Chat uses the same source and requires a published worker to declare chat.

## Retry and diagnostics

`withRetry(strategy: NetworkFetchRetryStrategy)`:
- A non-retryable error (`ProductLoadErrorClassifier`) fails at once.
- While the network path is down, it waits without spending an attempt.
- Otherwise it backs off 1 s, doubling to at most 30 s, until the policy's attempts run out.

Loads with the `.open` trigger are diagnosed through `ProductLoadDiagnostics`:
- `contentFetchStalled` once a load reaches 5 failed attempts or 60 s, time offline excluded.
- `contentUnavailable` on a non-retryable error, except dotNS contract errors.

Refreshes use the `.refresh` trigger and are never reported: a cached build is still served.

## Refresh

`refresh(_:including:)` takes the kinds to keep on disk besides the served ones; `refresh(_:)`
passes none. One refresh runs per product at a time. A call whose kinds the running one covers
shares it; a call that needs more waits for it and then runs, so two never commit at once.

1. Read the cached manifest. Without one and with no kinds asked for, there is nothing to refresh.
2. Take the served kinds: those with an applied archive.
3. Fetch the latest manifest and stage the archive of each served or asked-for kind the product
   publishes (`Timing.refreshPolicy`, 3 attempts).
4. Commit: adopt the manifest, then
   - served content id, same hash → apply silently (keeps the record current);
   - served content id, new or removed archive → publish an `ExecutableRelease` on `updates()`;
   - content id nothing serves → apply at once, with no release.

Triggers:
- every cache-hit `open` / `openWorker`;
- an SPA becoming visible (`checkForNewBuild`);
- `ProductUpdateCoordinator` at launch, once the app is in the foreground, and on every return to
  the foreground: the privileged products with the kinds their usages run from, plus products with
  an open SPA.

Privileged products come from the core's `privilegedProducts` list through `PrivilegedProducts`.
Every one keeps its `app` archive; a `chat` or `pocket` usage adds `worker`, and `pocket` adds
`widget`. They are downloaded before anything opens them, including on a fresh install.

The SPA's Refresh button does not refresh: it applies a pending update if there is one, else
reloads the applied build, or restarts a load that never served anything.

## Delivering releases

`ProductUpdateCoordinator` (MainActor) consumes `updates()`. Open SPAs register a presence by
content id.

```mermaid
flowchart TD
  R[ExecutableRelease] --> P{An SPA serves this content id?}
  P -- no --> A[apply]
  P -- yes --> N[Pending + notice: '<Product> has an update']
  N -- Update --> U[apply, then reload every SPA serving it]
  N -- Dismiss --> D[apply once the last SPA closes]
  A --> W{Worker content id?}
  U --> W
  D --> W
  W -- yes --> T[TrUAPIHostRuntime.reloadWorker]
  W --> G[removeSupersededContent]
```

- **Worker releases** (`worker.<base>`, or `<base>` for legacy) ask the core to restart the worker
  if a consumer still holds a claim. The chat handler and Pocket cards follow the worker's
  execution state, so they pick up the restarted worker without being rebuilt. Native workers are
  not reloaded: they pick up the new archive on their next boot.
- **Chat and Pocket renders** follow the same worker state. Each running worker gets a fresh
  render. A disconnect cancels the render and any pending retry. A successful render leaves
  the last tree on screen after completion. Failures on the same worker retry after 1, 2, 4,
  8, 16 and then 30 seconds. An empty render retries in Chat and leaves the cached face in
  Pocket. Chat keeps one subscription per cached message until the bot closes and cancels a
  footer when the room clears or replaces it.
- **Cleanup** runs at start and after every apply. It deletes stored archives that no pointer
  names, no open SPA serves and no pending release holds, once they are older than 10 minutes.

## Known limits

- A worker restart loses the product's in-memory state. A chat message sent while it restarts is
  held in memory and delivered once the worker runs again. It is lost if the app is killed first,
  because Chat has already recorded it as processed. A press on a chat card or a Pocket card sent
  meanwhile is dropped.
- The privileged refresh reads its list from the bundled stack. A build whose stack does not open
  refreshes no privileged product ahead of its first open.
- Uninstalled products keep their manifest and pointers.
