---
"@parity/truapi-host": major
---

After a wipe a stack keeps its id but gets new chains, and the core kept using what it had read from the old ones. It
now recognises a wipe by the stack's id, the descriptor's `generation` and the Asset Hub, People and Bulletin genesis
hashes. It then reads manifests again, asks for allowance keys again, and drops the ring-VRF registry's rings on chains
that are gone. The session and stored permissions stay.

A pairing host restores a session with the usernames it stored, without waiting on dotNS, and looks the usernames up on
every activation. When a lookup changes them, `account.connectionStatusSubscribe` reports `Connected` again and the host
gets another `AuthState.Connected`.

On the first start after the update, the core treats everything it cached about the chains as stale. It drops the stored
ring-VRF registry with its provider choices, so a product with an auto-signing key gets `KeyNotRegistered` until it
lists its keys again on a pairing host, or registers them again on a signing host.
