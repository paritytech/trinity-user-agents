---
"@parity/truapi-host": major
---

Native hosts implement `WorkerEngine.start(attempt)` and return a `WorkerLaunch` as soon as they schedule startup. Use `attempt.productId()` to select the product and `attempt.openExecution` with the native bridge callbacks to connect its WebView. Report module startup and failure on the attempt. When Rust retires the launch it calls `launch.stop()` to cancel startup or dispose the WebView. This replaces `requestWorkerTransition`, `openProductExecution` with `Worker`, and `workerExited(productId)`. Supply the engine when constructing the runtime. Ship the library with Swift and Kotlin bindings regenerated for it. UniFFI checks the native observation, reload and shutdown method checksums at startup. When the stack serves the product, `claimWorker` returns a `WorkerHold` through UniFFI and a `WorkerClaim` through the Swift and Kotlin SDKs. Handle `nil` in Swift and `null` in Kotlin when the stack declines the claim.

Open apps with `openAppExecution` and widgets with `openWidgetExecution`. Each open operation accepts an `ExecutionCallbacks` value with the host callbacks and optional Chat and game callbacks.

Web SDK hosts implement `workerEngine.start(attempt)` and return a `WorkerLaunch` with `stop()` immediately. Use `attempt.productId` to select the product and `await attempt.openExecution()` to connect it. Report module startup and failure through `attempt.moduleStarted()` and `attempt.failed(reason)`. For direct Wasm use, return a launch handle from `startWorker(attempt)` and open the frame channel with `attempt.openExecution(callbacks)`. The module-start report and the product handshake make that attempt ready.

On web, await `runtime.claimWorker(productId)` and handle `undefined` when the stack declines the claim. Use `await claim.waitForExecution()` or collect `runtime.workerExecutionState(productId)` with `for await` to get a running execution. Call render and publish Chat or renderer actions on that execution. The observation ends when its host closes or the consumer exits the loop. Reload preserves the claim and closes the old execution.

Rust hosts get their shared `WorkerManager` through `host.workers()` in place of `WorkerLedger`, `HostRuntime::worker_ledger()` and `RuntimeServices::worker_ledger`. Replace manual acquire and release calls with `host.hold_worker(&product_id)`. Dropping its `WorkerHold` releases that claim.

Implement `truapi::WorkerEngine` and install it with `host.workers().install_engine(...)` in place of `host_logic::worker::WorkerController`. In `start(attempt)`, use `host.workers().open_execution(&attempt, factory)`. The factory returns the value needed by the engine and its `WorkerTransport`. Use `host.worker_product_runtime(&attempt, sink)` for each product connection. Its handshake marks that connection live and disposing it reports the disconnect. When the attempt retires, the manager closes its transport and calls `stop()` on the launch returned by `start`.

Rust hosts can register a `WorkerCrashObserver` with `host.workers().set_crash_observer(...)` before installing the engine. The third consecutive failure in a streak reaches the host through `HostCallbacks.workerCrashing` on mobile or the optional `workerCrashing` host callback on web.
