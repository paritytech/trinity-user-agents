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

`NativePairingError` is now `PairingError` (`PairingException` in Kotlin). `establishPairing` and
`notifyPairingAllowanceAllocation` throw its new case, `StackRefused`, with the name and link of the stack to open on
the pairing host. `Stack.checkPairingDeeplink` replaces `parsePairingDeeplink`: it returns the same proposal after
checking the stack. Rust hosts call `PairingProposal::answerable_on` instead of `from_deeplink`, and `establish_pairing`
then `resume_pairing` instead of `respond_to_pairing`. `HostRuntime::establish_pairing` and
`HostRuntime::notify_pairing_allowance_allocation` fail with `PairingError`.

`truapi-host signing-host` run from a local descriptor file needs `--stack <link>` to pair with a host that names its
stack. The CLI draws pairing and `stack link` QR codes with less error correction and stops sending its platform
version, so a signed stack's pairing code fits an 80x40 terminal and an iPhone shows only `(cli)` under the CLI's name.
An unsigned stack with a long URL gets only the link there.
