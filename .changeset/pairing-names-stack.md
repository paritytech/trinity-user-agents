---
"@parity/truapi-host": major
"@parity/truapi": minor
---

The pairing handshake names the pairing host's stack in a custom `stack` metadata entry: the key in hex, or the
normalised URL when the stack was opened by a link without a key. A stack with no link adds no entry. Signing hosts on
older cores and the released Polkadot apps ignore it. A deeplink naming a signed stack is 150 characters longer, so
hosts draw a denser QR code.

A signing host on this core refuses a handshake that names another stack, its own stack by another link, or any stack
when its own has no link, before it sends the pairing host anything.

Native hosts get `NativePairingError.StackRefused` from `establishPairing` and `notifyPairingAllowanceAllocation`, with
the name and link of the stack to open on the pairing host. Exhaustive matches on `NativePairingError` need the new
case. `Stack.checkPairingDeeplink` runs the same check before a host prompts or tracks the peer. For Rust hosts,
`PairedSsoPeer::from_deeplink` is gone, and the three `HostRuntime` calls that answer a deeplink fail with
`PairingError`.

`truapi-host signing-host` run from a local descriptor file has no link, so it needs `--stack <link>` to pair with a
host that names its stack. The CLI draws pairing and `stack link` QR codes with less error correction, so the pairing
code of a signed stack fits an 80x40 terminal. An unsigned stack's code fits only when its URL is short; otherwise the
CLI shows the link. The CLI stops sending its version as the platform version, so an iPhone shows `(cli)` for it.
