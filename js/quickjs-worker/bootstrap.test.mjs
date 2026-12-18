import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { setImmediate as turn } from "node:timers/promises";
import vm from "node:vm";
import {
  decodeWireMessage,
  encodeWireMessage,
  MESSAGE_TYPE_RECEIVE,
  MESSAGE_TYPE_RESPONSE,
  scale,
} from "@parity/truapi";
import * as wire from "@parity/truapi/wire-table";
import * as types from "../packages/truapi/dist/generated/types.js";

const bootstrap = readFileSync(
  new URL(
    "../../rust/crates/truapi/src/generated/quickjs_bootstrap.js",
    import.meta.url,
  ),
  "utf8",
);
const echo = readFileSync(
  new URL("../../playground/public/worker/quickjs-echo.js", import.meta.url),
  "utf8",
);

function start() {
  const frames = [];
  const deadlines = new Map();
  const context = vm.createContext();
  const evaluate = (code) => vm.runInContext(code, context);
  evaluate("delete globalThis.console");
  const globals = () =>
    [...evaluate("Object.getOwnPropertyNames(globalThis)")].sort();
  const initial = globals();
  const GuestBytes = evaluate("Uint8Array");
  let receive, expired, closed;
  context.__truapiConnect = (...hooks) => {
    [receive, expired, closed] = hooks;
    return {
      send(bytes) {
        const decoded = decodeWireMessage(Uint8Array.from(bytes));
        assert.ok(decoded.isOk());
        frames.push(decoded.value);
      },
      setTimer(id, ms) {
        deadlines.set(id, ms);
      },
      clearTimer(id) {
        deadlines.delete(id);
      },
    };
  };
  const ready = evaluate(bootstrap);
  assert.ok(ready instanceof evaluate("Promise"));
  assert.deepEqual(globals(), initial);

  function findFrame(ids) {
    const frame = frames.find(
      ({ payload }) =>
        payload.traitId === ids.trait && payload.methodId === ids.method,
    );
    assert.ok(
      frame,
      `missing frame for trait ${ids.trait} method ${ids.method}`,
    );
    return frame;
  }

  function deliver(requestId, ids, messageType, value) {
    const frame = encodeWireMessage({
      requestId,
      payload: { traitId: ids.trait, methodId: ids.method, messageType, value },
    });
    assert.ok(frame.isOk());
    receive(new GuestBytes(frame.value));
  }

  async function handshake(result = { success: true, value: { tag: "V1" } }) {
    await turn();
    assert.equal(frames.length, 1);
    const hello = findFrame(wire.SYSTEM_HANDSHAKE);
    const codec = scale.Result(
      types.VersionedHostHandshakeResponse,
      scale.CallError(types.VersionedHostHandshakeError),
    );
    deliver(
      hello.requestId,
      wire.SYSTEM_HANDSHAKE,
      MESSAGE_TYPE_RESPONSE,
      codec.enc(result),
    );
    assert.equal(await ready, undefined);
    assert.deepEqual(globals(), [...initial, "truapi"].sort());
    assert.equal(deadlines.size, 0);
  }
  return {
    evaluate,
    findFrame,
    frames,
    deadlines,
    deliver,
    ready,
    handshake,
    expired,
    closed,
  };
}

test("the bootstrap handshakes before any product code runs and exposes only truapi", async () => {
  const worker = start();
  await worker.handshake();
  assert.equal(worker.evaluate("typeof truapi.chat.createRoom"), "function");
});

test("a rejected handshake prevents the product from receiving a client", async () => {
  const worker = start();
  await assert.rejects(
    worker.handshake({ success: false, value: { tag: "Denied" } }),
    /handshake failed: Denied/,
  );
  assert.equal(worker.evaluate("typeof truapi"), "undefined");
});

test("the echo worker replies to the originating room with its Unicode text", async () => {
  const worker = start();
  await worker.handshake();
  worker.evaluate(echo);
  await turn();
  const subscribe = worker.findFrame(wire.CHAT_ACTION_SUBSCRIBE);
  const room = worker.findFrame(wire.CHAT_CREATE_ROOM);
  assert.deepEqual(
    types.VersionedHostChatCreateRoomRequest.dec(room.payload.value).value,
    {
      roomIdSource: "truapi-playground",
      name: "TrUAPI Playground",
      icon: undefined,
      config: { productSource: false, reactionDetails: false },
    },
  );

  worker.deliver(
    subscribe.requestId,
    wire.CHAT_ACTION_SUBSCRIBE,
    MESSAGE_TYPE_RECEIVE,
    types.VersionedHostChatActionSubscribeItem.enc({
      tag: "V1",
      value: {
        roomId: "café",
        peer: "alice",
        payload: {
          tag: "MessagePosted",
          value: { tag: "Text", value: { text: "!echo 日本語 🌱" } },
        },
      },
    }),
  );
  await turn();
  const post = worker.findFrame(wire.CHAT_POST_MESSAGE);
  assert.deepEqual(
    types.VersionedHostChatPostMessageRequest.dec(post.payload.value).value,
    {
      roomId: "café",
      payload: { tag: "Text", value: { text: "Echo: 日本語 🌱" } },
      alt: undefined,
    },
  );
});

test("a host failure rejects a pending call and releases its private deadline", async () => {
  const worker = start();
  await worker.handshake();
  const call = worker.evaluate("Promise.resolve(truapi.account.getUserId())");
  await turn();
  assert.ok(worker.deadlines.size > 0);
  worker.closed("worker transport closed");
  await assert.rejects(call, /worker transport closed/);
  assert.equal(worker.deadlines.size, 0);
});

test("the SDK times out startup if the host never replies", async () => {
  const worker = start();
  await turn();
  const [[id, milliseconds]] = worker.deadlines;
  assert.equal(milliseconds, 10_000);
  worker.expired(id);
  await assert.rejects(worker.ready, /handshake timed out/);
  const before = worker.frames.length;
  worker.expired(id);
  assert.equal(worker.frames.length, before);
});
