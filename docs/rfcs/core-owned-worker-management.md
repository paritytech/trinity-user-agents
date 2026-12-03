---
title: "Core-owned worker management"
owner: "@pgherveou"
status: draft
---

# RFC — Core-owned worker management

## Summary

Each host has one Rust `WorkerManager`. It starts a product’s worker on the first claim, publishes an execution when the
worker can answer calls, and stops it on the last release. The engine supplies the platform-specific code to run the
worker. [Tracking issue #2383](https://github.com/paritytech/trinity-user-agents/issues/2383)

![The five worker calls shared by Swift, Kotlin and JavaScript, the Rust manager and engine traits, and where each platform runs product code.](assets/core-owned-worker-management/architecture.svg)

## Motivation

The iOS manager and Android supervisor each decide when a WebView worker is ready. Both expose it as soon as its script
loads. A consumer that calls it before its connection is live receives `NotConnected` and has to retry. The apps also
handle startup failures differently. iOS reports a failure to the core for retry. Android leaves the worker failed.

The Worker Lifecycle RFC defines which features hold a reference and for how long. All hosts need the same rule for
turning those references into a callable worker, including when a worker is replaced while a feature still holds its
reference. [Worker Lifecycle](worker-lifecycle.md)

## Approach

### Engine

For each start, the manager gives the engine a **worker attempt**. It identifies the product, lets the engine open one
execution on the issuing host, and accepts startup and failure reports for this start. The engine returns a **launch**
as soon as it schedules startup. The manager keeps that launch so it can stop the worker even while its module is
loading.

```rust
pub trait WorkerEngine: Send + Sync {
    fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch>;
}

pub trait WorkerLaunch: Send + Sync {
    fn stop(&self);
}
```

Swift, Kotlin and JavaScript engines call `attempt.openExecution(…)`. Mobile engines attach a WebView using native
bridge callbacks. On the web, the SDK connects the product worker to the Wasm host through a frame channel. The engine
calls `attempt.moduleStarted()` when the product module starts and `attempt.failed(reason)` if startup fails or the
worker later crashes. Only reports for the current attempt can change the worker’s state.

When the manager retires an attempt, it closes its execution and calls `stop()` exactly once on the returned launch. The
engine cancels pending startup work and disposes the worker it created. If the manager retires the attempt during
`start`, it stops the launch as soon as `start` returns. An engine that fails before returning a launch cleans up any
resources it acquired.

### Claims and observation

A consumer takes a claim while it needs a product’s worker. Consumers of the same product share one worker and each
releases its own claim. Observing a worker gives the consumer its current state and subsequent updates. On Android, a
slow collector receives the latest available state.

| Observed state       | Meaning                                                                  |
| -------------------- | ------------------------------------------------------------------------ |
| `Idle`               | The product has no claims. The first claim starts a worker.              |
| `Pending`            | A claim is held. The worker is starting, reconnecting or awaiting retry. |
| `Running(execution)` | The current attempt’s module has started and its connection is live.     |

An **execution** lets a consumer send requests to that particular worker. For example, Pocket uses it to request a card
and display each redraw.

```swift
let claim = host.claimWorker(productId: productId)
defer { claim.release() }

guard let execution = await claim.waitForExecution() else { return }
let request = ProductRendererRenderRequest(
    context: .pocketCard(cardId: "weather"),
    payload: Data()
)
for try await tree in try execution.render(request) {
    updateCard(tree) // Display each redraw in the UI.
}
```

![A first claim starts a launch. The module-start report and a live connection make the execution callable. On the last release, the manager publishes Idle and stops that launch.](assets/core-owned-worker-management/lifecycle.svg)

### Replacement and recovery

- **Reload.** Claims survive replacement. When reloading a running worker, the manager publishes `Pending`, then
  `Running` with a new execution when the replacement is ready. Calls through the old execution can no longer reach the
  worker.
- **Failure.** While a claim is held, the manager retries a failed or timed-out start. The first retry is immediate.
  Repeated failures increase the delay.
- **Lost connection.** A running worker returns to `Pending` when its last live connection drops. Reconnecting before
  the deadline restores `Running` with the same execution. If the deadline expires while a claim is held, the manager
  replaces the worker.

## Trade-offs

Engines still fetch and start the product module. An engine implemented in Rust could run WebAssembly with Wasmi or
JavaScript with QuickJS and use the same lifecycle and consumer APIs.
