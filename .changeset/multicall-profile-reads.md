---
"@parity/truapi-host": patch
---

A profile lookup reads the `registry` and `contentResolver` addresses of the dotNS protocol registry in one request,
through the Multicall3 contract at the stack's `dotns.multicall3` address. A stack without that address reads them in
separate requests.
