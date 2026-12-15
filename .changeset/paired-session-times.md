---
"@parity/truapi": minor
"@parity/truapi-host": major
---

A pairing host drops a paired session once it is 30 days past pairing. The core records the time a session was paired
in the new `SessionTimes` core storage slot, and when it restores the session in the `AuthSession` slot, at boot or
after a store change, it clears a session paired 30 days ago or more, with its automatic-signing and allowance grants.
Its `ProductSubtree` slots for products not opened since launch stay, as for any session the core clears, and removing
them is the host's job, so a session that expires at boot leaves all of them.
The check runs only on those restores, so a host that keeps running past the 30 days without a store change keeps the
session until its next restore. A session given to `activateExternalSession` is the host's to expire. A session stored
without times keeps working, and its 30 days start at the first restore that sees it. Hosts back `SessionTimes` with the
same store as `AuthSession`, shared the same way: a host that routes core storage slots by key, as dot.li does, routes
`SessionTimes` with `AuthSession`. The core deletes `PairingDeviceIdentity` once a login commits or a stored session is
restored, since the session holds the same keys.

The `truapi-host` CLI's pairing host ends its sessions the same way, and clears `SessionTimes` with the auth session.
