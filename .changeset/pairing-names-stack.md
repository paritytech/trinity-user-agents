---
"@parity/truapi-host": major
"@parity/truapi": minor
---

The pairing handshake names the pairing host's stack in a custom `stack` metadata entry: the stack's key in hex, or its
normalised URL when opened by a link without a key. A stack with no link adds no entry. Signing hosts on older cores and
the released Polkadot apps ignore the entry. A signed stack makes the deeplink 150 characters longer.

Before it sends anything, a signing host on this core refuses a handshake that names another stack, or its own signed
stack when only one host opened it by a link with the key. If its own stack has no link, it refuses every handshake that
names a stack.

`pairHost` reports a stack mismatch as `PairHostError.StackRefused` (`PairHostException.StackRefused` in Kotlin).
When the hosts use different stacks, the refusal carries the name and link of the stack to open on the pairing host.
Rust hosts can call `PairingCode::require_stack` before preparing their wallet. The core checks the stack again when
pairing a decoded code.

`truapi-host signing-host` run from a local descriptor file needs `--stack <link>` to pair with a host that names its
stack. The CLI draws pairing and `stack link` QR codes with less error correction and stops sending its platform
version, so a signed stack's pairing code fits an 80x40 terminal and an iPhone shows only `(cli)` under the CLI's name.
An unsigned stack with a long URL gets only the link there.
