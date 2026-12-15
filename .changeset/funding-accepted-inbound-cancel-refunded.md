---
"@parity/truapi-host": patch
---

An inbound funding session whose cancel offer the user accepted ends only as `Failed { Refunded }`; the core refuses any other `Failed` reason from the provider with `InvalidDetail`.
