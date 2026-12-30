---
"@parity/truapi-host": major
"@parity/truapi": minor
---

The core pairs a signing host with other hosts, serves them and unpairs them. `pairHost(deeplink)` reads a pairing code,
asks the user, asks the host for the peer's statement slot, keeps the paired host in the core database and answers the
handshake. `servePairedHosts()` serves the active wallet's paired hosts for as long as the host holds its stream of
changes, `unpairHost(peer)` removes one, and `pairedHosts()` with `pairedHostChanges()` says which hosts are paired.

Native hosts use `PairedHost.pairingId` with `deviceSyncCheckpoint`, `advanceDeviceSyncCheckpoint` and
`saveDeviceSyncOffer`. The core stores outgoing progress and the last offer with the pairing. A new pairing starts
with both fields unset. An acknowledgement for a retired pairing cannot advance its replacement.

A host that shows the core's confirmation prompts has to handle the new `PairHost` variant of `UserConfirmationReview`,
which carries the peer and the metadata of its pairing code. A native host that pairs implements
`allocatePairedHostSlot` and `releasePairedHostSlot`. Their defaults refuse to allocate.

Pairing codes are versioned. The core reads version 2 and the new version 3, whose metadata keys can grow without a new
version, and answers in the version of the code. `PairingProposalMetadata` gains `stack` and loses `hostIcon`.

Removed from the native runtime: `establishPairing`, `resumePairing`, `notifyPairingAllowanceAllocation`,
`notifyPairingFailed`, `disconnectPairedHost`, `devicePaired` and `parsePairingDeeplink`. Hosts paired through them are
not carried over and pair again.

`truapi-host signing-host` keeps its paired hosts in the session's core database and no longer reads
`paired-hosts.json`. `/devices --remove` always removes the pairing, so its `--force` flag is gone.
