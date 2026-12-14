---
"@parity/truapi-host": patch
---

Native hosts read every privileged product from `privileged_products(network_suffix)`. Each entry carries the product id and what a host uses the product for: the chat it places (`Chat`, with the room id and name), the Pocket card it pins (`Pocket`, with the card id and title) and the Collectibles slot (`Collectibles`). `personhood_product_id(network_suffix)` names the product a host derives the person keys and the identity account under, and `product_id_is_game` tells whether a product id is the game product.

`privileged_product_id`, `privileged_product_label`, `pinned_pocket_cards` and `host_placed_chats` are deprecated. They stay exported and return what they returned before, now read from the same list.
