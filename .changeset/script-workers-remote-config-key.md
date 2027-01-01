---
"@parity/truapi-host": minor
---

`CoreRemoteConfig` declares `ScriptWorkersEnabled`, the on/off key `script_workers_enabled`. A host that can run a
product's worker as a script in the core reads it each time a worker starts, and builds a web view while it is off.
Without a Firebase value or an override the key is off.
