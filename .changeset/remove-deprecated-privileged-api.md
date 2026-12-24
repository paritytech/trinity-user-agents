---
"@parity/truapi-host": major
---

The native exports `privileged_product_id`, `privileged_product_label`, `pinned_pocket_cards`, `host_placed_chats` and `product_id_is_game` are removed, with the `HostPlacedChat`, `PinnedPocketCard` and `PrivilegedProduct` binding types. A host reads its privileged products from `Stack.privileged_products()` and the personhood product from `Stack.personhood_product_id()`.
