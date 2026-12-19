import { getClientSync } from "@parity/truapi/sandbox";
import { bytesToHex, hexToBytes } from "@parity/truapi/scale";
import type {
  CallErrorValue,
  ChatMessage,
  ChatRoomConfig,
  HostChatActionSubscribeItem,
  HostChatListSubscribeItem,
  HostRendererActionSubscribeItem,
  ImageSource,
  ObservableLike,
  ProductRendererRenderRequest,
  RendererNode,
  VersionedProductRendererRenderError,
} from "@parity/truapi";
import { filter, firstValueFrom, from, timeout } from "rxjs";
import {
  CHAT_DIAGNOSIS_COPY_ACTION,
  CHAT_DIAGNOSIS_REFRESH_ACTION,
  ChatDiagnosis,
  type WorkerDiagnosisMethod,
} from "./diagnosis";
import { HOST_STORE_FOOTER_TYPE, HostStoreTest } from "./host-store-test";
import { servePocket } from "./pocket";
import { ProductKeptRoom } from "./product-kept-room";
import { peerChannel, relayPeerLink } from "./relay-peer-link";
import { UserActionsRoom } from "./user-actions-room";

// Set by the worker bundle build to the commit it was built from.
declare const __PLAYGROUND_REVISION__: string | undefined;
// Set by a development worker build to the relay its conversation room uses.
declare const __PLAYGROUND_PEER_RELAY__: string | undefined;
// Set by a development worker build to who keeps the messages of its
// conversation room: `product` for the worker, anything else for the host.
declare const __PLAYGROUND_PEER_STORE__: string | undefined;
const PEER_RELAY_URL =
  typeof __PLAYGROUND_PEER_RELAY__ === "string"
    ? __PLAYGROUND_PEER_RELAY__
    : "";
const PEER_STORE =
  typeof __PLAYGROUND_PEER_STORE__ === "string" &&
  __PLAYGROUND_PEER_STORE__ === "product"
    ? "product"
    : "host";

const ROOM_ID_SOURCE = "truapi-playground";
const ROOM_NAME = "TrUAPI Playground";
const DIAGNOSIS_COMMAND = "!diagnose";
const ECHO_COMMAND = "!echo";
const RENDER_MESSAGE_TYPE = "truapi-chat-diagnosis";
const BOT_ID = "truapi-diagnosis-bot";
// The host stores the messages of these rooms.
const HOST_STORED_ROOM: ChatRoomConfig = {
  productSource: false,
  reactionDetails: false,
};
// A one-pixel PNG: a room icon can be the bytes of an inline image.
const DIAGNOSIS_ROOM_ICON: ImageSource = {
  tag: "Inline",
  value:
    "0x89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c020000000b4944415478da6364600000000600023081d02f0000000049454e44ae426082",
};
const runId = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
const diagnosticRoomSource = `${ROOM_ID_SOURCE}-diagnosis-${runId}`;
const renderPayload = bytesToHex(
  new TextEncoder().encode(JSON.stringify({ version: 1, runId })),
);

const client = getClientSync();
if (!client) {
  throw new Error("TrUAPI Playground Chat worker requires a host connection");
}
const chat = client.chat;
const renderer = client.renderer;
// Pocket can start the development worker before Chat permits writes. Even an
// empty first room list means Chat is bound. Later lists must not restart it.
const openPlaygroundRoom = () => ensureRoom(ROOM_ID_SOURCE, ROOM_NAME);
const playgroundRoom = PEER_RELAY_URL
  ? firstValueFrom(from(chat.listSubscribe())).then(openPlaygroundRoom)
  : openPlaygroundRoom();
let customMessageId: string | undefined;
let finalReportPosted = false;
type RenderInstance = {
  messageId: string;
  send: (node: RendererNode) => void;
  interrupt: (
    reason?: CallErrorValue<VersionedProductRendererRenderError>,
  ) => void;
  disposed: boolean;
};
const activeRenderInstances = new Set<RenderInstance>();
const pendingRenderInstances = new Set<RenderInstance>();
// Writes only when a tester sends its command from the Playground room.
const hostStoreTest = new HostStoreTest({
  chat,
  storage: client.localStorage,
  revision:
    typeof __PLAYGROUND_REVISION__ === "string"
      ? __PLAYGROUND_REVISION__
      : "unknown",
});

const diagnosis = new ChatDiagnosis(() => {
  if (diagnosis.isComplete()) {
    // Keep the E2E renderer transition deterministic: native Chat first sees
    // the in-progress tree, then one complete replacement after every method
    // has settled. The short delay also lets the harness observe both native
    // updates independently.
    setTimeout(renderActiveMessages, 1_000);
  }
  void publishFinalReportIfComplete().catch((error: unknown) =>
    console.error("Unable to post the final Chat report", error),
  );
});

