---
"@parity/truapi": minor
---

`truapi-host dev --worker-bundle <file>` serves `/chat` to test a product's
chat worker without a phone. The page starts the worker on `/worker`, shows
its state and console, and displays the product's rooms, messages and replies.
Each run has its own chat store. The page shows refusals and uses the core
for paging, quote jumps and actions in product-sourced rooms. Other host
modes do not serve the chat page. The frame port serves plain HTTP only to
local peers.

With `TRUAPI_CHAT_LOG` set, `dev` writes what the store took from the core and
the messages sent from the page to that file, one JSON line each, naming the
product. The in-memory chat host that `signing-host` and `pairing-host` use for
a `Worker` keeps each room and bot under its product: a product lists, reads
and posts to its own rooms only, also after the run selects another product.
