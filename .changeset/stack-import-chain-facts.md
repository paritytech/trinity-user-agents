---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

A native app has an imported stack's tokens, address prefixes and payment asset the first time it starts on that stack.
`BundledStack.importStack` reads them from the stack's chains and saves them with the descriptor, and
`StackServices.chainFacts(databaseDirectory:bundled:)` returns them. The browser's `importStack` does not read them.

The import reads only Asset Hub, People, Bulletin and the chains that issue and hold the payment asset, so it works when
another chain of the stack, such as the relay, is down. `chainFacts` has no address prefix for those other chains, and
no token until a running core has read it.

The import connects to the stack's RPC nodes before the person confirms, so those nodes see the device's address. It
waits up to 60 seconds for the chains. If a chain cannot be read, the import fails with `Unreachable`, and trying again
later may work. If the chain that issues the payment asset does not have it, or has it without a symbol or decimals the
core can use, the import fails with `Refused`. A first import that fails in either way saves no stack.

When a node fails, `truapi-host stack chain-facts` asks that chain's next node. It used to read every chain again.