renderer.onRender(handleRenderRequest);

servePocket(client.pocket);

chat.actionSubscribe().subscribe({
  next(action) {
    void handleAction(action).catch((error: unknown) => {
      diagnosis.fail("Chat/action_subscribe", error);
    });
  },
  error(error) {
    diagnosis.fail("Chat/action_subscribe", error);
  },
});

renderer.actionSubscribe().subscribe({
  next(action) {
    void handleRendererAction(action).catch((error: unknown) => {
      diagnosis.fail("Renderer/action_subscribe", error);
    });
  },
  error(error) {
    diagnosis.fail("Renderer/action_subscribe", error);
  },
});
// Only a human press produces a renderer action, so the row passes on the
// open subscription; an action that does arrive replaces this detail.
diagnosis.pass(
  "Renderer/action_subscribe",
  "renderer action stream is open; a press inside the rendered tree is delivered on it",
);

async function handleRendererAction(
  action: HostRendererActionSubscribeItem,
): Promise<void> {
  if (action.context.tag !== "ChatMessage") return;
  if (action.context.value.messageId !== customMessageId) return;
  diagnosis.pass(
    "Renderer/action_subscribe",
    "received a renderer action for the diagnosis message",
  );
  if (action.actionId === CHAT_DIAGNOSIS_REFRESH_ACTION) renderActiveMessages();
  else if (action.actionId === CHAT_DIAGNOSIS_COPY_ACTION)
    await copyDiagnosisReport();
}

const startup = runStartupDiagnosis().catch((error: unknown) => {
  diagnosis.failPending(error);
  console.error(
    "TrUAPI Playground Chat diagnosis failed",
    error instanceof Error ? error.message : String(error),
  );
});

// Keep Pocket responsive while Chat is unbound. The diagnosis counts its
// own room declarations, so the conversation starts only after it finishes.
if (PEER_RELAY_URL) {
  void startup
    .then(startConversation)
    .catch((error: unknown) =>
      console.error("conversation room failed", error),
    );
} else {
  await startup;
}

async function startConversation(): Promise<void> {
  await playgroundRoom;
  if (PEER_STORE === "product") {
    const conversation = new ProductKeptRoom({
      chat,
      peer: relayPeerLink(peerChannel(PEER_RELAY_URL, "product")),
      storage: client.localStorage,
    });
    if ((await conversation.start()) === "unsupported") {
      console.warn(
        "product conversation room: the host does not show rooms whose product keeps their messages",
      );
    }
    return;
  }
  const conversation = new UserActionsRoom({
    chat,
    peer: relayPeerLink(PEER_RELAY_URL),
    storage: client.localStorage,
  });
  if (!(await conversation.start())) {
    console.warn(
      "conversation room: the host sends no user actions, so it stays one-sided",
    );
  }
}

async function runStartupDiagnosis(): Promise<void> {
  await playgroundRoom;

  const first = await chat.createRoom({
    roomIdSource: diagnosticRoomSource,
    name: `TrUAPI Diagnosis ${runId}`,
    config: HOST_STORED_ROOM,
  });
  if (first.isErr()) {
    throw new Error(`createRoom failed: ${JSON.stringify(first.error)}`);
  }
  if (first.value.status !== "New") {
    throw new Error(
      `first createRoom returned ${first.value.status}, expected New`,
    );
  }

  const diagnosticRoomId = first.value.roomId;

  const second = await chat.createRoom({
    roomIdSource: diagnosticRoomSource,
    name: `TrUAPI Diagnosis ${runId}`,
    config: HOST_STORED_ROOM,
  });
  if (second.isErr()) {
    throw new Error(
      `second createRoom failed: ${JSON.stringify(second.error)}`,
    );
  }
  if (second.value.status !== "Exists") {
    throw new Error(
      `second createRoom returned ${second.value.status}, expected Exists`,
    );
  }
  if (second.value.roomId !== diagnosticRoomId) {
    throw new Error(
      `second createRoom returned the room ${second.value.roomId}, expected ${diagnosticRoomId}`,
    );
  }
  diagnosis.pass(
    "Chat/create_room",
    "created once, then returned Exists with the same room id",
  );

  await waitForRoom(chat.listSubscribe(), diagnosticRoomId);
  diagnosis.pass("Chat/list_subscribe", "observed the newly created room");

  // The diagnosis asks the user to type a command, so its room keeps the input.
  const footer = await chat.setRoomFooter({
    roomId: diagnosticRoomId,
    footer: { tag: "TextInput" },
  });
  if (footer.isErr()) {
    throw new Error(`setRoomFooter failed: ${JSON.stringify(footer.error)}`);
  }
  diagnosis.pass("Chat/set_room_footer", "kept the text input");

  const textMessageId = await postMessage({
    tag: "Text",
    value: {
      text: `Chat diagnosis ${runId} started. Send "${DIAGNOSIS_COMMAND}" to test actions.`,
    },
  });
  customMessageId = await postMessage({
    tag: "Custom",
    value: {
      messageType: RENDER_MESSAGE_TYPE,
      payload: renderPayload,
    },
  });
  activatePendingRenderInstances();
  if (!textMessageId || !customMessageId || textMessageId === customMessageId) {
    throw new Error("postMessage did not return distinct message identifiers");
  }
  diagnosis.pass("Chat/post_message", "posted text and custom messages");

  await runBotRegistrationProbe();
  await runRoomDeclarationProbe();
}

