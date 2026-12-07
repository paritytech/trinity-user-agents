---
title: "Core-owned worker management"
owner: "@pgherveou"
status: draft
---

# RFC — Core-owned worker management

## Summary

This RFC introduces a `WorkerManager` in the Rust core of each host. It starts, stops and monitors product workers.
Host modalities such as Chat and Pocket claim a product's worker through the manager. Each claim lets its holder wait
for an **execution**, the handle it uses to call the worker.

## Motivation

- iOS and Android each implement worker management, so callers can see different behavior for the same failure.
  On iOS, `TrUAPIWorkerManager` clears the current execution after a failed start. On Android,
  `TrUAPIWorkerSupervisor` publishes `Failed` with the cause. Both report the failure to the core for retry.
- Future worker engines will run JavaScript with QuickJS or execute WebAssembly modules inside the Rust core. A
  core-owned manager can start and monitor those workers directly and apply the same readiness rules to today's WebViews.

The [Worker Lifecycle RFC](worker-lifecycle.md) defines which modalities hold a reference to a worker and for how long.
This RFC defines how the host uses those references to start and stop the worker and give each holder a callable
execution, including after a reload.

## Approach

A **claim** is one holder's reference to a product's worker. Claims for the same product share one worker. The manager
asks the engine to start it on the first claim and stop it on the last release. It makes the execution available once
the worker's module has started and its connection is live.

![Worker ownership and the Swift API. Modalities hold claims, the Rust manager tracks readiness, and the engine runs the worker.](assets/core-owned-worker-management/architecture.svg)

### Claims and readiness

Swift, Kotlin and JavaScript expose the same operations. The Swift example shows how a Pocket card holds a claim
while it displays updates from a product's renderer.

```swift
let claim = host.claimWorker(productId: productId)
defer { claim.release() }

guard let execution = await claim.waitForExecution() else { return }
for try await tree in try execution.render(request) {
    updateCard(tree)
}
```

`waitForExecution()` returns the current execution or waits for the next one. `host.workerExecutionState(productId:)`
returns a subscription to one product's worker state. In Swift, the subscription is an `AsyncStream`. It delivers the
current state and each subsequent change, including when a reload replaces the execution.

| State                | Meaning                                                                               |
| -------------------- | ------------------------------------------------------------------------------------- |
| `Idle`               | The worker has zero claims.                                                           |
| `Pending`            | At least one claim is active. The worker is starting, reconnecting or awaiting retry. |
| `Running(execution)` | The current worker's module has started and its connection is live.                   |

### Manager and engine

The manager uses `WorkerLedger` to count claims and track the state of each product's worker. Each time it starts a
worker, it gives the engine a new `WorkerAttempt`. The engine uses that attempt to open one execution on the host and
report when the module starts or the worker fails. The manager ignores reports from an attempt it has replaced.

```rust
pub trait WorkerEngine: Send + Sync {
    fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch>;
}

pub trait WorkerLaunch: Send + Sync {
    fn stop(&self);
}
```

`WorkerEngine::start` returns a handle for that launch. When the manager stops or replaces the worker, it closes the
execution and calls `WorkerLaunch::stop` once. This also cancels a start in progress.

![The first claim starts the worker. The manager publishes Running after the module starts and the connection is live. Releasing the last claim stops the worker.](assets/core-owned-worker-management/lifecycle.svg)

### Replacement and recovery

- **Reload.** `host.reloadWorker(productId:)` keeps existing claims and closes the old execution. Observers receive
  `Pending`, then `Running` with the replacement execution.
- **Failure.** If startup fails or times out, or the worker crashes, the manager retries while a claim remains. The
  first retry is immediate. The delay increases after repeated failures.
- **Lost connection.** Observers receive `Pending`. If the worker reconnects before the deadline, they receive `Running`
  with the same execution. Otherwise the manager replaces the worker if a claim remains.

### Host implementations

| Host                            | Worker engine                                                                                                                     |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| iOS and Android today           | Product code runs in a `WKWebView` on iOS or a `WebView` on Android. Native bridge callbacks attach the WebView to the execution. |
| Web today                       | dotli runs QuickJS in a dedicated Web Worker. The web SDK connects it to the Wasm host through a frame channel.                   |
| Native hosts in a later release | The Rust core will run JavaScript with QuickJS or execute WebAssembly modules through the same `WorkerEngine` trait.              |

## Trade-offs

The engine still fetches the product's worker code. Moving that into the core is a separate RFC.
