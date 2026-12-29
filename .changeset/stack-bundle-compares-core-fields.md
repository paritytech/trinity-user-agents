---
"@parity/truapi": patch
---

`truapi-host stack bundle --skip-same-projection` writes a fetched copy that changes only the `web-gateway` service, the
`network` or a chain's `paraId`. The core reads these from the copy a host build ships, so a copy left in place gives
the app old values, such as the old address in its share links.
