---
"@parity/truapi-host": major
---

Native host SDK breaking change: open a product worker through the startup attempt supplied to the worker engine, which a host running its workers in WebViews implements with its WebView host. Report module start and failure on that attempt. Hosts that previously handled `requestWorkerTransition`, called `openProductExecution` with `Worker`, or reported `workerExited(productId)` must adopt this API. Every native runtime is constructed with a worker engine. Regenerate Swift and Kotlin bindings with the updated native library.

Open an app or widget execution with `openAppExecution` or `openWidgetExecution` in place of `openProductExecution`. Both take the product ID and one `ExecutionCallbacks` value that carries the host callbacks with the optional Chat and game ones. The attempt's `openExecution` takes the same value.

The web runtime does not export `workerExited` and does not read a `workerCrashing` callback.

Android and iOS can observe the execution as it starts, reconnects or retries. Rust publishes it after the module starts and its bridge authenticates.

Rust hosts access the shared `WorkerManager` through `host.workers()` and take a scoped claim with `host.hold_worker()`. Replace uses of `WorkerLedger`, `HostRuntime::worker_ledger()` and `RuntimeServices::worker_ledger` with the manager returned by `workers()`.

Replace `host_logic::worker::WorkerController` with `truapi::WorkerPlatform` and register it with `host.workers().install_platform(...)`. Implement `start_worker(product_id, attempt_id)` and `stop_worker(product_id)` in place of `request_worker_transition`. Import `WorkerTransition` from `truapi`.
