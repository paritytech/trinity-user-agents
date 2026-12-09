---
"@parity/truapi-host": patch
---

A profile lookup reads the TLD, the `registry` address and the `contentResolver` address of the dotNS protocol registry
in one request, through the Multicall3 contract at the stack's `dotns.multicall3` address. On a stack without that
address, the lookup reads them in separate requests.

`dotns.multicall3` joins the fields whose change sets `restartRequired`, because the core reads the address only when it
starts.
