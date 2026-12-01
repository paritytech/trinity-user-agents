---
"@parity/truapi": patch
---

A `truapi-host` pairing host now looks the session's usernames up each time it activates the session. When the account
has a new username, as after a stack wipe, the user's permissions, allowances and product storage are carried to the new
username's directory, so the user keeps them. Connecting as another account still switches to that account's own
directory.
