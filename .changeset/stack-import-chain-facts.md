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
later may work. The import fails with `Refused` if a chain has another genesis hash than the descriptor says, or if the
payment asset is missing from its chain or has no symbol or decimals the core can use. A first import that fails in
either way saves no stack. An import that used a descriptor saved earlier fetches it again before it fails, and reads
the chains once more if it changed.

If the build config sets `paymentAssetIds`, a stack imported on iOS or Android has to name a payment asset the app can
use. Without one the import fails with `Refused`, because the app's wallet would not work.

When a node fails, `truapi-host stack chain-facts` asks that chain's next node.
