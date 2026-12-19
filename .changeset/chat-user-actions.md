---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

A product can take what the user does in a room as user actions, whoever
stores the room's messages. `chat.registerUserActions({ roomId })` registers a
room until the next `createRoom` of it. Only a Worker registers: a host that
does not send user actions, or another execution, gets `Unsupported`, and the
host keeps sending the user's messages as `MessagePosted`. `chat.onUserAction`
keeps its v0.2 request and answer, so a product built with an earlier client
answers the same frames.

In a room the host stores, the native chat store decides in one transaction
whether the core sends a message of the user as a user action or the host
posts it as `MessagePosted`, never both: `NativeChatStore.appendUserMessage`
answers the message with its `route`. The core sends the message with its own
id, time and quoted message id, and sends edits, reactions placed and removed,
and a `Seen` for each message of another participant that the user saw. The
product answers `Acknowledged` once it took the action; an error refuses it,
and the host marks the message failed or undoes the edit or reaction, and
shows the product's `Rejected` reason in the room while the user has it open
(`NativeChatStore.observeRefusals`). The core
sends each action once: a message whose answer is lost, or that was on its way
when the app stopped, is marked failed, and a later delivery or read receipt
still moves it on. Status changes a product reports only move a message
forward, and a quote of a message that has not arrived yet is kept until it
arrives. The chat store schema moves to version 2.

One host runtime at a time sends a store's user actions: the one whose
`setChatStore` came last, until it stops. A room takes the user-action route
only while the runtime whose Worker registered it holds the store, so a runtime
built to replace another takes a room once its own Worker registers the room
again, and nothing reaches a Worker of the runtime it replaced. An action the
replaced runtime had not sent yet is refused: its message fails, or its edit
or reaction is undone.
