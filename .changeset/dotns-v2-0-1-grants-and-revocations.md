---
"@parity/truapi": patch
---

On a dotNS deployment that declares release 2.0.1 or later, username lookups show a name only when the account owns its node in the dotNS registry, so a name governance revoked and issued again to another account no longer appears on the previous holder. `truapi-host register-name` and lite-name attestation treat a name under a live whitelist grant as unavailable, since the 2.0.1 gateway refuses to issue or reserve it. Deployments on earlier releases behave as before.
