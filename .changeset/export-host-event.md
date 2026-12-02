---
"@parity/truapi": minor
---

The core answers what a host may report. `export_host_event(marker, attributes)` checks a marker against the same table that governs the core's own events and hands back the record to send, or nothing where the table does not export it. The severity it carries is the table's rather than the caller's, so one signal lands at one level on every host instead of at whichever level each host picked.

An attribute the table does not declare for that marker is dropped and the signal is kept, which is how the core's own builder treats one. A key the table declares as a label is always dropped, because a label is written in the core's own source and everything crossing this boundary was handed to the core. Text is escaped and bounded the way the core bounds any string a host hands it, so a newline or a bidirectional override cannot reach what the host sends, and the record is capped exactly as a core event is.

The table names no host marker, so a host asking about one of its own lifecycle signals is told to report nothing.
