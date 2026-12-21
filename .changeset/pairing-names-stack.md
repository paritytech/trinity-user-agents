---
"@parity/truapi-host": major
---

The pairing QR names the pairing host's stack. The deeplink is `polkadotapp://pair?handshake=<hex>&stack=<link>`, with the stack link form-urlencoded after the handshake, and a host whose stack has no link, such as a test stack, writes no `stack` item. The Polkadot apps read only the handshake, so they keep pairing. Older cores read everything after `?handshake=` as hex, so a signing host on an older core, such as an older `truapi-host` CLI, fails to decode the new QR and has to be updated.

A signing host on the core refuses a QR that names another stack than it runs, matched by key, or by URL when the stack is unsigned, before it sends the pairing host anything. The person then switches the pairing host to the signing host's stack and scans again. A signing host whose stack has no link refuses every QR that names a stack. Native hosts get `NativePairingError::StackMismatch`, which carries the pairing host's stack link, from `establish_pairing` and `notify_pairing_allowance_allocation`, and `PairingProposal.stack` exposes that link. A QR that names no stack pairs as before.
