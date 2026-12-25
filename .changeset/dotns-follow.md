---
"@parity/truapi-host": patch
---

dotNS lookups, the installation registry, the EVM dry run and each batch of the NFT purse scan are read on a lease of the shared `chainHead_v1_follow`.
