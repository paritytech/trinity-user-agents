---
"@parity/truapi": minor
---

A `truapi-host` pairing host keeps each user's state in a directory named by the account's root public key,
`<account>_pairing_host`, instead of by its username. The core now looks the session's usernames up each time it
activates the session, and after a stack wipe an account's username can change or go to another account. The user keeps
their permissions and product data under a new username, and another account that gets the username starts from its own
directory. Directories named by username are not read, so a pairing host asks for each product's permissions again after
the update.
