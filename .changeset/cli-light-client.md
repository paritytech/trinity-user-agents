---
"@parity/truapi-host": patch
---

The `truapi-host` CLI can use the embedded smoldot light client instead of public RPC nodes: set `TRUAPI_CHAIN_BACKEND=light-client` or pass `--chain-backend light-client`. RPC stays the default.
