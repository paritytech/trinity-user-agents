---
"@parity/truapi": patch
---

truapi-host connects to each chain over RPC through one endpoint picked at random from the stack's `rpc` list instead of always the first, so the runs on a stack spread over a chain's endpoints. Once a command starts, its pick holds for the whole run, even when that endpoint fails. When a refreshed descriptor no longer lists a picked endpoint, truapi-host names that endpoint in its log and asks for a restart; adding or reordering endpoints does not.
