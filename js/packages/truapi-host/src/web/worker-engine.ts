import type { ProductId } from "@parity/truapi";
import type {
  WorkerAttempt,
  WorkerEngine,
  WorkerHost,
  TrUApiProductProvider,
} from "../runtime.js";
import type { MainToWorker } from "../worker-protocol.js";
import { errorMessage } from "../error.js";

interface Instance {
  attempt: WorkerAttempt;
  productId: ProductId;
  coreId?: number;
  provider?: TrUApiProductProvider;
}

const closed = () => new Error("worker execution is closed");
/** Keeps page-side engine resources addressed to the exact attempt that owns them. */
export class WebWorkerInstances {
  private readonly instances = new Map<bigint, Instance>();

  constructor(
    private readonly engine: WorkerEngine | undefined,
    private readonly post: (msg: MainToWorker) => void,
    private readonly nextCoreId: () => number,
    private readonly openCore: (
      product: ProductId,
      id: bigint,
      coreId: number,
    ) => Promise<TrUApiProductProvider>,
    private readonly cancelOpen: (coreId: number) => void,
  ) {}

  private readonly host: WorkerHost = {
    openWorkerExecution: async (attempt) => {
      const entry = this.instances.get(attempt.id);
      if (!entry) throw closed();
      if (entry.attempt !== attempt)
        throw new Error("worker attempt belongs to a different host");
      if (entry.coreId !== undefined)
        throw new Error("worker execution was already opened");
      entry.coreId = this.nextCoreId();
      const provider = await this.openCore(
        entry.productId,
        attempt.id,
        entry.coreId,
      );
      if (this.instances.get(attempt.id) !== entry) {
        provider.dispose();
        throw closed();
      }
      entry.provider = provider;
      return provider;
    },
  };

  start(productId: ProductId, id: bigint): void {
    if (this.instances.has(id)) return;
    const active = () => this.instances.get(id)?.attempt === attempt;
    const attempt: WorkerAttempt = {
      id,
      moduleStarted: () => {
        if (active()) this.post({ kind: "moduleStarted", attemptId: id });
      },
      failed: (reason) => {
        if (active())
          this.post({ kind: "workerFailed", attemptId: id, reason });
      },
    };
    this.instances.set(id, { productId, attempt });
    if (!this.engine) {
      attempt.failed("no worker engine was supplied");
      return;
    }
    try {
      const started = this.engine.start(productId, attempt, this.host);
      if (started)
        Promise.resolve(started).catch((error) =>
          attempt.failed(errorMessage(error)),
        );
    } catch (error) {
      attempt.failed(errorMessage(error));
    }
  }

  stop(productId: ProductId, id: bigint): void {
    const entry = this.instances.get(id);
    if (!entry || entry.productId !== productId) return;
    this.instances.delete(id);
    if (entry.coreId !== undefined) this.cancelOpen(entry.coreId);
    entry.provider?.dispose();
    try {
      this.engine?.stop(productId, id);
    } catch (error) {
      console.warn("[truapi worker] engine stop failed:", error);
    }
  }

  close(): void {
    for (const [id, entry] of this.instances) this.stop(entry.productId, id);
  }
}
