---
"@parity/truapi-host": major
---

The core's signing host keeps what it knows about each wallet's pairing hosts in the new `PairedPeers` core storage slot (index 20): when each pairing began and which keys it no longer serves. Hosts back it like the wallet's other core records and never clear it while the wallet stays signed in, since clearing it forgets which keys are refused.

When a host serves pairings through `resumePairing`, the core ends every pairing 30 days after it began, however often its keys changed. It refuses keys it revoked or replaced, including in a serve loop that is already running. It answers a pairing host's key change itself: it registers a statement allowance for the new keys, records the change, answers, and disconnects the old keys. The old keys keep being told they are disconnected for as long as their pairing could still be served. A transport the host runs itself, through `handleSsoRequest`, answers a key change with `Unsupported` and enforces none of this; it asks `peerStanding` before serving a peer.

A pairing host that signs out with a key change still unanswered also disconnects the new keys.
