---
"@parity/truapi-host": major
---

Confirmations of a paired host's requests name that host. A native wallet passes the `PairingProposalMetadata` it stored for the host to `openSsoService(ownStatementAccountId, ownEncryptionPublicKey, pairedHost)`, and the prompts arrive at the new `HostBridge.confirmPairedHostAction(host, review)` and `confirmPairedHostPermission(host, review)` with that metadata cleaned the way `parsePairingDeeplink` cleans it. Both callbacks default to `confirmUserAction` and `confirmPermission`, so a host that does not implement them keeps its current prompts; only the `openSsoService` call has to add the argument.
