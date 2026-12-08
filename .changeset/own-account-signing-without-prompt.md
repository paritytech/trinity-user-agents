---
"@parity/truapi-host": major
---

A product that creates a transaction or signs a payload with its own account gets no confirmation prompt from the host it runs on. `createTransaction` and `signPayload` with another product's account still ask, once per kind and owning product, and `signRaw` still asks every time. A pairing host sends the request to the phone, which still reviews every request a paired host relays.

The test host records no review for these calls, so `getSigningLog()` and `reviews()` no longer list them, and a refused confirmation no longer fails them.
