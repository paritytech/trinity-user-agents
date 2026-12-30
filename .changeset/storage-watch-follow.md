---
"@parity/truapi-host": patch
---

Storage watches, runtime metadata, the runtime versions an extrinsic signs and dispatch outcomes are read on the shared `chainHead_v1_follow` for the blocks it pins. The runtime code hash that keys the shared metadata download is read with a `hash` storage operation on the follow the call was made on.
