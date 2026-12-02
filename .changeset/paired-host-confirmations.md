---
"@parity/truapi-host": major
---

Every confirmation names who asked for it. `confirmUserAction(review, requester)` and `confirmPermission(review, requester)` take a `ConfirmationRequester`: `Product` for a product running on this host, or `PairedHost` for a request a paired host relayed, carrying the `PairingProposalMetadata` the host gave when it paired and the product it relayed for. Hosts read the requesting product from it instead of tracking it on the side. A native wallet passes the metadata it stored for the host to `openSsoService(ownStatementAccountId, ownEncryptionPublicKey, pairedHost)`; the core trims it and strips the control characters and bidirectional overrides that would rewrite a prompt's text.
