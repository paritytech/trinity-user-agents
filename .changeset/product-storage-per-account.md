---
"@parity/truapi": minor
"@parity/truapi-host": major
---

Product storage is kept per wallet, so the next wallet to sign in on a device does not read what the previous one stored. The core stores each value under the signed-in wallet's root public key, or under `anonymous` while nobody is signed in, in keys of the form `truapi:product-storage:v2:<length>:<product id>:<scope>:<key>`. A `localStorage.subscribe` subscription follows a sign-in, a sign-out or a switch to another wallet. On a pairing host, storage calls wait until the core has restored the stored session.

Values under the old `truapi:product-storage:v1:` keys all go to one owner: whoever is signed in the first time a product that has such values uses its own storage after the update, or the signed-out state once the core has found no session to restore in the host's store. On a signing host, and while a pairing host cannot read the stored session, they wait for a wallet. The new `UnscopedProductStorageOwner` core storage slot keeps that choice. A product's values move the next time it uses its storage while that owner is signed in, and a value already stored under the same key is kept. Until then, a product granted access to its storage doesn't see them. `clearProductState` removes the values of every wallet and those that have not moved yet.

Breaking: hosts implement `ProductStorage.keys(prefix)`, which lists the stored keys that start with `prefix`. The iOS `HostStorageBackend` and the Android `HostStorage` gain it too, and native apps find the product a key belongs to with `productStorageKeyOwner`. The test host's `productStorage` and `seedProductStorage` store values for the wallet signed in when they're written, which for `productStorage` is at boot and at each `reset()`. The `truapi-host` CLI writes version 2 storage documents, which earlier releases skip and replace on the product's next write.
