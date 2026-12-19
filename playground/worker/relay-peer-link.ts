import type { PeerEvent, PeerLink } from "./user-actions-room";

const RECONNECT_DELAY_MS = 3_000;

/**
 * A `PeerLink` through the relay `playground/scripts/peer-relay.ts` runs on
 * the developer's machine, for a conversation between two test devices that
 * reaches no public service. Each event is one JSON text frame; the relay
 * hands it to the other device on the same channel of its URL.
 */
export function relayPeerLink(url: string): PeerLink & { close(): void } {
  const handlers: ((event: PeerEvent) => void)[] = [];
  let socket: Promise<WebSocket> | undefined;
  let closed = false;

  // Reconnects only after an open socket closes. A socket that never opens,
  // for example because the user did not allow the relay's address, waits for
  // the next send, so a refusal is not asked again in a loop.
  const connect = (): Promise<WebSocket> => {
    if (closed) return Promise.reject(new Error("the peer link closed"));
    socket ??= new Promise<WebSocket>((resolve, reject) => {
      const ws = new WebSocket(url);
      let opened = false;
      ws.onopen = () => {
        opened = true;
        resolve(ws);
      };
      ws.onerror = () =>
        reject(new Error(`the relay at ${url} is not reachable`));
      ws.onclose = () => {
        socket = undefined;
        reject(new Error(`the relay at ${url} closed`));
        if (opened && !closed) {
          setTimeout(() => void connect().catch(() => {}), RECONNECT_DELAY_MS);
        }
      };
      ws.onmessage = (frame) => {
        const event =
          typeof frame.data === "string"
            ? parsePeerEvent(frame.data)
            : undefined;
        if (event) for (const handler of handlers) handler(event);
      };
    });
    return socket;
  };

  return {
    close() {
      closed = true;
      handlers.length = 0;
      void socket?.then(
        (ws) => ws.close(),
        () => {},
      );
    },
    async send(event) {
      const ws = await connect();
      if (ws.readyState !== WebSocket.OPEN) {
        throw new Error(`the relay at ${url} closed`);
      }
      ws.send(JSON.stringify(event));
    },
    onEvent(handler) {
      handlers.push(handler);
      void connect().catch((error: unknown) =>
        console.error("conversation room: relay not reachable", error),
      );
    },
  };
}

/** The event in one relay frame, or nothing for a frame of another shape. */
export function parsePeerEvent(frame: string): PeerEvent | undefined {
  let value: unknown;
  try {
    value = JSON.parse(frame);
  } catch {
    return undefined;
  }
  if (typeof value !== "object" || value === null) return undefined;
  const event = value as Record<string, unknown>;
  if (typeof event.messageId !== "string") return undefined;
  const { messageId } = event;
  switch (event.kind) {
    case "message":
      if (typeof event.text !== "string" || typeof event.at !== "number") {
        return undefined;
      }
      return {
        kind: "message",
        messageId,
        text: event.text,
        ...(typeof event.replyTo === "string"
          ? { replyTo: event.replyTo }
          : {}),
        at: event.at,
      };
    case "edit":
      return typeof event.text === "string" && typeof event.at === "number"
        ? { kind: "edit", messageId, text: event.text, at: event.at }
        : undefined;
    case "reaction":
      return typeof event.emoji === "string" &&
        typeof event.placed === "boolean"
        ? {
            kind: "reaction",
            messageId,
            emoji: event.emoji,
            placed: event.placed,
          }
        : undefined;
    case "status":
      return event.status === "Delivered" || event.status === "Read"
        ? { kind: "status", messageId, status: event.status }
        : undefined;
    case "delete":
      return { kind: "delete", messageId };
    default:
      return undefined;
  }
}

/**
 * The relay URL of a conversation whose messages `store` keeps. A room the
 * product keeps talks on a channel of its own, so its events never reach a
 * room the host stores, and the other way round.
 */
export function peerChannel(url: string, store: "host" | "product"): string {
  if (store === "host") return url;
  const channel = new URL(url);
  channel.pathname = `${channel.pathname.replace(/\/$/, "")}/product`;
  return channel.toString();
}
