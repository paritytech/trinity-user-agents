---
"@parity/truapi": patch
---

`truapi-host` routes every chain a stack lists to its own endpoint, the relay and roles such as a product's
`Web3Storage` chain included, so a product reaches each of them through the host's chain methods by its genesis hash. A
genesis hash the stack does not list is still answered by People. The light client runs only the relay, People, Asset
Hub and Bulletin, so another role is reachable over `--chain-backend rpc`. Before a command runs, every listed chain's
endpoint is checked for the genesis hash it is routed as; one that does not answer is logged.
