---
"@parity/truapi-host": minor
---

A signing host that serves a paired host on its own SSO transport gets the same pairing limits and key changes as `resumePairing`. `handlePairedSsoRequest(service, peer, message)` refuses an ended pairing, telling an expired one so, answers a key change and reports the peer's new keys, and revokes the peer's keys on its `Disconnected`; otherwise it answers as `handleSsoRequest` does. `answerOnReplacedKeys(peer, message)` answers what arrives on keys a change replaced, `replacedPeers(peer)` lists the keys on which the host keeps a `Disconnected` posted, and `isSessionKeyChange(message)` tells a host which messages to pass on every delivery. On both transports, the change that replaced a session's keys is answered again when its pairing host sends it again, a few times in a row and then at a bounded rate, so a pairing host whose answer was lost still completes its change.
