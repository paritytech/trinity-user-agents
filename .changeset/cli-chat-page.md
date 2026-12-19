---
"@parity/truapi": minor
---

`truapi-host dev --worker-bundle <file>` serves a chat page for the worker of
the product it runs, so a chat worker can be tried with no phone. The page at
`/chat` boots the worker, which connects on `/worker` as a `Worker` of the same
product and session, and shows its console in a log pane. `dev` serves Chat
from a chat store of the core created for the run, as iOS and Android do. The
page draws the rooms the product declares with their chat list rows, messages,
reactions, replies and footers, and what a person does there reaches the worker
as on a phone: as a `userAction` in a room the worker registered, and as
`MessagePosted` with peer `native` otherwise. A refusal of the product fails
the message or undoes the change, and the open room shows its reason. Other
host modes serve none of these routes, and every plain HTTP route of the frame
port refuses a peer that is not on this machine.

With `TRUAPI_CHAT_LOG` set, `dev` writes what the store took from the core and
the messages sent from the page to that file, one JSON line each, naming the
product. The in-memory chat host that `signing-host` and `pairing-host` use for
a `Worker` keeps each room and bot under its product: a product lists, reads
and posts to its own rooms only, also after the run selects another product.
