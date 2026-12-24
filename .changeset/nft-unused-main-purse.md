---
"@parity/truapi-host": patch
---

`exportDeviceTransferData` leaves the main NFT purse out while it has no items. A host whose user has no NFTs then has nothing to send for them.
