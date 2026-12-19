// A relay for the Playground conversation room between two test devices,
// bound to this machine only. Each device's worker connects to
// `ws://127.0.0.1:<port>/<channel>`; the relay hands every text frame to the
// other sockets on the channel and keeps frames for a channel with nobody else
// on it until someone joins. It keeps nothing on disk.
//
//   bun playground/scripts/peer-relay.ts [port]
//
// Android reaches it through `adb reverse tcp:<port> tcp:<port>`; the iOS
// simulator reaches the machine's 127.0.0.1 directly.

import type { ServerWebSocket } from "bun";

const KEPT_FRAMES = 200;

type Socket = ServerWebSocket<{ channel: string }>;

function channelsForRelay() {
  const channels = new Map<string, Set<Socket>>();
  const waiting = new Map<string, string[]>();
  return {
    open(socket: Socket) {
      const { channel } = socket.data;
      const members = channels.get(channel) ?? new Set<Socket>();
      members.add(socket);
      channels.set(channel, members);
      console.log(`${channel}: ${members.size} connected`);
      if (members.size > 1) {
        for (const frame of waiting.get(channel) ?? []) socket.send(frame);
        waiting.delete(channel);
      }
    },
    message(socket: Socket, frame: unknown) {
      if (typeof frame !== "string") return;
      const { channel } = socket.data;
      const others = [...(channels.get(channel) ?? [])].filter(
        (member) => member !== socket,
      );
      if (others.length === 0) {
        const kept = [...(waiting.get(channel) ?? []), frame];
        waiting.set(channel, kept.slice(-KEPT_FRAMES));
        return;
      }
      for (const member of others) member.send(frame);
    },
    close(socket: Socket) {
      const { channel } = socket.data;
      channels.get(channel)?.delete(socket);
      console.log(`${channel}: ${channels.get(channel)?.size ?? 0} connected`);
    },
  };
}

export function startPeerRelay(port: number) {
  return Bun.serve<{ channel: string }>({
    hostname: "127.0.0.1",
    port,
    fetch(request, server) {
      const channel = new URL(request.url).pathname.slice(1) || "default";
      if (server.upgrade(request, { data: { channel } })) return undefined;
      return new Response("WebSocket only", { status: 426 });
    },
    websocket: channelsForRelay(),
  });
}

if (import.meta.main) {
  const relay = startPeerRelay(Number(process.argv[2] ?? 9977));
  console.log(`peer relay on ws://127.0.0.1:${relay.port}/<channel>`);
}
