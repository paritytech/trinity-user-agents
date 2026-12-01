---
"@parity/truapi": patch
---

A `truapi-host` pairing host now looks the session's usernames up each time it activates the session. When the account
has a new username, as after a stack wipe, the user's core and product storage move to the new username's directory, so
the user keeps their permissions and product data. Each user directory records its account in an `account` file, so a
rename is recognised after a restart too. Connecting as another account still switches to that account's own directory.
