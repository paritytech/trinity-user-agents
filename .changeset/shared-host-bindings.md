---
"@parity/truapi-host": major
---

Host runtimes, callbacks and helpers use generated UniFFI bindings from the same Rust declarations as Swift and Kotlin.
The raw `wasm/web` and `wasm/testing` entries expose `PairingHostRuntime`, `ProductExecution`, canonical records and
explicitly cancellable subscription handles. The testing bundle also exposes `SigningHostRuntime`. Raw host
constructors are asynchronous; generated handles release their resources through `uniffiDestroy()`.

The worker host helpers retain their typed SDK interface. `@parity/truapi-host/product-id` initializes the shared core
during import and exposes synchronous syntax-only `parseProductId` with typed `ProductIdError` failures.
Stack-aware `runtime.parseProductId` resolves names against the host's configured stack.
