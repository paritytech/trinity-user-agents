---
"@parity/truapi-host": minor
---

On iOS and Android, `createRoom` accepts `productSource: true`. The product
serves pages and live updates and takes user actions without registration.
`NativeChatStore.openProductRoom` keeps the window in memory, not in the host
database. Users can jump to quoted messages, send and edit text, react and
delete their messages. If the quoted message disappeared, the draft stays in
the composer. `reactionDetails: true` remains unsupported.
