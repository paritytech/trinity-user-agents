import type { ProductId } from "@parity/truapi";
import type {
  WorkerAttempt,
  WorkerEngine,
  WorkerLaunch,
  TrUApiProductProvider,
} from "../runtime.js";
import type { MainToWorker } from "../worker-protocol.js";
import { errorMessage } from "../error.js";

interface Instance {
  coreId?: number;
  provider?: TrUApiProductProvider;
  launch?: WorkerLaunch;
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

  start(productId: ProductId, id: bigint): void {
    if (this.instances.has(id)) return;
    const entry: Instance = {};
    this.instances.set(id, entry);
    const active = () => this.instances.get(id) === entry;
    const attempt: WorkerAttempt = {
      productId,
      openExecution: async () => {
        if (!active()) throw closed();
        if (entry.coreId !== undefined)
          throw new Error("worker execution was already opened");
        entry.coreId = this.nextCoreId();
        const provider = await this.openCore(productId, id, entry.coreId);
        if (!active()) {
          provider.dispose();
          throw closed();
        }
        entry.provider = provider;
        return provider;
      },
      moduleStarted: () => {
        if (active()) this.post({ kind: "moduleStarted", attemptId: id });
      },
      failed: (reason) => {
        if (active())
          this.post({ kind: "workerFailed", attemptId: id, reason });
      },
    };
    if (!this.engine) {
      attempt.failed("no worker engine was supplied");
      return;
    }
    try {
      const launch = this.engine.start(attempt);
      if (typeof launch?.stop !== "function")
        throw new Error("worker engine start must return a launch with stop()");
      if (active()) entry.launch = launch;
      else stopLaunch(launch);
    } catch (error) {
      attempt.failed(errorMessage(error));
    }
  }

  stop(id: bigint): void {
    const entry = this.instances.get(id);
    if (!entry) return;
    this.instances.delete(id);
    if (entry.coreId !== undefined) this.cancelOpen(entry.coreId);
    try {
      entry.provider?.dispose();
    } catch (error) {
      console.warn("[truapi worker] provider disposal failed:", error);
    }
    if (entry.launch) stopLaunch(entry.launch);
  }

  close(): void {
    for (const id of this.instances.keys()) this.stop(id);
  }
}

function stopLaunch(launch: WorkerLaunch): void {
  try {
    launch.stop();
  } catch (error) {
    console.warn("[truapi worker] engine stop failed:", error);
  }
}
