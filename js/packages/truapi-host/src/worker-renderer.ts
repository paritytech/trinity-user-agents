// Worker half of the host-initiated render subscription. It calls the core
// directly rather than going through the frame path, which carries product
// requests only.

import type {
  WorkerRendererSubscription,
  WasmWorkerExecution,
} from "./wasm-module.js";
import type { WorkerToMain } from "./worker-protocol.js";
import { errorMessage } from "./error.js";

type PostToMain = (msg: WorkerToMain) => void;

/**
 * Live render subscriptions keyed by render ID, with the execution
 * that owns each stream.
 */
export type RenderSubscriptions = Map<
  number,
  { executionId: bigint; subscription: WorkerRendererSubscription }
>;

/**
 * Open one render stream on the core and forward its items to the main thread.
 * The core rejects a request it cannot start by throwing. It delivers each
 * redraw and the terminal callback asynchronously until cancellation.
 */
export function handleRenderStart(
  core: Pick<WasmWorkerExecution, "render"> | undefined,
  postToMain: PostToMain,
  renders: RenderSubscriptions,
  executionId: bigint,
  renderId: number,
  request: Uint8Array,
): void {
  if (!core) {
    postToMain({
      kind: "renderError",
      renderId,
      error: "worker execution is closed",
    });
    return;
  }
  try {
    const subscription = core.render(
      request,
      (node) => postToMain({ kind: "renderItem", renderId, node }),
      () => {
        stopRender(renders, renderId);
        postToMain({ kind: "renderComplete", renderId });
      },
      (reason) => {
        stopRender(renders, renderId);
        postToMain({ kind: "renderError", renderId, error: reason });
      },
    );
    renders.set(renderId, { executionId, subscription });
  } catch (err) {
    postToMain({
      kind: "renderError",
      renderId,
      error: errorMessage(err),
    });
  }
}

/** Cancel and release one render subscription. Idempotent. */
export function stopRender(
  renders: RenderSubscriptions,
  renderId: number,
): void {
  const entry = renders.get(renderId);
  if (!entry) return;
  renders.delete(renderId);
  entry.subscription.free();
}

/** Cancel every render belonging to the retiring execution. */
export function stopExecutionRenders(
  renders: RenderSubscriptions,
  executionId: bigint,
): void {
  for (const [renderId, entry] of [...renders]) {
    if (entry.executionId === executionId) stopRender(renders, renderId);
  }
}
