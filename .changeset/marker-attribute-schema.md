---
"@parity/truapi": major
"@parity/truapi-host": major
---

Every exported marker declares what it carries. The marker table names each attribute a marker may be given and the kind it is given as, and an exported marker carries nothing else. A key written at a call site but not declared in the table is refused on its way in, so a host only ever indexes keys the table named.

The kinds say where a value came from. A label is one of a closed set written in the core's own source, so it cannot be a string the core was handed. Text is a runtime string, bounded rather than closed. The rest are counts and conditions. A label and a runtime string look the same once built, so the table is what tells them apart, and a key declared as a label cannot be filled from text.

The WebSocket bridge carries events rather than lines. Each of its fifteen exported markers reaches a host as the typed attributes every other marker uses, so a refused connection's port is a count and a socket error's kind is a label rather than a sentence the bridge composed. Each connection's events go to the execution that opened it, and the peer address a local marker names stays on the device.

A chain call failure names its kind in the same lowercase form as every other label, so `truapi.chain.call_failed` carries `unavailable` and `host_failure` rather than their Rust spellings.
