import { describe, expect, it } from "bun:test";

import {
  CHAT_ACTION_ENTRY_POINT,
  RENDERER_ACTION_ENTRY_POINT,
  handlePublishAction,
  type ActionEntryPoint,
} from "./worker-actions.js";
import type { WorkerToMain } from "./worker-protocol.js";

function fakeExecution(log: string[]) {
  return {
    publishChatAction: (action: Uint8Array) =>
      log.push(`chat:${action.join(",")}`),
    publishRendererAction: (item: Uint8Array) =>
      log.push(`renderer:${item.join(",")}`),
  };
}

/** Each entry point with the core method it calls and the kind it answers in. */
const entryPoints: {
  entryPoint: ActionEntryPoint;
  responseKind: string;
  logged: string;
  deny: (core: ReturnType<typeof fakeExecution>) => void;
}[] = [
  {
    entryPoint: CHAT_ACTION_ENTRY_POINT,
    responseKind: "publishChatActionResponse",
    logged: "chat:7",
    deny: (core) => {
      core.publishChatAction = () => {
        throw new Error("Denied");
      };
    },
  },
  {
    entryPoint: RENDERER_ACTION_ENTRY_POINT,
    responseKind: "publishRendererActionResponse",
    logged: "renderer:7",
    deny: (core) => {
      core.publishRendererAction = () => {
        throw new Error("Denied");
      };
    },
  },
];

describe("worker action entry points", () => {
  for (const { entryPoint, responseKind, logged, deny } of entryPoints) {
    describe(entryPoint.name, () => {
      it("answers for a closed execution instead of throwing", () => {
        const messages: WorkerToMain[] = [];

        handlePublishAction(
          entryPoint,
          undefined,
          (msg) => messages.push(msg),
          9,
          new Uint8Array([1]),
        );

        expect(messages).toEqual([
          {
            kind: responseKind,
            requestId: 9,
            ok: false,
            error: "worker execution is closed",
          },
        ] as WorkerToMain[]);
      });

      it("reports a core that refuses the action rather than dropping it", () => {
        const messages: WorkerToMain[] = [];
        const core = fakeExecution([]);
        deny(core);

        handlePublishAction(
          entryPoint,
          core,
          (msg) => messages.push(msg),
          3,
          new Uint8Array([7]),
        );

        expect(messages).toEqual([
          { kind: responseKind, requestId: 3, ok: false, error: "Denied" },
        ] as WorkerToMain[]);
      });

      it("hands an accepted action to its own core method", () => {
        const messages: WorkerToMain[] = [];
        const log: string[] = [];

        handlePublishAction(
          entryPoint,
          fakeExecution(log),
          (msg) => messages.push(msg),
          2,
          new Uint8Array([7]),
        );

        expect(log).toEqual([logged]);
        expect(messages).toEqual([
          { kind: responseKind, requestId: 2, ok: true },
        ] as WorkerToMain[]);
      });
    });
  }
});
