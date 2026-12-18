---
"@parity/truapi": minor
---

In a runtime without a `window`, `isCorrectEnvironment()` reports `true` and `getClientSync()` builds its client when the host has installed a `HostTransport` as `__HOST_API_TRANSPORT__` on the global object.
