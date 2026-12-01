---
"@parity/truapi": patch
---

A `truapi-host` pairing host now looks the session's usernames up each time it activates the session. When the account
in use has a new username, as after a stack wipe, the user's core and product storage move to the new username's
directory, so the user keeps their permissions and product data. Each user directory records its account in an
`account` file, so a rename is recognised after a restart too, and a directory that belongs to another account is not
taken. Connecting as another account still switches to the directory of its username.
