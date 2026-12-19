/**
 * The product worker that `scripts/worker-replay-fixtures.ts` bundles. It finds
 * the `@parity/truapi` client through `getClientSync()`, as a product does, and
 * answers render requests with the playground's Chat diagnosis tree.
 *
 * It is not the playground's own worker, which ties each render to a random
 * run id and to a message id from a live chat host. A recorded conversation
 * cannot reproduce those.
 */
import type {
  ProductRendererRenderRequest,
  RendererNode,
} from "../js/packages/truapi/src/index";
import { getClientSync } from "../js/packages/truapi/src/sandbox";
import { hexToBytes } from "../js/packages/truapi/src/scale";
import {
  ChatDiagnosis,
  WORKER_DIAGNOSIS_METHODS,
} from "../playground/worker/diagnosis";

/** What each recorded render request carries as its payload. */
export interface RenderPayload {
  step: number;
  passed: number;
}

const client = getClientSync();
if (!client) throw new Error("the replay worker requires a host transport");

const diagnosis = new ChatDiagnosis();
client.renderer.onRender(
  (
    request: ProductRendererRenderRequest,
    send: (node: RendererNode) => void,
  ) => {
    const payload = JSON.parse(
      new TextDecoder().decode(hexToBytes(request.payload)),
    ) as RenderPayload;
    for (const method of WORKER_DIAGNOSIS_METHODS.slice(0, payload.passed)) {
      diagnosis.pass(method, `passed at step ${payload.step}`);
    }
    send(diagnosis.rendererNode());
    return () => {};
  },
);
