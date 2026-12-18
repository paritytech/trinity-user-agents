---
"@parity/truapi-host": minor
---

Native hosts can keep host-stored Chat product rooms in a dedicated
Rust-owned SQLite store. `openChatStore(path)` opens or creates the file and
`TrUAPIHostRuntime.setChatStore` installs the handle before any product
execution opens. The existing `ChatPlatform` calls then read and write product
rooms, declarations, messages, reactions and one atomic feed update in the
store; the host's `ChatHostBridge` stays the Chat permission marker and
answers bot registration and bot-room checks. A host without a store keeps the
callback path. The store keeps only the default room configuration of the
mobile hosts and refuses `productSource: true` and `reactionDetails: true`.

`NativeChatStore.importProductRoom` moves one existing native product room into the store in one transaction: the room, its messages and reactions, with exact room, message and reply ids preserved. An edited message is imported as an edit in the store keeps it: its latest text and edit time, and in `ImportedChatMessage.revision` the one revision that edit replaced, with the edit time it had. Older revisions are not imported. A per-room marker makes the import idempotent, so a retry or restart never re-imports legacy rows after the room was deleted. It refuses data it cannot keep faithfully instead of storing a partial room, and leaves DMs, contact chats and legacy bots untouched.

An incompatible legacy room is recorded as native read-only (`NativeChatStore.blockLegacyRoom`), keeps its original history visible in the native store, and blocks `create_room`, host placement and imports for that room id across restarts. A transient import failure records a pending retry (`NativeChatStore.markLegacyRoomPending`) that stays read-only native until a later launch imports it cleanly. The schema exposes `chat_legacy_room_ownership` (`rust` for imported rows and tombstones, `native` for blocked and pending legacy rooms) and `chat_badge_contributions` for active Rust rooms; Rust's badge projection reads the same view, so a notification extension can read both read-only without duplicating rules. Hosts can edit the user's text and place or remove the user's reaction in host-stored rooms. The host chat list shows the declared pinning, activity, preview line, badge (including an empty room and an image), metadata description and empty-room placeholder, and orders native and Rust rooms with one deterministic merge that never compares unrelated store counters.
