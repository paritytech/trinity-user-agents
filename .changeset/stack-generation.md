---
"@parity/truapi-host": major
---

After a wipe a stack keeps its id but its chains are new, and the core kept using what it had read from the old ones. It
now stops: cached product, Worker and App manifests are read again, allowance keys are asked for again, and the ring-VRF
registry loses the rings on chains that are gone. The session and stored permissions stay.

The core tells a restart by the stack's id, the descriptor's `generation` and the Asset Hub, People and Bulletin genesis
hashes, so a wipe that changes a hash is caught even when `generation` was left as it was.

A session comes up with the usernames in its blob without waiting on dotNS, and both hosts look them up on every
activation. A lookup that finds no username clears them on the signing host too. When a lookup changes the usernames,
`account.connectionStatusSubscribe` reports `Connected` again and the host gets another `AuthState.Connected` with them.

On the first start after the update, with no wipe, nothing the core stored about the chains carries a run yet:

- Cached manifests are read again.
- A pairing host asks for each product's allowance again.
- The stored ring-VRF registry is not read, and the next update replaces it, so every registration and provider choice
  in it is lost. A product that holds an auto-signing key gets `KeyNotRegistered` from `ring_vrf_sign` and the ring-VRF
  alias calls on either host. On a pairing host listing the product's keys copies the phone's listing back in; on a
  signing host, whose registry is the only record, the product registers its keys again.
