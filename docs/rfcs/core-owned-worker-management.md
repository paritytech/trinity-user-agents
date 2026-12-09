---
title: "Core-owned worker management"
owner: "@pgherveou"
status: draft
---

# RFC — Core-owned worker management

## Summary

This RFC introduces a `WorkerManager` in the Rust core of each host. It starts, stops and monitors product workers.
Host modalities such as Chat and Pocket claim a product's worker while they need it. The manager gives them access to
the same worker once it can accept calls and stops it when the last caller releases its claim.

## Motivation

- iOS and Android duplicate worker management in `TrUAPIWorkerManager` and `TrUAPIWorkerSupervisor`. The two
  implementations can disagree on what callers see. For example, after a failed start, iOS clears the current
  execution and Android publishes `Failed` with the cause. Both report the failure to the core for retry.
- Future native hosts will run product workers in interpreters owned by the Rust core, such as QuickJS for JavaScript
  and Wasmi for WebAssembly. A manager in the core can apply the same lifecycle rules to those workers and to the
  WebViews used today.

The [Worker Lifecycle RFC](worker-lifecycle.md) defines which modalities hold a reference to a worker and for how long.
This RFC defines how the host uses those references to start and stop the worker and give each holder access to
the worker, including after a reload.

## Approach

The Rust `WorkerManager` decides when each product worker starts and stops. It delegates execution to an implementation
of the `WorkerEngine` trait. Today, the mobile hosts implement this trait using WebViews. Future implementations can
live directly in the Rust core and use interpreters such as QuickJS for JavaScript workers or Wasmi for WebAssembly
workers.

A host modality such as Chat or Pocket takes a **claim** while it needs a product's worker and releases it when done.
Claims for the same product share one worker. The Rust manager asks the engine to start it on the first claim and stop
it on the last release. Once the worker's module has started and its connection is live, the manager gives callers an
**execution**, a handle for sending requests to that worker.

![The host app holds claims and requests reloads after product updates. The Rust core manages worker lifecycles. Mobile WebView engines live in the host today. Future interpreters can live in the core.](assets/core-owned-worker-management/architecture.svg)

### Claims and readiness

Swift, Kotlin and JavaScript expose the same operations. The Swift example shows how a Pocket card holds a claim while
it displays updates from a product's renderer.

```swift
let claim = host.claimWorker(productId: productId)
defer { claim.release() }

guard let execution = await claim.waitForExecution() else { return }
for try await tree in try execution.render(request) {
    updateCard(tree)
}
```

`waitForExecution()` returns the current execution or waits for the next one. `host.workerExecutionState(productId:)`
returns a subscription to one product's worker state. Subscribers receive the current state and each subsequent
change, including the new execution after a reload. A call or subscription on the old execution can end. Its caller
can use the same claim to get the replacement.

| State                | Meaning                                                                               |
| -------------------- | ------------------------------------------------------------------------------------- |
| `Idle`               | The worker has zero claims.                                                           |
| `Pending`            | At least one claim is active. The worker is starting, reconnecting or awaiting retry. |
| `Running(execution)` | The current worker's module has started and its connection is live.                   |

### Manager and engine

The manager uses `WorkerLedger` to count claims and track the state of each product's worker. Each time it starts a
worker, it gives the engine a new `WorkerAttempt`. The engine uses the attempt to open one execution for the worker and
report when the module starts or the worker fails.

```rust
pub trait WorkerEngine: Send + Sync {
    /// Start the worker and return the handle the manager uses to stop this launch.
    fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch>;
}

pub trait WorkerLaunch: Send + Sync {
    /// Cancel startup or stop the running worker. The manager calls this once
    /// after closing any execution for this launch.
    fn stop(&self);
}
```

![The first claim starts the worker. The manager publishes Running after the module starts and the connection is live. Releasing the last claim stops the worker.](assets/core-owned-worker-management/lifecycle.svg)

### Replacement and recovery

- **Product update.** The host updater calls `host.reloadWorker(productId:)` after it applies a new version of a worker.
  If the worker has active claims, the manager keeps them and closes the old execution. Observers receive `Pending`,
  then `Running` with the new execution. If the worker is idle, the next claim starts the new version.
  If the core later observes applied updates directly, it can make `reloadWorker` internal.
- **Failure.** If startup fails or times out, or the worker crashes, the manager retries while a claim remains. The
  first retry is immediate. The delay increases after repeated failures.
- **Lost connection.** The manager publishes `Pending` and waits for the worker to reconnect. If it reconnects before
  the deadline, the manager publishes `Running` with the same execution. If the deadline expires while a claim is
  active, the manager starts a replacement.

### Host implementations

| Host                            | Worker engine                                                                                                                     |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| iOS and Android today           | Product code runs in a `WKWebView` on iOS or a `WebView` on Android. Native bridge callbacks attach the WebView to the execution. |
| Web today                       | dotli runs QuickJS in a dedicated Web Worker. The web SDK connects it to the Wasm host through a frame channel.                   |
| Native hosts in a later release | The Rust core will own the worker interpreters, such as QuickJS for JavaScript and Wasmi for WebAssembly.                         |

## Trade-offs

The engine still fetches the product's worker code. Moving that into the core is a separate RFC.
