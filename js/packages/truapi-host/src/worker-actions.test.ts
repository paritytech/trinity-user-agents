import { describe, expect, it } from "bun:test";
import type {
  HostChatActionSubscribeItem,
  HostRendererActionSubscribeItem,
} from "@parity/truapi";

import {
  CHAT_ACTION_ENTRY_POINT,
  RENDERER_ACTION_ENTRY_POINT,
  handlePublishAction,
  type ActionEntryPoint,
} from "./worker-actions.js";
import type { WorkerProductRuntime } from "./wasm-module.js";
import type { WorkerToMain } from "./worker-protocol.js";

function fakeCore(log: unknown[]): WorkerProductRuntime {
  return {
    receiveFrame: async () => {},
    dispose: () => {},
    uniffiDestroy: () => {},
    publishChatAction: (action) => log.push({ chat: action }),
    publishRendererAction: (item) => log.push({ renderer: item }),
    render: () => ({ cancel: () => {}, uniffiDestroy: () => {} }),
  };
}

const chatAction: HostChatActionSubscribeItem = {
  roomId: "room",
  peer: "alice",
  payload: {
    tag: "ActionTriggered",
    value: { messageId: "message", actionId: "confirm" },
  },
};
const rendererAction: HostRendererActionSubscribeItem = {
  context: { tag: "PocketCard", value: { cardId: "card" } },
  actionId: "confirm",
  payload: "0x",
};

function checkEntryPoint<Item>(
  entryPoint: ActionEntryPoint<Item>,
  item: Item,
  logged: unknown,
  deny: (core: WorkerProductRuntime) => void,
) {
  const responseKind = `${entryPoint.name}Response`;
  describe(entryPoint.name, () => {
    it("answers for an unknown core instead of throwing", () => {
      const messages: WorkerToMain[] = [];

      handlePublishAction(
        entryPoint,
        undefined,
        (msg) => messages.push(msg),
        4,
        9,
        item,
      );

      expect(messages).toEqual([
        {
          kind: responseKind,
          requestId: 9,
          ok: false,
          error: `${entryPoint.name} received for unknown core 4`,
        },
      ] as WorkerToMain[]);
    });

    it("reports a core that refuses the action rather than dropping it", () => {
      const messages: WorkerToMain[] = [];
      const core = fakeCore([]);
      deny(core);

      handlePublishAction(
        entryPoint,
        core,
        (msg) => messages.push(msg),
        1,
        3,
        item,
      );

      expect(messages).toEqual([
        { kind: responseKind, requestId: 3, ok: false, error: "Denied" },
      ] as WorkerToMain[]);
    });

    it("hands an accepted action to its own core method", () => {
      const messages: WorkerToMain[] = [];
      const log: unknown[] = [];

      handlePublishAction(
        entryPoint,
        fakeCore(log),
        (msg) => messages.push(msg),
        1,
        2,
        item,
      );

      expect(log).toEqual([logged]);
      expect(messages).toEqual([
        { kind: responseKind, requestId: 2, ok: true },
      ] as WorkerToMain[]);
    });
  });
}

describe("worker action entry points", () => {
  checkEntryPoint(
    CHAT_ACTION_ENTRY_POINT,
    chatAction,
    { chat: chatAction },
    (core) => {
      core.publishChatAction = () => {
        throw new Error("Denied");
      };
    },
  );
  checkEntryPoint(
    RENDERER_ACTION_ENTRY_POINT,
    rendererAction,
    { renderer: rendererAction },
    (core) => {
      core.publishRendererAction = () => {
        throw new Error("Denied");
      };
    },
  );
});
