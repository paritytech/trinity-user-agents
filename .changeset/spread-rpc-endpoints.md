---
"@parity/truapi": patch
---

truapi-host connects to each chain over RPC through one endpoint picked at random from the stack's `rpc` list instead of always the first, so the runs on a stack spread over a chain's endpoints. Once a command starts, its pick holds for the whole run, even when that endpoint fails. A refreshed descriptor that no longer lists a picked endpoint is logged by name with a request to restart. One that only adds or reorders endpoints is not.
