---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

A native app can ship what its stack's chains say of themselves, so a new install knows each chain's native token and
address prefix and the payment asset before the core has read the chains. `StackServices.chainFacts` takes that file as
its new `bundled` argument. What the core has read itself comes first, and the file fills in the rest, for the same
stack and the same payment asset only. An app that passes `nil` gets what the core has read, and a file that is not in
the expected format makes the call throw.

The new command `truapi-host stack chain-facts --config <build config> --out <file>` writes the file. It reads the
chains of the stack the config names over their RPC nodes, and leaves the file as it was when one of them cannot be
read. The daily refresh of the bundled stacks runs it for Parity's configs and keeps the results in
`stacks/chain-facts/`.
