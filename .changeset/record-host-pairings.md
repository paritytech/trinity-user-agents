---
"@parity/truapi-host": minor
---

A signing host that pairs through its own handshake records each new pairing with `recordPairing(peer)` before answering its handshake, so the pairing's keys are served for its lifetime; keys whose pairing already ended get that exit back instead. Keys the core has no record of are refused once its pairing records are older than that lifetime.
