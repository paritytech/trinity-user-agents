---
"@parity/truapi": patch
---

truapi-host connects to each chain over RPC through an endpoint it picks at random from the stack's `rpc` list, where it used to take the first, so many runs on one stack spread over a chain's endpoints. The pick holds for the whole run: a refreshed descriptor that still lists the chosen endpoint does not trigger a warning to restart. A run still stays on its endpoint when that endpoint fails. The descriptor RFC now says a chain's `rpc` endpoints are in no order of preference, that a reader starts at one it picks at random, and that it should move on to another when a connection fails or drops.
