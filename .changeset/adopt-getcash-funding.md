---
"@parity/truapi-host": minor
---

Funding the core adopts says how far it had come: `AdoptedFunding` carries `progress`, an `AdoptedProgress` of `NotStarted`, `PaymentReceived`, `Crediting` (a top-up the host already holds, by its id and amount) or `Released`. A session adopted past `NotStarted` counts as money moved from the start. Native hosts hand the core getcash's stored job records with `adopt_getcash_funding(provider_id, top_ups, withdrawals)`, which reads the values of `getsome.funding.jobs` and `getsome.withdraw.jobs` and adopts each job that still owes the user something. Swift and Kotlin hosts call `adoptGetcashFunding`.
