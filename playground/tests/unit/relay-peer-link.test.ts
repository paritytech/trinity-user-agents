import { afterEach, describe, expect, test } from "bun:test";
import { relayPeerLink } from "../../worker/relay-peer-link";

/** A socket the test opens, fails or closes by hand. */
class ScriptedSocket {
  static made: ScriptedSocket[] = [];
  static readonly OPEN = 1;
  readyState = 0;
  sent: string[] = [];
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onmessage: ((frame: { data: unknown }) => void) | null = null;

  constructor(readonly url: string) {
    ScriptedSocket.made.push(this);
  }

  send(frame: string) {
    this.sent.push(frame);
  }

  open() {
    this.readyState = ScriptedSocket.OPEN;
    this.onopen?.();
  }

  /** What the container does when the user does not allow the address. */
  refuse() {
    this.onerror?.();
    this.onclose?.();
  }
}

const realSocket = globalThis.WebSocket;
const realTimeout = globalThis.setTimeout;
let scheduled: number[] = [];

function install() {
  ScriptedSocket.made = [];
  scheduled = [];
  globalThis.WebSocket = ScriptedSocket as unknown as typeof WebSocket;
  globalThis.setTimeout = ((_: () => void, delay: number) => {
    scheduled.push(delay);
    return 0;
  }) as unknown as typeof setTimeout;
}

afterEach(() => {
  globalThis.WebSocket = realSocket;
  globalThis.setTimeout = realTimeout;
});

describe("relayPeerLink", () => {
  test("a refused socket is not opened again until the next send", async () => {
    install();
    const link = relayPeerLink("ws://127.0.0.1:9977/qa");
    link.onEvent(() => {});
    ScriptedSocket.made[0]!.refuse();
    await Promise.resolve();

    expect(scheduled).toEqual([]);
    const sending = link.send({
      kind: "status",
      messageId: "a1",
      status: "Read",
    });
    ScriptedSocket.made[1]!.refuse();
    await expect(sending).rejects.toThrow("not reachable");
    expect(ScriptedSocket.made).toHaveLength(2);
  });

  test("an open socket that closes reconnects, and events cross as JSON", async () => {
    install();
    const link = relayPeerLink("ws://127.0.0.1:9977/qa");
    const heard: unknown[] = [];
    link.onEvent((event) => heard.push(event));
    const socket = ScriptedSocket.made[0]!;
    socket.open();
    await link.send({ kind: "status", messageId: "a1", status: "Read" });
    socket.onmessage?.({
      data: '{"kind":"status","messageId":"b1","status":"Delivered"}',
    });
    socket.onclose?.();

    expect([socket.sent, heard, scheduled]).toEqual([
      ['{"kind":"status","messageId":"a1","status":"Read"}'],
      [{ kind: "status", messageId: "b1", status: "Delivered" }],
      [3_000],
    ]);
  });
});
