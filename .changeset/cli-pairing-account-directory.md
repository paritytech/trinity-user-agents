---
"@parity/truapi": minor
---

A `truapi-host` pairing host keeps each user's state in a directory named by the account's root public key,
`<account>_pairing_host`, instead of by its username. The core now looks the session's usernames up each time it
activates the session, and after a stack wipe an account's username can change or go to another account. The user keeps
their permissions and product data under a new username, and another account that gets the username starts from its own
directory. From a directory named by username, a pairing host takes only the session and its pairing keys, so the user
stays signed in and is asked for each product's permissions again after the update.