/**
 * Makes the Chat Extension v2 calls on a separate room. The diagnosis room
 * keeps its messages, and a host without these calls shows only these rows red.
 * After the first failure, the calls that did not run fail with it.
 */
async function runRoomDeclarationProbe(): Promise<void> {
  // The calls of the probe, in the order it makes them.
  const methods: readonly WorkerDiagnosisMethod[] = [
    "Chat/set_room_metadata",
    "Chat/set_room_preview",
    "Chat/update_feed",
    "Chat/delete_room",
    "Chat/register_user_actions",
  ];
  const message: ChatMessage = {
    messageId: "diagnosis",
    origin: { participantId: "product" },
    timestamp: BigInt(Date.now()),
    body: { tag: "Text", value: { text: "Chat Extension v2 diagnosis" } },
    status: "Sent",
    reactions: [],
    request: false,
  };
  let step = 0;
  const done = (details: string): void => {
    diagnosis.pass(methods[step], details);
    step += 1;
  };
  // Set while the room exists, so a failed run can remove it.
  let roomId: string | undefined;
  try {
    // The default configuration, which every host keeps, so a host that
    // refuses other configurations still runs the calls of the probe.
    roomId = await ensureRoom(
      `${diagnosticRoomSource}-v2`,
      `TrUAPI Diagnosis v2 ${runId}`,
    );

    const metadata = await chat.setRoomMetadata({
      roomId,
      metadata: {
        name: `TrUAPI Diagnosis v2 ${runId}`,
        description: "Chat Extension v2",
        icon: { tag: "Set", value: DIAGNOSIS_ROOM_ICON },
        placeholder: "The diagnosis writes here",
      },
    });
    if (metadata.isErr()) {
      throw new Error(
        `setRoomMetadata failed: ${JSON.stringify(metadata.error)}`,
      );
    }
    done(
      "replaced the name, the description, the icon and the empty-room text",
    );

    const preview = await chat.setRoomPreview({
      roomId,
      preview: {
        timestamp: message.timestamp,
        badge: { tag: "UnreadCount", value: { count: 1 } },
        lastMessage: {
          messageId: message.messageId,
          origin: message.origin,
          timestamp: message.timestamp,
          body: message.body,
          status: message.status,
          request: message.request,
        },
        unseenReactions: 0,
        pinned: true,
        activity: { text: "Diagnosis running", ongoing: true },
      },
    });
    if (preview.isErr()) {
      throw new Error(
        `setRoomPreview failed: ${JSON.stringify(preview.error)}`,
      );
    }
    done("replaced the chat list preview, pinned, with an activity line");

    const feed = await chat.updateFeed({
      roomId,
      update: { tag: "New", value: message },
    });
    if (feed.isErr()) {
      throw new Error(`updateFeed failed: ${JSON.stringify(feed.error)}`);
    }
    const custom = await chat.updateFeed({
      roomId,
      update: {
        tag: "New",
        value: {
          ...message,
          messageId: "diagnosis-custom",
          body: {
            tag: "Custom",
            value: {
              message: { messageType: "truapi-diagnosis-v2", payload: "0x01" },
              alt: "Chat Extension v2 custom message",
            },
          },
        },
      },
    });
    if (custom.isErr()) {
      throw new Error(
        `updateFeed of a custom body failed: ${JSON.stringify(custom.error)}`,
      );
    }
    const removable = await chat.updateFeed({
      roomId,
      update: {
        tag: "New",
        value: { ...message, messageId: "diagnosis-deleted" },
      },
    });
    if (removable.isErr()) {
      throw new Error(
        `updateFeed of a message to delete failed: ${JSON.stringify(removable.error)}`,
      );
    }
    const removed = await chat.updateFeed({
      roomId,
      update: { tag: "Deleted", value: { messageId: "diagnosis-deleted" } },
    });
    if (removed.isErr()) {
      throw new Error(
        `updateFeed of a deletion failed: ${JSON.stringify(removed.error)}`,
      );
    }
    done(
      "stored a text and a custom message of the product, and deleted a third message",
    );

    const deleted = await chat.deleteRoom({ roomId });
    if (deleted.isErr()) {
      throw new Error(`deleteRoom failed: ${JSON.stringify(deleted.error)}`);
    }
    done("deleted the room");
    const deletedRoomId = roomId;
    roomId = undefined;

    // Registering a room that is gone changes no route, so the probe can
    // call it on any host.
    const registered = await chat.registerUserActions({
      roomId: deletedRoomId,
    });
    if (registered.isOk()) {
      throw new Error("registerUserActions registered a deleted room");
    }
    const refusal = registered.error;
    if (refusal.tag === "Unsupported") {
      done("the host sends no user actions, so products keep MessagePosted");
    } else if (
      refusal.tag === "Domain" &&
      refusal.value.value === "UnknownRoom"
    ) {
      done("refused the deleted room as UnknownRoom");
    } else {
      throw new Error(`registerUserActions failed: ${JSON.stringify(refusal)}`);
    }
  } catch (error) {
    for (const id of methods.slice(step)) {
      diagnosis.fail(id, error);
    }
  } finally {
    // On a host that serves `deleteRoom`, a failed run removes its room, so no
    // diagnosis room stays in the chat list.
    if (roomId) await chat.deleteRoom({ roomId });
  }
}

