import { describe, expect, it } from "bun:test";

import {
  dispatchFrame,
  disposeAwaitingFrames,
} from "./worker-core-registry.js";

// Releasing the handle must follow cancellation and settlement of its work.
class FakeCore {
  disposed = false;
  freed = false;
  private inFlight = 0;
  private settlers: Array<() => void> = [];

  receiveFrame(_bytes: Uint8Array): Promise<void> {
    this.inFlight += 1;
    return new Promise<void>((resolve) => {
      this.settlers.push(() => {
        this.inFlight -= 1;
        resolve();
      });
    });
  }

  // dispose() aborts in-flight dispatch, so the awaited receiveFrame settles.
  dispose(): void {
    this.disposed = true;
    this.settlers.splice(0).forEach((settle) => settle());
  }

  uniffiDestroy(): void {
    if (this.inFlight > 0) {
      throw new Error("frame is still pending");
    }
    this.freed = true;
  }
}

describe("worker core lifecycle", () => {
  it("disposes mid-frame without throwing and frees the core", async () => {
    const inFlightFrames = new Map<number, Set<Promise<void>>>();
    const core = new FakeCore();

    const frame = dispatchFrame(core, 1, new Uint8Array([1]), inFlightFrames);
    expect(inFlightFrames.get(1)?.size).toBe(1);

    await disposeAwaitingFrames(core, 1, inFlightFrames);

    expect(core.disposed).toBe(true);
    expect(core.freed).toBe(true);
    expect(inFlightFrames.has(1)).toBe(false);
    await frame;
  });

  it("detects a handle released before its pending frame settles", () => {
    const core = new FakeCore();
    void core.receiveFrame(new Uint8Array());
    expect(() => core.uniffiDestroy()).toThrow("pending");
  });
});
