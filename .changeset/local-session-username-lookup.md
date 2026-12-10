---
"@parity/truapi-host": patch
---

A signing host's own session that started before its user's username was registered looks the username up on dotNS when a product calls `getUserId`. The product gets the username, and the core reports the session's usernames to the host through `authStateChanged`.
