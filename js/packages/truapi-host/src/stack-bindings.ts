import { bytesToHex } from "@parity/truapi/scale";
import type { CoreBindings } from "./core-loader.js";
import { errorMessage, notifyHost } from "./error.js";
import type { StackCallbacks, StackStatus } from "./runtime.js";
import type * as Native from "./wasm/web/truapi.js";
import {
  StackMismatch_Tags,
  StackRefreshOutcome_Tags,
} from "./wasm/web/truapi.js";

/** Present verified stack state in the host's public callback format. */
export function stackStatus(status: Native.StackStatus): StackStatus {
  const refresh = status.lastRefresh;
  const lastRefresh = (() => {
    if (!refresh) return undefined;
    switch (refresh.tag) {
      case StackRefreshOutcome_Tags.Current:
        return { outcome: "current" as const };
      case StackRefreshOutcome_Tags.Unreachable:
        return {
          outcome: "unreachable" as const,
          reason: refresh.inner.reason,
        };
      case StackRefreshOutcome_Tags.Refused:
        return { outcome: "refused" as const, reason: refresh.inner.reason };
      case StackRefreshOutcome_Tags.NotStored:
        return { outcome: "notStored" as const, reason: refresh.inner.reason };
    }
  })();
  return {
    ...status,
    lastRefresh,
    mismatches: status.mismatches.map((mismatch) => {
      switch (mismatch.tag) {
        case StackMismatch_Tags.GenesisHash:
          return {
            kind: "genesisHash",
            role: mismatch.inner.role,
            named: bytesToHex(mismatch.inner.named),
            answered: bytesToHex(mismatch.inner.answered),
          };
        case StackMismatch_Tags.NetworkSuffix:
          return {
            kind: "networkSuffix",
            named: mismatch.inner.named,
            answered: mismatch.inner.answered,
          };
      }
    }),
  };
}

/** Adapt optional descriptor fetching independently from status observation. */
export function stackCallbacks(
  bindings: CoreBindings,
  callbacks: StackCallbacks,
): Native.NativeStackCallbacks | undefined {
  if (!callbacks.fetchStackDescriptor && !callbacks.stackChanged)
    return undefined;
  return {
    async fetchStackDescriptor(request) {
      try {
        if (!callbacks.fetchStackDescriptor)
          throw new Error("the host does not fetch stack descriptors");
        const response = await callbacks.fetchStackDescriptor(request);
        switch (response.status) {
          case "document":
            return new bindings.StackFetchResponse.Document({
              bytes: response.bytes,
              etag: response.etag,
            });
          case "notModified":
            return new bindings.StackFetchResponse.NotModified();
        }
      } catch (error) {
        throw new bindings.HostRejection.Rejected({
          reason: errorMessage(error),
        });
      }
    },
    stackChanged: (status) =>
      notifyHost(() => callbacks.stackChanged?.(stackStatus(status))),
  };
}
