---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

A native app knows an imported stack's tokens, address prefixes and payment asset the first time it starts on that
stack. `BundledStack.importStack` now reads them from the stack's chains and saves them with the descriptor, and
`StackServices.chainFacts(databaseDirectory:bundled:)` returns them.

The import reads Asset Hub, People, Bulletin and the chains of the payment asset. It does not contact any other chain, so
a tool chain that is down does not stop it. Such a chain has no address prefix in `chainFacts`, and no token until the
core has run.

The import connects to the stack's RPC nodes before the person confirms, so those nodes see the device's address. If a
chain does not answer, the import stops waiting for the chains after at most 60 seconds and fails with `Unreachable`. If
the chain that issues the payment asset does not have it, or has it without a symbol or decimals the core can use, the
import fails with `Refused`. A first import that fails this way saves no stack, and the person can try again.

Importing a stack again reads its chains only if the descriptor was fetched again or the saved facts are missing. The
browser's `importStack` does not read the chains.

`truapi-host stack chain-facts` starts at a random node of each chain. When a node fails, it reads only that chain
again, from its next node. If all nodes of a chain fail, it asks them again after 5 seconds, and once more after 10.
