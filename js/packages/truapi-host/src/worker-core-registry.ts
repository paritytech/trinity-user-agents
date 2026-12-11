/** The subset of a product core this module drives. */
export interface DisposableCore {
  dispose(): void;
  uniffiDestroy(): void;
  receiveFrame(bytes: Uint8Array): Promise<void>;
}

/**
 * Run one receiveFrame, tracking it in `inFlightFrames` so a concurrent dispose
 * can await it before freeing. A receiveFrame failure propagates to the caller.
 */
export async function dispatchFrame(
  core: DisposableCore,
  coreId: number,
  bytes: Uint8Array,
  inFlightFrames: Map<number, Set<Promise<void>>>,
): Promise<void> {
  const frame = core.receiveFrame(bytes);
  let pending = inFlightFrames.get(coreId);
  if (!pending) {
    pending = new Set();
    inFlightFrames.set(coreId, pending);
  }
  const tracked = frame.then(
    () => {},
    () => {},
  );
  pending.add(tracked);
  try {
    await frame;
  } finally {
    pending.delete(tracked);
    if (pending.size === 0) inFlightFrames.delete(coreId);
  }
}

/** Stop dispatch and settle in-flight frames before releasing the core handle. */
export async function disposeAwaitingFrames(
  core: DisposableCore,
  coreId: number,
  inFlightFrames: Map<number, Set<Promise<void>>>,
): Promise<void> {
  try {
    core.dispose();
    const pending = inFlightFrames.get(coreId);
    if (pending && pending.size > 0) await Promise.all([...pending]);
    core.uniffiDestroy();
  } finally {
    inFlightFrames.delete(coreId);
  }
}
