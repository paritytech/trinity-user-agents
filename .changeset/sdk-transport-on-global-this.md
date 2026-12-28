---
"@parity/truapi": minor
---

The SDK finds the host's frame channel as `__HOST_API_TRANSPORT__` on the global object, so `getClientSync()` builds a
client where there is no `window`, such as a worker script. A page's `window` is its global object, so nothing changes
in a web view. The global is declared as `var __HOST_API_TRANSPORT__`. A test that fakes `window` as a separate object
has to define the transport on the global object.
