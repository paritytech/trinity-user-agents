---
"@parity/truapi": minor
"@parity/truapi-host": major
---

The core's signing host keeps what it knows about each wallet's pairing hosts in the new `PairedPeers` core storage slot (index 20): when each pairing began and which keys it no longer serves. Hosts back it like the wallet's other core records and never clear it while the wallet stays signed in, since clearing it forgets which keys are refused.

When a host serves pairings through `resumePairing`, the core ends every pairing 30 days after it began, however often its keys changed. A pairing that began before the wallet's `PairedPeers` slot did counts as beginning with the slot. The core refuses keys it revoked or replaced, including in a serve loop that is already running. It answers a pairing host's key change itself: it registers a statement allowance for the new keys, records the change, answers, and disconnects the old keys. Since each change registers an allowance, it refuses to change keys that a change made less than 12 hours before. The old keys keep being told they are disconnected for as long as their pairing could still be served. The browser signing host cannot register statement allowances, so it rejects every key change. `disconnectPairedHost` given keys a key change replaced ends the pairing on the keys it moved to. A transport the host runs itself, through `handleSsoRequest`, answers a key change with `Unsupported` and enforces none of this. `peerStanding` says whether a peer's keys are still served, but it knows when a pairing began only for one answered through `establishPairing`: it counts any other as beginning with the `PairedPeers` slot, so it reads that pairing as expired 30 days after the slot began.

The `truapi-host` CLI's signing host serves its paired hosts through `resumePairing`, so it enforces these limits and serves key changes. It stores a peer's new keys in `paired-hosts.json` in place of the old ones, and removes a peer whose pairing expired or was revoked.

A pairing host that signs out with a key change still unanswered also disconnects the new keys.
