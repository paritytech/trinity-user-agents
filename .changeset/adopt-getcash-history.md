---
"@parity/truapi-host": minor
---

Funding that ended before the core took it over is adopted as history: `AdoptedProgress` gains `Delivered` (a top-up, with what was credited), `PaidOut` (a withdrawal) and `Failed` (either, with its reason and no money moved). Each is listed by `funding_history` under its provider, marked as already told to the user and never handed to the provider, and the adopting call answers only the ids of the sessions the provider now serves. Native hosts hand the core what they recorded for getcash with `adopt_getcash_history(provider_id, top_ups, payments)`: each `SettledTopUp` and `SettledPayment` becomes a history row, at most 256 of each, and a record of a job the core holds as a session is left out. Swift and Kotlin hosts call `adoptGetcashHistory` after `adoptGetcashFunding`.
