---
"@parity/truapi-host": major
---

Import syntax-only `parseProductId` from `@parity/truapi-host/product-id`. Its module initializes WASM during import;
the function is synchronous and returns the SDK's branded `ProductId`. Failures are typed `ProductIdError` variants.
The raw `wasm/web` and `wasm/testing` entries have no free `parseProductId` export.
Stack-aware `runtime.parseProductId` and native Swift/Kotlin calls keep their existing contracts.
