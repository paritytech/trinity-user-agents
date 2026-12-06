import type { ProductId } from "@parity/truapi";

import { createWasmRawCallbacks } from "./generated/host-callbacks-adapter.js";
import type { RequiredHostCallbacks } from "./generated/host-callbacks.js";
import type { ProductRuntimeConfig, StackCallbacks } from "./runtime.js";

export type DesktopSigningHostConfig = Pick<
  ProductRuntimeConfig,
  "host" | "platform" | "stack"
>;

export interface DesktopHostCallbacks extends StackCallbacks {
  requestWorkerTransition(
    productId: ProductId,
    transition: "Start" | "Stop",
  ): void;
}

/** Adapt typed platform callbacks for the privileged desktop signing core. */
export function createDesktopHostCallbacks(
  callbacks: RequiredHostCallbacks,
  desktop: DesktopHostCallbacks,
) {
  return {
    ...createWasmRawCallbacks(callbacks),
    requestWorkerTransition: desktop.requestWorkerTransition.bind(desktop),
    fetchStackDescriptor: desktop.fetchStackDescriptor?.bind(desktop),
    stackChanged: desktop.stackChanged?.bind(desktop),
  };
}
