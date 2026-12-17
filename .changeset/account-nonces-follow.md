---
"@parity/truapi-host": patch
---

Account nonces are read with `AccountNonceApi_account_nonce` on the shared `chainHead_v1_follow`. The next nonce also counts the transactions the host submitted that may still land, so uploads sent back to back take distinct nonces.
