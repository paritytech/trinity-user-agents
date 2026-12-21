---
"@parity/truapi-host": major
---

Native hosts implementing render callbacks must switch from `NativeRendererObserver` to `RendererObserver`. To observe a worker from Rust or UniFFI, implement `WorkerObserver`. Its `changed` callback receives the execution handle in the `Running` state, and `finished` signals the end of the observation.
