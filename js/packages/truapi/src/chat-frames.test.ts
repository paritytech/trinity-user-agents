// Chat Extension v2 frames, as the generated client encodes them.
//
// A host that knows only v2 must accept each v2 call of a product that uses
// this client. The Rust test `truapi/tests/chat_v2_frames.rs` keeps one frame
// for each leg of the v2 methods. The frames are in
// `truapi/tests/snapshots/chat-v2-frames.txt`.
// These tests encode the legs this client sends through the generated codecs
// and the client itself, and compare them with that snapshot. They also give
// the client the host's response frames and read the results it decodes.
//
// `userAction` keeps its v2 frames in every kind of room, so a product built
// with an earlier client answers a host-stored room's user actions the same
// way. `registerUserActions` is new in v0.3.
//
// `postMessage` and `setRoomFooter` keep the shapes of the first SDK. A host
// injects this client into products that use that SDK. Those products call the
// client with the first shapes. `createRoom` has a second version, in which the
// host makes the room id.

import { readFileSync } from "node:fs";

import { err, ok, type Result, type ResultAsync } from "neverthrow";
import { describe, expect, it } from "bun:test";

import { createTransport } from "./client.js";
import { createClient } from "./generated/client.js";
import { bytesToHex, hexToBytes, type CallErrorValue } from "./scale.js";
import {
    MESSAGE_TYPE_REQUEST,
    MESSAGE_TYPE_START,
    encodeWireMessage,
    type WireProvider,
} from "./transport.js";
import * as T from "./generated/types.js";
import * as W from "./generated/wire-table.js";

function unwrap<V>(result: Result<V, { message: string }>): V {
    return result.match(
        (value) => value,
        (error): never => {
            throw new Error(error.message);
        },
    );
}

function frame(
    method: { trait: number; method: number },
    messageType: number,
    value: Uint8Array,
): string {
    return bytesToHex(
        unwrap(
            encodeWireMessage({
                requestId: "p:1",
                payload: {
                    traitId: method.trait,
                    methodId: method.method,
                    messageType,
                    value,
                },
            }),
        ),
    );
}

/** A client over a provider that keeps what the client sends. */
function recordingClient() {
    const sent: string[] = [];
    let deliver: (message: Uint8Array) => void = () => {};
    const provider: WireProvider = {
        postMessage(message: Uint8Array) {
            sent.push(bytesToHex(message));
        },
        subscribe(callback: (message: Uint8Array) => void) {
            deliver = callback;
            return () => {};
        },
        subscribeClose() {
            return () => {};
        },
        subscribeReset() {
            return () => {};
        },
        dispose() {},
    };
    return {
        sent,
        client: createClient(createTransport(provider)),
        receive: (hex: string) => deliver(hexToBytes(hex)),
    };
}

const snapshot = new Map(
    readFileSync(
        new URL(
            "../../../../rust/crates/truapi/tests/snapshots/chat-v2-frames.txt",
            import.meta.url,
        ),
        "utf8",
    )
        .trim()
        .split("\n")
        .map((line) => {
            const [name, hex] = line.split(" ");
            return [name, `0x${hex}`] as [string, string];
        }),
);

// A one-pixel PNG, as the bytes of an inline image: a room icon and an image
// badge are an image source, never a URL to fetch.
const INLINE_ICON: T.ImageSource = {
    tag: "Inline",
    value: "0x89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c020000000b4944415478da6364600000000600023081d02f0000000049454e44ae426082",
};

const config: T.ChatRoomConfig = {
    productSource: true,
    reactionDetails: true,
};

