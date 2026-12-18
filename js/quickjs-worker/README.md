# QuickJS product client

The Rust host starts a worker after the [bootstrap](bootstrap.js) completes the TrUAPI handshake. Bundle the worker and
its dependencies as a single ES module. A product using `getClientSync()` from `@parity/truapi/sandbox` takes over the
verified [frame channel](connection.js) through `window.__HOST_API_TRANSPORT__`. The product encodes its calls with its
own SDK.

For a standalone script, use the built-in client at `globalThis.truapi`. The
[echo worker](../../playground/public/worker/quickjs-echo.js) subscribes to Chat actions and replies to `!echo` in the
originating room. Use one client per worker. Subscribing with a bundled SDK disposes the built-in client.

`window` aliases `globalThis`. Workers have timers, `queueMicrotask`, UTF-8 codecs, abort signals and a silent console.
They have no DOM, `fetch` or `WebSocket`.

[Codegen](../../scripts/codegen.sh) builds the bundle. To rebuild and test it from the repository root with the
workspace dependencies and generated client in place, run

```sh
node scripts/build-quickjs-worker.mjs
node --test js/quickjs-worker/bootstrap.test.mjs
```
