---
"@parity/truapi-host": major
---

`ProductRuntimeConfig.stack` takes the bytes of the host build's config and of the descriptor copy the config names:
`{ config, descriptor }` replaces `{ pointer, descriptor, allowsReservedValues }`. The core reads the stack's link and
the build's policy on reserved values from the config, a `*.build.json` file in the format
`truapi-host stack verify --config` checks. The core refuses a config it cannot read, and refuses `pointer` or
`allowsReservedValues` on `stack` by name.
