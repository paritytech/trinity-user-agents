---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

A native app knows an imported stack's tokens, address prefixes and payment asset the first time it starts on that
stack. `BundledStack.importStack` now reads them from the stack's chains and saves them with the descriptor, and
`StackServices.chainFacts(databaseDirectory:bundled:)` returns them.

The core connects to the stack's RPC nodes itself, so the app has nothing new to implement. If a chain does not answer,
the import stops waiting for the chains after at most 60 seconds and fails with `Unreachable`. If the payment asset is
not on its chain, or the core can't use it, the import fails with `Refused`. A first import that fails this way saves no
stack, and the person can try again.

Importing a stack again reads its chains only if the descriptor was fetched again or the saved facts are missing. The
browser's `importStack` works as before.

`truapi-host stack chain-facts` starts at a random node of each chain. When a node fails, it reads only that chain
again, from its next node.
