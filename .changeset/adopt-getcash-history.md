---
"@parity/truapi-host": minor
---

Funding that ended before the core took it over is adopted as history: `AdoptedProgress` gains `Delivered` (a top-up, with what was credited), `PaidOut` (a withdrawal) and `Failed` (either, with its reason and no money moved). Each is listed by `funding_history` under its provider, marked as already told to the user and never handed to the provider, and the adopting call answers only the ids of the sessions the provider now serves. `adopt_getcash_funding` reads getcash's claimed top-ups, done withdrawals and jobs that failed with nothing on their key this way, at most 256 of each kind.
