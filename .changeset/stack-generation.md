---
"@parity/truapi-host": major
---

After a wipe a stack keeps its id but gets new chains, and the core kept using what it had read from the old ones. It
now recognises a wipe by the stack's id, the descriptor's `generation` and the Asset Hub, People and Bulletin genesis
hashes. Manifests are then read again, allowance keys are asked for again, and the ring-VRF registry loses the rings on
chains that are gone. The session and stored permissions stay.

A pairing host restores a session with the usernames it stored, without waiting on dotNS, and looks them up on every
activation. When they change, `account.connectionStatusSubscribe` reports `Connected` again and the host gets another
`AuthState.Connected`.

The first start after the update treats everything the core cached as another run's. The stored ring-VRF registry is
dropped with its provider choices, so a product with an auto-signing key gets `KeyNotRegistered` until it lists its keys
again on a pairing host, or registers them again on a signing host.
