const chat = truapi.chat;

function requireSuccess(result) {
  if (result.isErr()) throw new Error(JSON.stringify(result.error));
}

chat.actionSubscribe().subscribe({
  next(action) {
    const { payload, roomId } = action;
    if (payload.tag !== "MessagePosted" || payload.value.tag !== "Text") return;
    const text = payload.value.value.text.trim();
    if (!text.startsWith("!echo")) return;
    const body = text.slice(5).trim();
    chat
      .postMessage({
        roomId,
        payload: {
          tag: "Text",
          value: { text: body ? `Echo: ${body}` : "Usage: !echo <message>" },
        },
      })
      .then(requireSuccess);
  },
});
chat
  .createRoom({
    roomIdSource: "truapi-playground",
    name: "TrUAPI Playground",
    config: { productSource: false, reactionDetails: false },
  })
  .then(requireSuccess);
