import type { WorkerExecutionState } from "../runtime.js";

const done = { done: true, value: undefined } as const;

/** One collection of the Rust manager's state updates for a product. */
export class WorkerObservation implements AsyncIterator<WorkerExecutionState> {
  private readonly buffered: WorkerExecutionState[] = [];
  private readonly pending: ((
    step: IteratorResult<WorkerExecutionState>,
  ) => void)[] = [];
  private closed = false;

  constructor(private readonly unsubscribe: () => void) {}

  publish(state: WorkerExecutionState): void {
    if (this.closed) return;
    const read = this.pending.shift();
    if (read) read({ done: false, value: state });
    else this.buffered.push(state);
  }

  async next(): Promise<IteratorResult<WorkerExecutionState>> {
    const value = this.buffered.shift();
    if (value) return { done: false, value };
    if (this.closed) return done;
    return new Promise((resolve) => this.pending.push(resolve));
  }

  finish(): void {
    if (this.closed) return;
    this.closed = true;
    for (const read of this.pending.splice(0)) read(done);
    this.unsubscribe();
  }

  close(): void {
    this.buffered.length = 0;
    this.finish();
  }

  async return(): Promise<IteratorResult<WorkerExecutionState>> {
    this.close();
    return done;
  }
}
