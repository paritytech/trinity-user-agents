---
"@parity/truapi-host": minor
---

Privileged desktop hosts can use `@parity/truapi-host/wasm/desktop` for local signing and `@parity/truapi-host/desktop` to adapt their platform callbacks. The desktop artifact excludes the test host's permission shortcuts. The browser worker still uses the pairing-only artifact.
