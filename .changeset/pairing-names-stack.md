---
"@parity/truapi-host": major
"@parity/truapi": minor
---

The pairing handshake names the pairing host's stack in a custom `stack` metadata entry. The entry holds the stack's
key in hex, or its normalised URL when the stack was opened by a link without a key. A stack with no link adds no entry.
Signing hosts on older cores and the released Polkadot apps ignore the entry. A deeplink naming a signed stack is 150
characters longer, so hosts draw a denser QR code.

Before it sends the pairing host anything, a signing host on this core refuses a handshake that names another stack. It
also refuses its own signed stack when only one of the two hosts opened it by a link with the key. If its own stack has
no link, it refuses every handshake that names a stack.

`NativePairingError` is now `PairingError` (`PairingException` in Kotlin). `establishPairing` and
`notifyPairingAllowanceAllocation` throw its new case, `StackRefused`, which gives the name and link of the stack to
open on the pairing host. `Stack.checkPairingDeeplink` runs the same check before a host prompts or tracks the peer.
Rust hosts call `PairingProposal::answerable_on` instead of `PairedSsoPeer::from_deeplink`, and `respond_to_pairing`,
`establish_pairing` and `notify_pairing_allowance_allocation` on `HostRuntime` fail with `PairingError`.

`truapi-host signing-host` run from a local descriptor file has no link, so it needs `--stack <link>` to pair with a
host that names its stack. The CLI draws pairing and `stack link` QR codes with less error correction and stops sending
its version as the platform version, so the pairing code of a signed stack fits an 80x40 terminal. An unsigned stack's
code fits only when its URL is short; otherwise the CLI shows the link. Without the platform version, an iPhone shows
only `(cli)` under the CLI's name.
