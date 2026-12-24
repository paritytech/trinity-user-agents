---
"@parity/truapi": minor
---

The core resolves `Materials` nodes for a chat message card, `RenderContext::ChatMessage`, and a room footer card, `RenderContext::ChatRoomFooter`, beside the two Pocket card contexts, when the host turns materials on. A host with materials off sees no change. A host with materials on that draws chat cards without materials must resolve those cards only once it draws them, since the core no longer settles their nodes `Unsupported` for it.
