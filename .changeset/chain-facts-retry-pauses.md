---
"@parity/truapi": patch
---

`truapi-host stack chain-facts` tries up to three times to read the chains. It waits 5 seconds after the first attempt and 10 after the second, because on the test networks most chains have a single RPC node. It stops at once when trying again can't help, such as when the stack's payment asset doesn't exist on the chain that issues it.