/**
 * Isolated so a host without bot support reports only this row red. The id is
 * stable: there is no unregister call, so a per-run id leaks a bot per boot.
 */
async function runBotRegistrationProbe(): Promise<void> {
  const bot = { botId: BOT_ID, name: "TrUAPI Diagnosis Bot", icon: "" };
  try {
    const first = await chat.registerBot(bot);
    if (first.isErr()) {
      throw new Error(`registerBot failed: ${JSON.stringify(first.error)}`);
    }

    const second = await chat.registerBot(bot);
    if (second.isErr()) {
      throw new Error(
        `second registerBot failed: ${JSON.stringify(second.error)}`,
      );
    }
    if (second.value.status !== "Exists") {
      throw new Error(
        `second registerBot returned ${second.value.status}, expected Exists`,
      );
    }
    diagnosis.pass(
      "Chat/register_bot",
      `first registration ${first.value.status}, repeat returned Exists`,
    );
  } catch (error) {
    diagnosis.fail("Chat/register_bot", error);
  }
}

async function ensureRoom(roomIdSource: string, name: string): Promise<string> {
  const result = await chat.createRoom({
    roomIdSource,
    name,
    config: HOST_STORED_ROOM,
  });
  if (result.isErr()) {
    throw new Error(
      `Unable to create the room ${roomIdSource}: ${JSON.stringify(result.error)}`,
    );
  }
  return result.value.roomId;
}

function handleRenderRequest(
  request: ProductRendererRenderRequest,
  send: (node: RendererNode) => void,
  interrupt: (
    reason?: CallErrorValue<VersionedProductRendererRenderError>,
  ) => void,
): () => void {
  // The host keeps the footer card, so it asks for it again after a worker
  // restart; the card needs nothing from this process.
  if (request.context.tag === "ChatRoomFooter") {
    const { roomId, messageType } = request.context.value;
    if (messageType !== HOST_STORE_FOOTER_TYPE) {
      throw new Error(`unsupported footer type: ${messageType}`);
    }
    send(hostStoreTest.renderFooter(roomId));
    return () => {};
  }
  if (request.context.tag !== "ChatMessage") {
    throw new Error(`unsupported renderer context: ${request.context.tag}`);
  }
  const { messageId, messageType } = request.context.value;
  if (messageType !== RENDER_MESSAGE_TYPE) {
    throw new Error(`unsupported message type: ${messageType}`);
  }
  const payload = JSON.parse(
    new TextDecoder().decode(hexToBytes(request.payload)),
  ) as {
    version?: number;
    runId?: string;
  };

  // Native Chat can restore custom messages from an earlier worker run before
  // it asks the current run to render its own message. Decline those instances
  // without turning the current diagnosis red.
  if (payload.runId !== runId) {
    throw new Error("custom message belongs to an earlier worker run");
  }
  if (payload.version !== 1) {
    throw new Error("render request did not preserve the custom payload");
  }

  const instance: RenderInstance = {
    messageId,
    send,
    interrupt,
    disposed: false,
  };
  if (customMessageId) activateRenderInstance(instance);
  else pendingRenderInstances.add(instance);
  return () => {
    instance.disposed = true;
    pendingRenderInstances.delete(instance);
    activeRenderInstances.delete(instance);
  };
}

