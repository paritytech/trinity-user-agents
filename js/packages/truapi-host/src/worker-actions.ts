// Worker half of the host-authored action entry points. Both call the core
// directly rather than going through the frame path, which carries product
// requests only.

import type { WasmWorkerExecution } from "./wasm-module.js";
import type { WorkerToMain } from "./worker-protocol.js";
import { errorMessage } from "./error.js";

type ActionTarget = Pick<
  WasmWorkerExecution,
  "publishChatAction" | "publishRendererAction"
>;

type PostToMain = (msg: WorkerToMain) => void;

/** One host-authored action stream, as the worker sees it. */
export interface ActionEntryPoint {
  /** Request kind the host posts; the response kind is this plus `Response`. */
  name: "publishChatAction" | "publishRendererAction";
  publish: (core: ActionTarget, item: Uint8Array) => void;
}

/** The Chat action stream, carrying a `HostChatActionSubscribeItem`. */
export const CHAT_ACTION_ENTRY_POINT: ActionEntryPoint = {
  name: "publishChatAction",
  publish: (core, item) => core.publishChatAction(item),
};

/** The Renderer action stream, carrying a `HostRendererActionSubscribeItem`. */
export const RENDERER_ACTION_ENTRY_POINT: ActionEntryPoint = {
  name: "publishRendererAction",
  publish: (core, item) => core.publishRendererAction(item),
};

/** Hand one host-authored action to the core and answer the caller. */
export function handlePublishAction(
  entryPoint: ActionEntryPoint,
  core: ActionTarget | undefined,
  postToMain: PostToMain,
  requestId: number,
  item: Uint8Array,
): void {
  const kind = `${entryPoint.name}Response` as const;
  if (!core) {
    postToMain({
      kind,
      requestId,
      ok: false,
      error: "worker execution is closed",
    });
    return;
  }
  try {
    entryPoint.publish(core, item);
    postToMain({ kind, requestId, ok: true });
  } catch (err) {
    postToMain({ kind, requestId, ok: false, error: errorMessage(err) });
  }
}
