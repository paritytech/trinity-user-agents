---
"@parity/truapi-host": minor
---

The native `Stack` has a new method in Swift and Kotlin, `networkSuffix()`, which returns the bytes that personhood
proof contexts are built from: the stack's dotNS TLD, such as `paseo`. A host can call it on the bundled stack before
the runtime starts, for example to build the proof contexts of its allowances. The core refuses any newer copy of the
stack with a different TLD, so every runtime built on that stack gets the same value. The browser host API doesn't
change.

`Stack` also gets `parseProductLink(input:)` and `productIdFromName(name:)`. They read a product link the way the core
reads navigation: a link under any TLD the stack accepts names the product by the id the stack serves it under. On a
stack whose TLD is not `dot`, they read a `dot` link as the stack's own product, so `game.dot.li` on a `paseo` stack
opens `game.paseo`. The free functions of the same name still take an explicit TLD and match only that one.
