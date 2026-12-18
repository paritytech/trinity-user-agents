# QuickJS product client

The Rust host runs a bundled JavaScript worker after the generated `@parity/truapi` client completes its handshake. The
worker gets `globalThis.truapi`. The [echo worker](../../playground/public/worker/quickjs-echo.js) subscribes to chat
actions and replies to `!echo` in the originating room.

[The bootstrap](bootstrap.js) connects to Rust through [a private transport](connection.js) for binary frames, SDK
deadlines and connection closure. The transport removes the connection hook before the worker runs. Timers, UTF-8 codecs
and abort handling stay inside the client bundle.

[Codegen](../../scripts/codegen.sh) builds the bundle. To rebuild and test it from the repository root with the
workspace dependencies and generated client in place, run

```sh
node scripts/build-quickjs-worker.mjs
node --test js/quickjs-worker/bootstrap.test.mjs
```
