---
"@parity/truapi-host": minor
---

Funding the core adopts says how far it had come: `AdoptedFunding` carries `progress`, an `AdoptedProgress` of `NotStarted`, `PaymentReceived`, `Crediting` (a top-up the host already holds, by its id and amount), `Released` or `Refunding` (a failed withdrawal whose payment goes home through a top-up the host already holds). A session adopted past `NotStarted` counts as money moved from the start. Native hosts hand the core what getcash kept outside it with `adopt_getcash_funding(provider_id, values)`: the values are stored in the provider's product storage for the wallet signed in, without replacing any it already holds, and each job under `getsome.funding.jobs` and `getsome.withdraw.jobs` that still owes the user something is adopted. The call fails with nothing adopted when no wallet is signed in or a job store cannot be read, and can be repeated. Swift and Kotlin hosts call `adoptGetcashFunding` with a list of `ProductValue`.
