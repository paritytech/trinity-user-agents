---
"@parity/truapi": patch
---

The `truapi-host` signing host serves funding as an app does. `TRUAPI_FUNDING_PROVIDER_NAMES` lists the providers it
offers from dotNS; the overlay takes the core's default route and the user picks a quote. When the core asks for a
provider's worker, the host fetches the bundle the provider publishes on dotNS and runs it under `bun` with a cleared
environment, or runs the local script `TRUAPI_FUNDING_WORKERS` names, and kills it when the core lets it go. Published
workers are not sandboxed, so list only providers you trust. `/funds add` and `/funds send` open a session on the
user's own behalf over crypto, card or bank, as an app's Balance card does. Provider screens print as links;
`/funds sessions`, `resume`, `cancel`, `close` and `write` act on a session as the user. `TRUAPI_FUNDING_LEDGER`
completes top-ups and payments on test networks, and `/funds send contact` pays a contact through it.
`make e2e-funding-cli` runs the funding battery against it.
