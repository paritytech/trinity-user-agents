---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

Add the `honour` service. `vote` and `clear` cast or clear the user's Honour vote on a subject with the personhood key after the host shows a sheet, and `statusSubscribe` follows the product's latest vote or clear on that subject until it is finalized or fails. `InBlock` carries the block's hash and number, so a product can read the subject's score at that block.

A subject is a dotNS name (`{ tag: "DotNs", value: asProductId("chess.dot") }`), a tag shared by every product (`{ tag: "Tag", value: "rust" }`), or something that belongs to a dotNS name, a product's or a person's (`{ tag: "Item", value: { scope: asProductId("market.dot"), id: "item-8f3a" } }`). The host reads a dotNS name under the stack's TLD, so on a `paseo` stack `chess.dot` votes on `chess.paseo`. Its id on chain is the `blake2_256` of `"honour/subject/dotns:" ++ name`, `"honour/subject/tag:" ++ tag` or `"honour/subject/item:" ++ scope ++ "/" ++ id`, with each name as the host reads it. A tag is 1 to 128 bytes of `a-z`, `0-9`, `-` and `_`; an item id is 1 to 128 bytes of `a-z`, `0-9`, `-`, `.`, `_` and `/`; a name under a TLD the stack does not serve and any other subject fail with `InvalidSubject`.

`truapi-host` always prompts for an Honour sheet, also under `--auto-accept`, `/approval automatic` and `dev`, and declines it without a terminal.
