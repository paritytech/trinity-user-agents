---
"@parity/truapi": patch
---

truapi-host connects to each chain over RPC through one endpoint picked at random from the stack's `rpc` list instead of always the first, so the runs on a stack spread over a chain's endpoints. The pick holds for the whole run, and the CLI asks for a restart only when a refreshed descriptor no longer lists the chosen endpoint. A run stays on its endpoint even when that endpoint fails.
