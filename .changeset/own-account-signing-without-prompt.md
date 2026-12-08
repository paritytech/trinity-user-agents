---
"@parity/truapi-host": major
---

A product that signs with its own account gets no confirmation prompt from the host it runs on, whichever call it uses: `createTransaction`, `signPayload`, `signRaw`, `signVrf`, their legacy-account forms, and the deprecated unwatermarked `signRaw`. Signing with another product's account still asks, and so does signing with the wallet's identity account. A pairing host sends the request to the phone, which still reviews every request a paired host relays.

The test host records no review for these calls, so `getSigningLog()` and `reviews()` no longer list them, and a refused confirmation no longer fails them.
