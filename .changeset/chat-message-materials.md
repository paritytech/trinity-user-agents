---
"@parity/truapi": minor
---

The core resolves `Materials` nodes for a chat message card, `RenderContext::ChatMessage`, beside the two Pocket card contexts, when the host turns materials on. The core still settles a room footer node `Unsupported` for a host that resolves it, and the iOS host does not resolve footer trees, so a footer `Materials` node draws plain there. A host with materials off sees no change. A host with materials on that draws chat cards without materials must resolve chat cards only once it draws them, since the core no longer settles a chat message node `Unsupported` for it.
