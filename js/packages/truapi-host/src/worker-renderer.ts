// Worker half of the host-initiated render subscription. It calls the core
// directly rather than going through the frame path, which carries product
// requests only.

import type {
  WorkerRendererSubscription,
  WorkerProductRuntime,
} from "./wasm-module.js";
import type { CallTarget, WorkerToMain } from "./worker-protocol.js";
import { errorMessage } from "./error.js";

type PostToMain = (msg: WorkerToMain) => void;

/**
 * Live render subscriptions keyed by render ID, with the channel or execution
 * that owns each stream.
 */
export type RenderSubscriptions = Map<
  number,
  { target: CallTarget; subscription: WorkerRendererSubscription }
>;

/**
 * Open one render stream on the core and forward its items to the main thread.
 * Exactly one terminal is posted per render: the core rejects a request it
 * cannot start by throwing, and otherwise delivers the terminal asynchronously.
 */
export function handleRenderStart(
  core: Pick<WorkerProductRuntime, "render"> | undefined,
  postToMain: PostToMain,
  renders: RenderSubscriptions,
  target: CallTarget,
  renderId: number,
  request: Uint8Array,
): void {
  if (!core) {
    postToMain({
      kind: "renderError",
      renderId,
      error:
        typeof target === "bigint"
          ? "worker execution is closed"
          : `render received for unknown core ${target}`,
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
    renders.set(renderId, { target, subscription });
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
  entry.subscription.cancel();
  entry.subscription.free();
}

/** Cancel every render belonging to the retiring channel or execution. */
export function stopRendersForTarget(
  renders: RenderSubscriptions,
  target: CallTarget,
): void {
  for (const [renderId, entry] of [...renders]) {
    if (entry.target === target) stopRender(renders, renderId);
  }
}
