---
"@parity/truapi-host": major
---

Native hosts implement `WorkerEngine.start(productId, attempt, host)` and `stop(productId, attemptId)`. In `start`, use the supplied host to call `openWorkerExecution(attempt, callbacks)`. A native WebView host uses the returned execution to connect its worker. Report module startup and failure on `attempt`. This replaces `requestWorkerTransition`, `openProductExecution` with `Worker`, and `workerExited(productId)`. Supply the engine when constructing the runtime. Ship the library with Swift and Kotlin bindings regenerated for it. UniFFI checks the native observation, reload and shutdown method checksums at startup. Raw callers receive the shared `WorkerHold` from `claimWorker`. Swift and Kotlin SDK callers continue to receive a `WorkerClaim`.

Open apps with `openAppExecution` and widgets with `openWidgetExecution`. Each open operation accepts an `ExecutionCallbacks` value with the host callbacks and optional Chat and game callbacks.

Web SDK hosts supply `workerEngine.start(productId, attempt, host)` and `stop(productId, attemptId)` in their runtime options. Replace `subscribeWorkerDemand` and `reportWorker` with `await host.openWorkerExecution(attempt)`, `attempt.moduleStarted()` and `attempt.failed(reason)`. For direct Wasm use, `startWorker(productId, attempt, host)` supplies the issuing host and the shared `WorkerAttempt`. Open the frame channel with `host.openWorkerExecution(attempt, callbacks)`. The module-start report and the product handshake make that attempt ready.

Native and web observers receive a callable execution when a worker is running. On web, use `state.execution` from `runtime.observeWorker(productId, listener)`. Reload preserves the claim and closes the old execution.

Rust hosts get their shared `WorkerManager` through `host.workers()` in place of `WorkerLedger`, `HostRuntime::worker_ledger()` and `RuntimeServices::worker_ledger`. Replace manual acquire and release calls with `host.hold_worker(&product_id)`. Dropping its `WorkerHold` releases that claim.

Implement `truapi::WorkerEngine` and install it with `host.workers().install_engine(...)` in place of `host_logic::worker::WorkerController`. In `start(product, attempt)`, use `host.workers().open_execution(&attempt, factory)`. The factory returns the value needed by the engine and its `WorkerTransport`. Use `host.worker_product_runtime(&attempt, sink)` for each product connection. Its handshake marks that connection live and disposing it reports the disconnect. When the attempt retires, the manager closes its transport and asks the engine to stop that worker.

Rust hosts can register a `WorkerCrashObserver` with `host.workers().set_crash_observer(...)` before installing the engine. The third consecutive failure in a streak reaches the host through `HostCallbacks.workerCrashing` on mobile or the optional `workerCrashing` host callback on web.
