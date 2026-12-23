---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

A native app can ship what its stack's chains say of themselves, so a new install knows each chain's native token and
the payment asset before the core has read the chains. The file also holds each chain's address prefix, which
`StackServices.chainFacts` gives as the new `addressPrefix`, so an app can show addresses in the format the chain
declares. `chainFacts` takes the file as its new `bundled` argument. The core reads the tokens and the payment asset
itself, and what it has read comes before what the file says. It does not read the prefix, so without the file
`addressPrefix` is `nil`. The file counts only for the same stack, and its payment asset only while the stack names the
same one. When the core's database does not open, everything comes from the file, and the call throws if there is no
file for this stack and its payment asset. A file that is not in the expected format also makes the call throw.

The new command `truapi-host stack chain-facts --config <build config> --out <file>` writes the file. It reads the
chains of the stack the config names over their RPC nodes, and leaves the file as it was when one of them cannot be
read. The daily refresh of the bundled stacks runs it for Parity's configs and keeps the results in
`stacks/chain-facts/`.
