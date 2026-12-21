---
"@parity/truapi-host": major
"@parity/truapi": minor
---

The pairing handshake names the pairing host's stack. Its metadata carries a custom `stack` entry with the stack's id:
the key in hex, or the normalised URL of an unsigned stack. The deeplink keeps its
`polkadotapp://pair?handshake=<hex>` shape, and signing hosts that don't read the entry, such as those on older cores
and the released Polkadot apps, ignore it and pair as they did. A stack with no link, such as one read from a local
descriptor file, adds no entry.

A signing host on this core refuses a handshake that names another stack, names one while its own stack has no link, or
names more than one, before it sends the pairing host anything. A handshake that names no stack pairs as before.

Native hosts get `NativePairingError.StackRefused` from `establishPairing` and `notifyPairingAllowanceAllocation`. It
carries a `PairingStackRefusal`, which for another stack gives the name and link of the stack the pairing host has to
switch to. `Stack.checkPairingDeeplink` runs the same check before the host prompts or tracks the peer. A host that
matches `NativePairingError` exhaustively has to handle the new case.

`truapi-host signing-host` run from a local descriptor file needs `--stack <link>` to pair with a host that names its
stack. The CLI draws QR codes with less error correction, so a pairing code that names a signed stack fits an 80x40
terminal. It also stops sending its own version as the platform version, so a phone shows `(cli)` for it.
