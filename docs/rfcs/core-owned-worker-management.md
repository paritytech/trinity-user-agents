---
title: "Core-owned worker management"
owner: "@pgherveou"
status: draft
---

# RFC — Core-owned worker management

## Summary

This RFC introduces a `WorkerManager` in the Rust core of each host. It starts, stops and monitors product workers.
Host features share one worker per product and can call it once its module has started and its connection is live.

## Motivation

- On iOS, `TrUAPIWorkerManager` exposes a worker when its script loads. On Android, `TrUAPIWorkerSupervisor` does
  the same. A feature can receive `NotConnected` on its first call and must retry even though the host considers the
  worker ready.
- Both hosts report a failed start to the core for retry, but features see different states while they wait. On iOS the
  worker has no current execution. On Android the supervisor publishes `Failed` with the cause.

The [Worker Lifecycle RFC](worker-lifecycle.md) defines how long a feature holds a reference to a worker. A feature can
keep that reference across a reload, so it also needs to know when it can call the replacement worker.

## Approach

A feature takes a **claim** on a product's worker. The manager starts the worker on the first claim and stops it on the
last release. The manager decides when the worker is ready. The host supplies the engine that runs the product code.

![Worker ownership and the Swift API. Features hold claims, the Rust manager tracks readiness, and the engine runs the worker.](assets/core-owned-worker-management/architecture.svg)

### Claims and readiness

Swift, Kotlin and JavaScript expose the same operations. In Swift, a Pocket card can hold a claim while it renders.
The **execution** is the handle the card uses to call the worker.

```swift
let claim = host.claimWorker(productId: productId)
defer { claim.release() }

guard let execution = await claim.waitForExecution() else { return }
for try await tree in try execution.render(request) {
    updateCard(tree)
}
```

`waitForExecution()` returns the current execution or waits for the next one. To follow the worker across restarts,
a feature uses `host.workerExecutionState(productId:)`. In Swift this returns an `AsyncStream` that emits the
product's current state and then each change. Observing the state does not take a claim.

| State | Meaning |
| --- | --- |
| `Idle` | No feature holds a claim. |
| `Pending` | A feature holds a claim. The worker is starting, reconnecting or waiting for a retry. |
| `Running(execution)` | The current worker's module has started and its connection is live. |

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

`WorkerEngine::start` returns a handle for that launch. When the manager stops or replaces the worker, it closes
the execution and calls `WorkerLaunch::stop` once. This also cancels a start in progress.

![The first claim starts the worker. The manager publishes Running after the module starts and the connection is live. Releasing the last claim stops the worker.](assets/core-owned-worker-management/lifecycle.svg)

### Replacement and recovery

- **Reload.** `host.reloadWorker(productId:)` keeps existing claims and closes the old execution. Observers receive
  `Pending`, then `Running` with the replacement execution.
- **Failure.** If startup fails or times out, or the worker crashes, the manager retries while a claim remains. The
  first retry is immediate. The delay increases after repeated failures.
- **Lost connection.** Observers receive `Pending`. If the worker reconnects before the deadline, they receive
  `Running` with the same execution. Otherwise the manager replaces the worker if a claim remains.

### Host implementations

| Host | Worker engine |
| --- | --- |
| iOS and Android today | Product code runs in a `WKWebView` on iOS or a `WebView` on Android. Native bridge callbacks attach the WebView to the execution. |
| Web today | dotli runs QuickJS in a dedicated Web Worker. The web SDK connects it to the Wasm host through a frame channel. |
| Native hosts in a later release | The Rust host will start QuickJS directly through the same `WorkerEngine` trait. |

## Trade-offs

The engine still fetches the product's worker code. Moving that into the core is a separate RFC.
