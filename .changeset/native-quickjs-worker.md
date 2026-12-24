---
"@parity/truapi-host": major
---

The iOS and Android apps run product workers in the Rust core with QuickJS. Ship a single ES module and use
`getClientSync()` from `@parity/truapi/sandbox` or the built-in `globalThis.truapi` client. Workers have no DOM, `fetch`
or `WebSocket`. Native hosts can pass `nativeWorkerEngine` a `WorkerHost` that supplies the worker source and platform
callbacks for each attempt.
