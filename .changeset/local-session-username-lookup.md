---
"@parity/truapi-host": patch
---

A signing host's own session that started before its user's username was registered gets the username once the dotNS gateway registers it, without a restart. Until then the core watches the gateway's `AccountNames` record of the session's accounts at finalized blocks. It then reports the session's usernames to the host through `authStateChanged`, and a product's `getUserId` answers with the username.
