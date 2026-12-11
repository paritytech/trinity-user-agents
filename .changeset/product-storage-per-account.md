---
"@parity/truapi": minor
"@parity/truapi-host": major
---

Product storage is kept per wallet, so the next wallet to sign in on a device does not read what the previous one stored. While nobody is signed in, products read and write separate signed-out values. A `localStorage.subscribe` subscription follows sign-ins, sign-outs and wallet switches, and on a pairing host storage calls wait until the core has restored the stored session.

Values under the old `truapi:product-storage:v1:` keys go to the first wallet a pairing host's core restores or signs in after the update, or to a signing host's own wallet. They move the next time the product uses its storage while that wallet is signed in. `UnscopedProductStorageOwner` documents the other cases.

Breaking: hosts implement `ProductStorage.keys(prefix)`, and so do the iOS `HostStorageBackend` and the Android `HostStorage`. A host with one shared store clears a product in `clearProduct` by removing the keys that start with `truapi:product-storage:v2:<length>:<product id>:`. Native apps find the product a key belongs to with `productStorageKeyOwner`. The test host stores `productStorage` and `seedProductStorage` values for the wallet signed in at the time. The `truapi-host` CLI writes version 2 storage documents, which earlier releases skip and overwrite.
