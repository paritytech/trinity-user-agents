---
"@parity/truapi": minor
---

`truapi-host stack verify --config <file>` checks a host build config, the JSON file that selects the stack a build runs
and sets the build's policy on reserved values, together with the descriptor copy the config names, `<name>.json` in
the same directory. It reads no network. It fails when the config is malformed, when the core would refuse the copy
with that config, when the config allows reserved values for a stack that names none, and when the copy is past
`expiresAt`. A team that ships a host build with its own config, such as PCF, can check it before the build.
`truapi-host stack bundle` writes the copy of an unsigned stack too, for a config that does not allow reserved values.