const message: T.ChatMessage = {
    messageId: "m1",
    origin: { participantId: "contact" },
    timestamp: 1_700_000_000_000n,
    body: {
        tag: "RichText",
        value: {
            text: "hi",
            media: [
                {
                    tag: "Image",
                    value: {
                        resource: {
                            tag: "Hop",
                            value: {
                                identifier: `0x${"07".repeat(32)}`,
                                ticket: `0x${"08".repeat(32)}`,
                                node: "wss://hop.example",
                                size: 3n,
                            },
                        },
                        meta: {
                            mimeType: "image/png",
                            sizeBytes: 3n,
                            width: 4,
                            height: 5,
                            placeholder: undefined,
                            alt: "a dot",
                            durationMs: 6n,
                        },
                    },
                },
            ],
        },
    },
    status: "Sent",
    reply: {
        messageId: "m0",
        preview: {
            origin: { participantId: "user" },
            body: { tag: "Text", value: { text: "yo" } },
        },
    },
    editedAt: undefined,
    reactions: [{ emoji: "👍", count: 2, reactedByUser: true, unseen: true }],
    request: true,
};

const call: T.ChatMessage = {
    messageId: "c1",
    origin: { participantId: "user" },
    timestamp: 1_700_000_000_000n,
    body: {
        tag: "Call",
        value: {
            video: true,
            answeredAt: 1_700_000_001_000n,
            closed: { at: 1_700_000_060_000n, byUser: false },
        },
    },
    status: "Delivered",
    reply: undefined,
    editedAt: undefined,
    reactions: [],
    request: false,
};

const custom: T.ChatMessage = {
    messageId: "x1",
    origin: { participantId: "contact" },
    timestamp: 1_700_000_000_000n,
    body: {
        tag: "Custom",
        value: { message: { messageType: "poll", payload: "0x0102" }, alt: "A poll" },
    },
    status: "Sent",
    reply: undefined,
    editedAt: undefined,
    reactions: [],
    request: false,
};

const preview: T.ChatRoomPreview = {
    timestamp: 5n,
    badge: { tag: "UnreadCount", value: { count: 3 } },
    lastMessage: {
        messageId: "m1",
        origin: { participantId: "contact" },
        timestamp: 1_700_000_000_000n,
        body: { tag: "Text", value: { text: "Three new answers" } },
        status: "Delivered",
        replyTo: "m0",
        editedAt: 1_700_000_000_500n,
        request: false,
    },
    lastReaction: {
        emoji: "👍",
        byUser: false,
        message: undefined,
        removed: true,
    },
    unseenReactions: 2,
    pinned: true,
    activity: { text: "Ben is typing", ongoing: true },
};

/** The frame the snapshot keeps under `name`. */
function pinned(name: string): string {
    const frame = snapshot.get(name);
    if (frame === undefined) {
        throw new Error(`the snapshot has no frame named ${name}`);
    }
    return frame;
}

type Client = ReturnType<typeof createClient>;

/**
 * Make one call and check its request frame. Then answer it with a response
 * frame of the snapshot, and give the result that the client reads.
 */
async function answered<E>(
    request: string,
    response: string,
    invoke: (client: Client) => ResultAsync<undefined, E>,
): Promise<Result<undefined, E>> {
    const { sent, client, receive } = recordingClient();
    const result = invoke(client);
    expect(sent).toEqual([pinned(request)]);
    receive(pinned(response));
    return await result;
}

/** Deliver a start frame of the snapshot to a product handler and give what the client sends back. */
async function answering(start: string, install: (client: Client) => void): Promise<string[]> {
    const { sent, client, receive } = recordingClient();
    install(client);
    receive(pinned(start));
    await new Promise((resolve) => setTimeout(resolve, 0));
    return sent;
}

