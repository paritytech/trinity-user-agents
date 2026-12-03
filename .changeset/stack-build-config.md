---
"@parity/truapi": minor
---

`truapi-host stack verify --config <file>` checks a host build config, the JSON file that names the stack a build runs
and the build's policy on reserved values, together with the descriptor copy beside it. It reads no network. It fails
when the config is malformed, when the core would refuse the copy under the config's policy, when the config allows
reserved values for a stack that names none, and when the copy is past `expiresAt`. A publisher can run it on its own
config before a build.
