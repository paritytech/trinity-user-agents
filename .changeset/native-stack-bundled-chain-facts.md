---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

Native apps can ship a file with what their stack's chains say of themselves, so a new install knows each chain's native
token and the payment asset before the core has read the chains. Pass the file to `StackServices.chainFacts` as
`bundled`. What the core has read comes before what the file says.

The file also gives each chain's `addressPrefix`. The core doesn't read that one, so it is `nil` without the file. When
the core's database does not open, everything comes from the file, and the call throws if there is no file for this stack
and its payment asset. A file that is not in the expected format also makes the call throw.

`truapi-host stack chain-facts --config <build config> --out <file>` writes the file, and leaves it as it was when a
chain cannot be read. `truapi-host stack verify --config <build config> --chain-facts <file>` refuses a file that does
not describe the config's stack and its payment asset.