describe("chat extension v2 frames", () => {
    it("encodes the v2 request legs as the Rust snapshot pins them", () => {
        const legs: [string, string][] = [
            [
                "0.create_room.request",
                frame(
                    W.CHAT_CREATE_ROOM,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatCreateRoomRequest.enc({
                        tag: "V2",
                        value: {
                            roomIdSource: "support",
                            name: "Room",
                            icon: INLINE_ICON,
                            config,
                        },
                    }),
                ),
            ],
            [
                "3.post_message.request",
                frame(
                    W.CHAT_POST_MESSAGE,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatPostMessageRequest.enc({
                        tag: "V2",
                        value: {
                            roomId: "room",
                            payload: { tag: "Text", value: { text: "hi" } },
                            alt: "alt",
                        },
                    }),
                ),
            ],
            [
                "6.set_room_footer.request",
                frame(
                    W.CHAT_SET_ROOM_FOOTER,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatSetRoomFooterRequest.enc({
                        tag: "V2",
                        value: { roomId: "room", footer: { tag: "TextInput" } },
                    }),
                ),
            ],
            [
                "4.action_subscribe.start",
                frame(
                    W.CHAT_ACTION_SUBSCRIBE,
                    MESSAGE_TYPE_START,
                    T.VersionedHostChatActionSubscribeRequest.enc({
                        tag: "V1",
                        value: undefined,
                    }),
                ),
            ],
            [
                "11.update_feed.request",
                frame(
                    W.CHAT_UPDATE_FEED,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatUpdateFeedRequest.enc({
                        tag: "V2",
                        value: { roomId: "room", update: { tag: "New", value: message } },
                    }),
                ),
            ],
            [
                "11.update_feed.replaced",
                frame(
                    W.CHAT_UPDATE_FEED,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatUpdateFeedRequest.enc({
                        tag: "V2",
                        value: { roomId: "room", update: { tag: "Replaced", value: call } },
                    }),
                ),
            ],
            [
                "11.update_feed.deleted",
                frame(
                    W.CHAT_UPDATE_FEED,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatUpdateFeedRequest.enc({
                        tag: "V2",
                        value: {
                            roomId: "room",
                            update: { tag: "Deleted", value: { messageId: "m1" } },
                        },
                    }),
                ),
            ],
            [
                "11.update_feed.custom",
                frame(
                    W.CHAT_UPDATE_FEED,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatUpdateFeedRequest.enc({
                        tag: "V2",
                        value: { roomId: "room", update: { tag: "New", value: custom } },
                    }),
                ),
            ],
            [
                "9.set_room_preview.request",
                frame(
                    W.CHAT_SET_ROOM_PREVIEW,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatSetRoomPreviewRequest.enc({
                        tag: "V2",
                        value: { roomId: "room", preview },
                    }),
                ),
            ],
            [
                "9.set_room_preview.image_badge",
                frame(
                    W.CHAT_SET_ROOM_PREVIEW,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatSetRoomPreviewRequest.enc({
                        tag: "V2",
                        value: {
                            roomId: "room",
                            preview: {
                                ...preview,
                                badge: {
                                    tag: "Image",
                                    value: { icon: INLINE_ICON },
                                },
                                pinned: false,
                                activity: undefined,
                            },
                        },
                    }),
                ),
            ],
            [
                "13.user_action.start",
                frame(
                    W.CHAT_USER_ACTION,
                    MESSAGE_TYPE_START,
                    T.VersionedProductChatUserActionRequest.enc({
                        tag: "V2",
                        value: {
                            roomId: "room",
                            action: {
                                tag: "NewMessage",
                                value: {
                                    body: { tag: "Text", value: { text: "hi" } },
                                    replyTo: undefined,
                                    messageId: "m1",
                                    timestamp: 1_700_000_000_000n,
                                },
                            },
                        },
                    }),
                ),
            ],
            [
                "13.user_action.accept",
                frame(
                    W.CHAT_USER_ACTION,
                    MESSAGE_TYPE_START,
                    T.VersionedProductChatUserActionRequest.enc({
                        tag: "V2",
                        value: {
                            roomId: "room",
                            action: { tag: "AcceptRequest", value: undefined },
                        },
                    }),
                ),
            ],
            [
                "13.user_action.pay",
                frame(
                    W.CHAT_USER_ACTION,
                    MESSAGE_TYPE_START,
                    T.VersionedProductChatUserActionRequest.enc({
                        tag: "V2",
                        value: {
                            roomId: "room",
                            action: { tag: "SendPayment", value: undefined },
                        },
                    }),
                ),
            ],
            [
                "13.user_action.delete",
                frame(
                    W.CHAT_USER_ACTION,
                    MESSAGE_TYPE_START,
                    T.VersionedProductChatUserActionRequest.enc({
                        tag: "V2",
                        value: {
                            roomId: "room",
                            action: { tag: "DeleteMessage", value: { messageId: "m1" } },
                        },
                    }),
                ),
            ],
            [
                "15.register_user_actions.request",
                frame(
                    W.CHAT_REGISTER_USER_ACTIONS,
                    MESSAGE_TYPE_REQUEST,
                    T.VersionedHostChatRegisterUserActionsRequest.enc({
                        tag: "V3",
                        value: { roomId: "room" },
                    }),
                ),
            ],
        ];
        for (const [name, encoded] of legs) {
            expect(`${name} ${encoded}`).toBe(`${name} ${snapshot.get(name)}`);
        }
    });

    it("creates a room from its source and reads the id the host made", async () => {
        const created = recordingClient();
        const room = created.client.chat.createRoom({
            roomIdSource: "support",
            name: "Room",
            icon: INLINE_ICON,
            config,
        });
        expect(created.sent).toEqual([snapshot.get("0.create_room.request")]);
        created.receive(snapshot.get("0.create_room.response")!);
        expect((await room)._unsafeUnwrap()).toEqual({ status: "Exists", roomId: "room" });
    });

    it("sends setRoomFooter at v2 and postMessage in the first SDK's shape", async () => {
        const footed = recordingClient();
        const footer = footed.client.chat.setRoomFooter({
            roomId: "room",
            footer: { tag: "TextInput" },
        });
        expect(footed.sent).toEqual([snapshot.get("6.set_room_footer.request")]);
        footed.receive(snapshot.get("6.set_room_footer.response")!);
        expect((await footer)._unsafeUnwrap()).toBeUndefined();

        const posted = recordingClient();
        const post = posted.client.chat.postMessage({
            roomId: "room",
            payload: { tag: "Text", value: { text: "hi" } },
        });
        expect(posted.sent).toEqual([snapshot.get("3.post_message.request_without_alt")]);
        posted.receive(snapshot.get("3.post_message.response")!);
        expect((await post)._unsafeUnwrap()).toEqual({ messageId: "m1" });
    });

    it("sends the v2 calls and reads the host's answers as the Rust snapshot pins them", async () => {
        const metadata = {
            name: "Room",
            description: "About",
            icon: { tag: "Set", value: INLINE_ICON } as const,
            placeholder: "No games yet",
        };
        const notRoomHost: CallErrorValue<T.VersionedHostChatSetRoomMetadataError> = {
            tag: "Domain",
            value: { tag: "V2", value: "NotRoomHost" },
        };
        const notOwner: CallErrorValue<T.VersionedHostChatUpdateFeedError> = {
            tag: "Domain",
            value: { tag: "V2", value: "NotOwner" },
        };

        const set = await answered(
            "8.set_room_metadata.request",
            "8.set_room_metadata.response",
            (client) => client.chat.setRoomMetadata({ roomId: "room", metadata }),
        );
        expect(set._unsafeUnwrap()).toBeUndefined();
        const refused = await answered(
            "8.set_room_metadata.request",
            "8.set_room_metadata.error",
            (client) => client.chat.setRoomMetadata({ roomId: "room", metadata }),
        );
        expect(refused._unsafeUnwrapErr()).toEqual(notRoomHost);

        const previewed = await answered(
            "9.set_room_preview.request",
            "9.set_room_preview.response",
            (client) => client.chat.setRoomPreview({ roomId: "room", preview }),
        );
        expect(previewed._unsafeUnwrap()).toBeUndefined();

        const deleted = await answered(
            "10.delete_room.request",
            "10.delete_room.response",
            (client) => client.chat.deleteRoom({ roomId: "room" }),
        );
        expect(deleted._unsafeUnwrap()).toBeUndefined();

        const update: T.ChatFeedUpdate = { tag: "New", value: message };
        const fed = await answered("11.update_feed.request", "11.update_feed.response", (client) =>
            client.chat.updateFeed({ roomId: "room", update }),
        );
        expect(fed._unsafeUnwrap()).toBeUndefined();
        const notFed = await answered("11.update_feed.request", "11.update_feed.error", (client) =>
            client.chat.updateFeed({ roomId: "room", update }),
        );
        expect(notFed._unsafeUnwrapErr()).toEqual(notOwner);

        const registered = await answered(
            "15.register_user_actions.request",
            "15.register_user_actions.response",
            (client) => client.chat.registerUserActions({ roomId: "room" }),
        );
        expect(registered._unsafeUnwrap()).toBeUndefined();
        const notRegistered = await answered(
            "15.register_user_actions.request",
            "15.register_user_actions.error",
            (client) => client.chat.registerUserActions({ roomId: "room" }),
        );
        expect(notRegistered._unsafeUnwrapErr()).toEqual({
            tag: "Domain",
            value: { tag: "V3", value: "NotRoomHost" },
        });
    });

    it("answers the host's queries with the frames the Rust snapshot pins", async () => {
        expect(
            await answering("12.messages_query.start", (client) =>
                client.chat.onMessagesQuery(() => ok({ messages: [message], next: "c0" })),
            ),
        ).toEqual([pinned("12.messages_query.receive")]);
        expect(
            await answering("12.messages_query.start", (client) =>
                client.chat.onMessagesQuery(() =>
                    err({
                        tag: "Domain",
                        value: { tag: "V2", value: "NotAvailable" },
                    }),
                ),
            ),
        ).toEqual([pinned("12.messages_query.error")]);

        expect(
            await answering("13.user_action.start", (client) =>
                client.chat.onUserAction(() => ok({ tag: "MessageCreated", value: message })),
            ),
        ).toEqual([pinned("13.user_action.receive")]);
        expect(
            await answering("13.user_action.accept", (client) =>
                client.chat.onUserAction(() => ok({ tag: "Acknowledged" })),
            ),
        ).toEqual([pinned("13.user_action.acknowledged")]);
        expect(
            await answering("13.user_action.pay", (client) =>
                client.chat.onUserAction(() =>
                    err({
                        tag: "Domain",
                        value: { tag: "V2", value: { tag: "Rejected", value: { reason: "no" } } },
                    }),
                ),
            ),
        ).toEqual([pinned("13.user_action.error")]);

        expect(
            await answering("14.reactions_query.start", (client) =>
                client.chat.onReactionsQuery(() =>
                    ok({
                        reactions: [
                            { participantId: "p1", emoji: "👍", timestamp: 1_700_000_000_000n },
                        ],
                    }),
                ),
            ),
        ).toEqual([pinned("14.reactions_query.receive")]);
    });

    it("decodes the setRoomFooter request and the first postMessage request", () => {
        const payload = (name: string): Uint8Array => {
            // The request id "p:1", then the trait, method and message type.
            return hexToBytes(snapshot.get(name)!).slice(4 + 3);
        };
        expect(
            T.VersionedHostChatSetRoomFooterRequest.dec(payload("6.set_room_footer.request")),
        ).toEqual({ tag: "V2", value: { roomId: "room", footer: { tag: "TextInput" } } });
        // The first SDK posted at V2 as well, with `alt` optional.
        expect(
            T.VersionedHostChatPostMessageRequest.dec(
                payload("3.post_message.request_without_alt"),
            ),
        ).toEqual({
            tag: "V2",
            value: {
                roomId: "room",
                payload: { tag: "Text", value: { text: "hi" } },
                alt: undefined,
            },
        });
    });
});
