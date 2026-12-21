---
"@parity/truapi-host": minor
---

A product's statement-store allocation that finds no free slot asks the user before it replaces one. The host receives a `StatementSlotReplacement` review through `confirmUserAction`, naming the calling product and what holds the slot (`StatementSlotHolder`: another product, the wallet's sign-in account, a tracked account, or unknown). Agreeing registers the product in the oldest slot past the runtime's replacement cooldown; refusing answers the product `Rejected`. The prompt is shown to trusted products too, and is not raised when no slot is past the cooldown, in which case the product receives `NotAvailable`. The `truapi-host` CLI declines it under `--auto-accept`.
