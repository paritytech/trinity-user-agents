---
"@parity/truapi": minor
---

A `truapi-host` pairing host now keeps each user's state in a directory named by the account's root public key,
`<account>_pairing_host`. Earlier releases named it by the username. The core looks a session's usernames up on every
activation, so after a stack wipe an account's username can change or go to another account. A user keeps their
permissions and product data under a new username, and another account that gets the username starts from its own
directory. On the first start after the update, the pairing host takes only the session and the pairing state from the
old directory named by username, so the user stays signed in, but products start without their permissions, auto-signing
keys and stored data.
