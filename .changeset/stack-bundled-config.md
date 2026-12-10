---
"@parity/truapi-host": major
---

`ProductRuntimeConfig.stack` is `{ config, descriptor }`, the bytes of the host build's config and of the descriptor copy
that config names, in place of `{ pointer, descriptor, allowsReservedValues }`. The config is a `*.build.json` file in
the format `truapi-host stack verify --config` checks, and the core reads the stack's link and the build's policy on
reserved values from it. The core refuses a config it cannot read, and any other field on `stack`, such as `pointer` or
`allowsReservedValues`, with an error that names the field. A config that does not allow reserved values may name an
unsigned stack, such as a local previewnet-engine network. The core then trusts whoever serves its descriptor, and
takes a fetched copy even when its `sequence` is lower than the one it holds. Later starts keep that copy while builds
bundle the same copy or one with a lower `sequence`.
