---
"@parity/truapi-host": minor
---

Native hosts can hand the core funding a provider began outside it, with `adopt_funding_sessions(provider_id, funding)`. Each `AdoptedFunding` becomes an open session assigned to that provider under the id the provider already knows, with no quote and no owner product, whether or not the host offers the provider. Funding whose id the core already holds is left as it is, so the call can be repeated. Swift and Kotlin hosts call `adoptFundingSessions`.