function activatePendingRenderInstances(): void {
  for (const instance of pendingRenderInstances) {
    pendingRenderInstances.delete(instance);
    activateRenderInstance(instance);
  }
}

function activateRenderInstance(instance: RenderInstance): void {
  if (instance.disposed) return;
  if (instance.messageId !== customMessageId) {
    instance.interrupt({
      tag: "HostFailure",
      value: {
        reason: `render request message ${instance.messageId} did not match ${customMessageId}`,
      },
    });
    return;
  }
  activeRenderInstances.add(instance);
  instance.send(diagnosis.rendererNode());
  diagnosis.pass(
    "Renderer/render",
    "served initial and replacement trees on a host-initiated render stream",
  );
}

function renderActiveMessages(): void {
  const node = diagnosis.rendererNode();
  for (const instance of activeRenderInstances) {
    instance.send(node);
  }
}

async function handleAction(
  action: HostChatActionSubscribeItem,
): Promise<void> {
  if (action.payload.tag !== "MessagePosted") return;
  if (action.payload.value.tag !== "Text") return;

  const text = action.payload.value.value.text.trim();
  if (text === DIAGNOSIS_COMMAND) {
    if (action.roomId !== (await playgroundRoom)) {
      throw new Error(`diagnosis command was delivered for ${action.roomId}`);
    }
    diagnosis.pass(
      "Chat/action_subscribe",
      "received MessagePosted with the originating room",
    );
    return;
  }
  if (HostStoreTest.isCommand(text)) {
    // Commands from any other room are ignored, so the test rooms stay empty.
    if (action.roomId !== (await playgroundRoom)) return;
    const reply = await hostStoreTest.handle(text);
    const posted = await chat.postMessage({
      roomId: action.roomId,
      payload: { tag: "Text", value: { text: reply } },
    });
    if (posted.isErr()) {
      console.error(
        "Unable to post the host store test reply",
        JSON.stringify(posted.error),
      );
    }
    return;
  }
  if (!text.startsWith(ECHO_COMMAND)) return;

  const body = text.slice(ECHO_COMMAND.length).trim();
  const result = await chat.postMessage({
    roomId: action.roomId,
    payload: {
      tag: "Text",
      value: {
        text: body ? `Echo: ${body}` : `Usage: ${ECHO_COMMAND} <message>`,
      },
    },
  });
  if (result.isErr()) {
    throw new Error(
      `Unable to post the echo reply: ${JSON.stringify(result.error)}`,
    );
  }
}

async function copyDiagnosisReport(): Promise<void> {
  try {
    if (!globalThis.navigator?.clipboard?.writeText) {
      throw new Error("Clipboard API is unavailable");
    }
    await globalThis.navigator.clipboard.writeText(diagnosis.markdown());
    diagnosis.copied();
  } catch {
    // A standard native Chat text message already exposes the host's Copy menu,
    // so keep that as a reliable fallback when the worker has no clipboard.
    diagnosis.copyUnavailable();
    await postMessage({
      tag: "Text",
      value: { text: diagnosis.markdown() },
    });
  }
}

async function publishFinalReportIfComplete(): Promise<void> {
  if (!diagnosis.isComplete() || finalReportPosted) return;
  finalReportPosted = true;
  const result = await chat.postMessage({
    roomId: await playgroundRoom,
    payload: { tag: "Text", value: { text: diagnosis.markdown() } },
  });
  if (result.isErr()) {
    diagnosis.fail(
      "Chat/post_message",
      `Unable to post the final report: ${JSON.stringify(result.error)}`,
    );
  }
}

async function postMessage(
  payload: Parameters<typeof chat.postMessage>[0]["payload"],
): Promise<string> {
  const result = await chat.postMessage({
    roomId: await playgroundRoom,
    payload,
  });
  if (result.isErr()) {
    throw new Error(
      `Unable to post a Playground Chat message: ${JSON.stringify(result.error)}`,
    );
  }
  return result.value.messageId;
}

async function waitForRoom(
  observable: ObservableLike<HostChatListSubscribeItem>,
  roomId: string,
): Promise<void> {
  await firstValueFrom(
    from(observable).pipe(
      filter((item) =>
        item.rooms.some((candidate) => candidate.roomId === roomId),
      ),
      timeout({ first: 10_000 }),
    ),
  );
}
