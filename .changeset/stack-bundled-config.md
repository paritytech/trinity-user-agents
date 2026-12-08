---
"@parity/truapi-host": major
---

`ProductRuntimeConfig.stack` is `{ config, descriptor }`, the bytes of the host build's config and of the descriptor copy
that config names, in place of `{ pointer, descriptor, allowsReservedValues }`. The config is a `*.build.json` file in
the format `truapi-host stack verify --config` checks, and the core reads the stack's link and the build's policy on
reserved values from it. The core refuses a config it cannot read, and any other field on `stack`, such as `pointer` or
`allowsReservedValues`, with an error that names the field.
