---
"@parity/truapi-host": major
---

After a wipe a stack keeps its id but gets new chains, and the core kept using what it had read from the old ones. It
now recognises a wipe by the stack's id, the descriptor's `generation` and the Asset Hub, People and Bulletin genesis
hashes. It then reads manifests again and drops the ring-VRF registry's rings on chains that are gone, and a pairing
host asks for allowance keys again. The session and stored permissions stay.

A pairing host restores a session with the usernames it stored, without waiting on dotNS, and looks the usernames up on
every activation. When a lookup changes them, also by finding no username and clearing them,
`account.connectionStatusSubscribe` reports `Connected` again and the host gets another `AuthState.Connected`.
Activating the selected session again, also with other usernames, keeps it with its allowance keys and the requests
waiting on it. An activation that finds the slot rewritten with that same session rejects with `Changed` and keeps the
session.

On the first start after the update, the core reads manifests again and a pairing host asks for allowance keys again, as
after a wipe. The core also drops the stored ring-VRF registry with its provider choices. On a signing host
`ring_vrf_sign` then fails with `KeyNotRegistered` for every key until its product registers it again. On a pairing host
only a product with an auto-signing key gets `KeyNotRegistered`, until it lists or registers its keys again.
