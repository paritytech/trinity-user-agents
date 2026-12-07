---
"@parity/truapi": patch
---

`truapi-host signing-host` runs the core's durable recovery whenever the durable engine reports pending work, including at startup. A transaction whose submission watch ends without a verdict, for example after 30 seconds without an event, now settles from the chain instead of keeping its last status. A recovery run that stops early is retried after a pause that grows by 5 seconds per failed run, up to 60 seconds.
