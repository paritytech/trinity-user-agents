---
"@parity/truapi-host": major
"@parity/truapi": minor
---

The pairing handshake names the pairing host's stack in a custom `stack` metadata entry: the stack's key in hex, or its
normalised URL when opened by a link without a key. A stack without a link adds none. Older signing hosts
and the released Polkadot apps ignore it. A signed stack makes the deeplink 150 characters longer.

Before it sends anything, a signing host refuses a handshake that names another stack, or its own signed stack when only
one host opened it by a link with the key. If its own stack has no link, it refuses every handshake that names a stack.

`NativePairingError` is now `PairingError` (`PairingException` in Kotlin), with two new cases. `establishPairing` and
`notifyPairingAllowanceAllocation` throw `StackRefused`, with the name and link of the stack to open on the pairing
host. `Stack.checkPairingDeeplink` runs the same check before a host prompts. `establishPairing` throws
`FailedAfterAnswer` when the wallet changes while the answer is being sent, which leaves the peer paired.

Rust hosts call `PairingProposal::answerable_on` instead of `PairedSsoPeer::from_deeplink`, and the `HostRuntime` calls
that answer a pairing link fail with `PairingError`.

`truapi-host signing-host` run from a local descriptor file needs `--stack <link>` to pair with a host that names its
stack. The CLI draws pairing and `stack link` QR codes with less error correction and stops sending its platform
version, so a signed stack's pairing code fits an 80x40 terminal and an iPhone shows only `(cli)` under the CLI's name.
An unsigned stack with a long URL gets only the link there.
