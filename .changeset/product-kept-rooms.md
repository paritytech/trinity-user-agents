---
"@parity/truapi-host": minor
---

Native hosts can show a Chat room whose product keeps its messages
(`productSource`). `NativeChatStore.openProductRoom` opens the room's screen:
the observer gets the window the core holds, the page kept from the last open
at once and then the product's newest page, and the product's feed updates
while the screen is open. The host stores none of these messages. The screen
asks the product for older and newer pages, pages to a quoted message with
`jumpTo`, and sends the user's text, edits, reaction toggles, deletes and seen
marks; each action answers whether the product took it, with its reason when
it refused, and `NativeChatRefusedAction.Delete` names a refused delete. A
text sent from a window paged away from the newest messages shows the newest
page first. `closeRoom` keeps the newest page for the next open and releases
the product's Worker. A room the product keeps takes the user's actions without
`registerUserActions`, as a product built for v0.2 expects; registering one
only picks the Worker that takes them. The store still refuses `productSource`
at `createRoom` until the hosts turn it on.
