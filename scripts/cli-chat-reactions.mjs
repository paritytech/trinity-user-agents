// Test Worker for the CLI page. The Playground leaves reaction details off
// because it also runs on hosts that do not support them.
import { getClientSync } from "@parity/truapi/sandbox";
import { err, ok } from "neverthrow";

const { chat } = getClientSync();
const rooms = new Map();
const unavailable = () => err({ tag: "Domain", value: { tag: "V2", value: "NotAvailable" } });

chat.onReactionsQuery(({ roomId, messageId }) => {
  const room = rooms.get(roomId);
  if (!room || room.message.messageId !== messageId) return unavailable();
  return ok({ reactions: [{ participantId: room.participant, emoji: "👍", timestamp: 2n }] });
});
chat.onMessagesQuery(({ roomId }) => {
  const room = rooms.get(roomId);
  if (!room?.productSource) return unavailable();
  return ok({ messages: [room.message], next: undefined });
});
chat.onUserAction(() => ok({ tag: "Acknowledged" }));

async function declare() {
  const subscription = chat.listSubscribe();
  let observer;
  await new Promise((resolve, reject) => {
    observer = subscription.subscribe({ next: resolve, error: reject });
  });
  observer.unsubscribe();
  for (const [name, productSource] of [["Stored", false], ["Kept", true]]) {
    const created = await chat.createRoom({
      name, roomIdSource: name.toLowerCase(), config: { productSource, reactionDetails: true },
    });
    if (created.isErr()) throw new Error(JSON.stringify(created.error));
    const { roomId } = created.value;
    const message = {
      messageId: "shared-id", origin: { participantId: "sender" }, timestamp: 1n,
      body: { tag: "Text", value: { text: `${name} message` } }, status: "Delivered",
      reactions: productSource ? [{ emoji: "👍", count: 1, reactedByUser: false, unseen: false }] : [],
      request: false,
    };
    rooms.set(roomId, { productSource, message, participant: `${name}-reader` });
    if (!productSource) {
      const posted = await chat.updateFeed({ roomId, update: { tag: "New", value: message } });
      if (posted.isErr()) throw new Error(JSON.stringify(posted.error));
      const reacted = await chat.updateFeed({
        roomId,
        update: {
          tag: "ReactionPlaced",
          value: { messageId: message.messageId, participantId: `${name}-reader`, emoji: "👍" },
        },
      });
      if (reacted.isErr()) throw new Error(JSON.stringify(reacted.error));
    }
  }
}

void declare();