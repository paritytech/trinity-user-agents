// Worker half of the host-authored action entry points. Both call the core
// directly rather than going through the frame path, which carries product
// requests only.

import type {
  HostChatActionSubscribeItem,
  HostRendererActionSubscribeItem,
} from "@parity/truapi";
import type { WorkerProductRuntime } from "./wasm-module.js";
import type { WorkerToMain } from "./worker-protocol.js";
import { errorMessage } from "./error.js";

type PostToMain = (msg: WorkerToMain) => void;

/** One host-authored action stream, as the worker sees it. */
export interface ActionEntryPoint<Item> {
  /** Request kind the host posts; the response kind is this plus `Response`. */
  name: "publishChatAction" | "publishRendererAction";
  publish: (core: WorkerProductRuntime, item: Item) => void;
}

/** The Chat action stream, carrying a `HostChatActionSubscribeItem`. */
export const CHAT_ACTION_ENTRY_POINT: ActionEntryPoint<HostChatActionSubscribeItem> =
  {
    name: "publishChatAction",
    publish: (core, item) => core.publishChatAction(item),
  };

/** The Renderer action stream, carrying a `HostRendererActionSubscribeItem`. */
export const RENDERER_ACTION_ENTRY_POINT: ActionEntryPoint<HostRendererActionSubscribeItem> =
  {
    name: "publishRendererAction",
    publish: (core, item) => core.publishRendererAction(item),
  };

/** Hand one host-authored action to the core and answer the caller. */
export function handlePublishAction<Item>(
  entryPoint: ActionEntryPoint<Item>,
  core: WorkerProductRuntime | undefined,
  postToMain: PostToMain,
  coreId: number,
  requestId: number,
  item: Item,
): void {
  const kind = `${entryPoint.name}Response` as const;
  if (!core) {
    postToMain({
      kind,
      requestId,
      ok: false,
      error: `${entryPoint.name} received for unknown core ${coreId}`,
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
