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
