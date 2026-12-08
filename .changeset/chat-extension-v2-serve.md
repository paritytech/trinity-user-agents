---
"@parity/truapi": major
"@parity/truapi-host": major
---

The core serves the Chat Extension v2 requests of `chat`: `setRoomMetadata`, `setRoomPreview`, `deleteRoom` and
`updateFeed`, and the configuration that each `createRoom` declares. It screens every field and checks that the product
hosts the room. A field of these requests that fails the screen fails the call with `MalformedFrame`, except an
oversized text or custom payload in `updateFeed`, which fails it with `MessageTooLarge`. The node of a HOP media item
must be one of the HOP nodes the stack lists, written as the stack writes it. Any other node fails the screen, also on a
stack that lists none. An id of these requests and of a version 2 `createRoom` passes byte for byte or fails the screen:
one with surrounding whitespace or not in Unicode NFC is refused, never rewritten. A display name is trimmed but keeps
the spelling the product wrote.

`deleteRoom` refuses only a room that the product takes part in as a bot, and passes every other room to the host,
which deletes a room that does not exist without an error. A host that does not serve `setRoomMetadata`,
`setRoomPreview`, `deleteRoom` or `updateFeed` answers `Unsupported`, and any other failure of the host fails the call
with `HostFailure`. A room with the default configuration is a room the host stores, and the host stores its feed
updates; a room with `productSource` only shows them.

In a room the host stores, the user writes and reacts only through the host: a feed update or a preview that names the
user as the author of a message, of the message a reply quotes, or of a reaction fails with `NotOwner`. A feed update or
a preview with a contact event, a call or a payment body answers `Unsupported`: the host draws these with its own
strings, and the core does not serve them yet.

The icon of a version 2 `createRoom` (`icon?: ImageSource`), the icon change of `setRoomMetadata` (`Keep`, `Remove` or
`Set(ImageSource)`) and an image badge of `setRoomPreview` (`ImageSource`) are the image sources of the renderer: inline
PNG, JPEG or WebP bytes of at most 64 KiB, the CID of a Bulletin preimage, or a path in the product's archive. Any other
value fails the screen and fails `createRoom` with `Unknown`.

Version 1 room creation keeps its wire and its icon rules: an icon those rules refuse still fails `createRoom`. Of the
icons they accept, an inline PNG, JPEG or WebP image sent as a `data:` URL with a Base64 payload is preserved and
reaches the host as an `ImageSource` with the same bytes. Any other accepted icon, such as an `https` URL, an inline GIF
or AVIF image, or an image `data:` URL without a Base64 payload, creates the room without a custom icon.

A message body, a room description and an empty-room text may carry U+200B (zero width space) and the tag characters
of subdivision flags, as text a person writes, also in the text of `postMessage`. The other bidi and control characters
stay refused.

A version 2 reaction, in a feed update, a message's reaction summaries or a preview, is one emoji or emoji sequence of
the Unicode emoji data, not text. The host receives its fully qualified form, so a bare U+2764 and U+2764 U+FE0F are
the same reaction, and two summaries of one message that name the same emoji fail the screen. A skin tone makes a
different emoji. The reaction of `postMessage` keeps its rules.

`createRoom` is one call to the host. The host keeps the configuration of the request with the room, for a new room
and for a room that exists, or refuses it before it creates anything. A change of `productSource` discards the stored
messages or the cached pages of the room, and its preview.

Breaking for a v2 product: the configuration has `productSource` and `reactionDetails`. A room with `productSource`
also gets the `Seen` user action when the user sees its newest message, because RFC 0002 makes seen reports part of
the message source. `setRoomPreview` and `updateFeed` have no `RateLimited` error. The version 2 `createRoom` request
of 0.33.0 and of this release do not decode each other: a product built against 0.33.0 gets `MalformedFrame` from a
host with this release, and a product built against this release gets it from a 0.33.0 host. The same holds for a
`setRoomMetadata` that changes the icon and a `setRoomPreview` with an image badge, whose icons are image sources now.
The version 1 `createRoom` wire is not affected.

Breaking for a web host that serves chat: its `chat` callbacks must now also implement `chatRoom`,
`setChatRoomMetadata`, `setChatRoomPreview`, `deleteChatRoom` and `updateChatFeed`, and its `createChatRoom` keeps
`request.config` with the room. The `request.icon` of `createChatRoom` is an `ImageSource` or `undefined`, not text, for
a room of either version. `chatRoom` answers how the product takes part in a room: the tag `Unknown` for a room
the product never created, `Bot` for a room it takes part in as a bot, or `Hosted` with the configuration of a room it
hosts, and the core calls it once before each change to a room. `setChatRoomMetadata`, `setChatRoomPreview`,
`deleteChatRoom` and `updateChatFeed` answer `"Applied"`, or `"Unsupported"` for a request the host does not serve. A
typed host that leaves out a callback does not compile, and a raw callback set without one serves no chat at all. A
callback that throws fails the request with `HostFailure`, with two exceptions: a throwing `createChatRoom` fails
`createRoom` with `Unknown`, and a throwing `chatRoom` fails `setRoomFooter` with `Unknown`.

Breaking for a Rust `ChatPlatform` host: `create_chat_room` keeps `request.config` with the room, or refuses it before
it creates anything, and its `request.icon` is an `Option<ImageSource>`. It has no default, so a host that keeps only
the default configuration refuses any other itself.
`ChatPlatform` has a required `chat_room`, which answers a `ChatRoomState`, how the product takes part in the room:
`Unknown` for a room the product never created, `Bot` for a room it takes part in as a bot, or `Hosted` with the
configuration of a room it hosts. The core calls it once before each change to a room, and a host that cannot read its
rooms returns an error. `ChatPlatform` also has `set_chat_room_metadata`, `set_chat_room_preview`, `delete_chat_room`
and `update_chat_feed`. Each answers a `ChatRoomChangeOutcome`, and each has a default that answers `Unsupported`.
A Rust host that builds its stack from parts passes `Stack::new` the URLs of the HOP nodes it lists, as a descriptor's
`hop` service writes them, before the reserved values. An empty list lists none, and the core then refuses every HOP
media item.

The chat host of the `truapi-host` CLI keeps only the default configuration and refuses any other, and it answers
`Unsupported` to `setRoomMetadata`, `setRoomPreview`, `deleteRoom` and `updateFeed`.
