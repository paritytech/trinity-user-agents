---
"@parity/truapi": patch
---

truapi-host picks one endpoint at random from each chain's `rpc` list in the stack and connects to the chain over RPC through it, so the runs on a stack spread over a chain's endpoints. Once a command starts, its pick holds for the whole run, even when that endpoint fails. truapi-host logs the endpoint changes in a refreshed descriptor only when it drops a picked endpoint, and the log names that endpoint and asks for a restart.
