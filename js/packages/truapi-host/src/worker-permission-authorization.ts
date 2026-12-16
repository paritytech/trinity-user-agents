import type { ProductId } from "@parity/truapi";
import type { PermissionAuthorizationStatus } from "./runtime.js";
import type { WorkerToMain } from "./worker-protocol.js";
import { errorMessage } from "./error.js";

export interface PermissionAuthorizationRuntime {
  permissionAuthorizationStatus(
    productId: ProductId,
    request: Uint8Array,
  ): Promise<PermissionAuthorizationStatus>;
  permissionAuthorizationStatuses(
    productId: ProductId,
    requests: Uint8Array[],
  ): Promise<PermissionAuthorizationStatus[]>;
  setPermissionAuthorizationStatus(
    productId: ProductId,
    request: Uint8Array,
    status: PermissionAuthorizationStatus,
  ): Promise<void>;
  refreshPermissionAuthorization(
    productId: ProductId,
    request: Uint8Array,
  ): Promise<void>;
}

type PostToMain = (msg: WorkerToMain) => void;

export async function handleGetPermissionAuthorizationStatus(
  runtime: PermissionAuthorizationRuntime | null,
  postToMain: PostToMain,
  productId: ProductId,
  requestId: number,
  request: Uint8Array,
): Promise<void> {
  if (!runtime) {
    postToMain({
      kind: "permissionAuthorizationStatusResponse",
      requestId,
      ok: false,
      error: "permissionAuthorizationStatus received before runtime is ready",
    });
    return;
  }
  try {
    const status = await runtime.permissionAuthorizationStatus(
      productId,
      request,
    );
    postToMain({
      kind: "permissionAuthorizationStatusResponse",
      requestId,
      ok: true,
      status,
    });
  } catch (err) {
    postToMain({
      kind: "permissionAuthorizationStatusResponse",
      requestId,
      ok: false,
      error: errorMessage(err),
    });
  }
}

export async function handleGetPermissionAuthorizationStatuses(
  runtime: PermissionAuthorizationRuntime | null,
  postToMain: PostToMain,
  productId: ProductId,
  requestId: number,
  requests: Uint8Array[],
): Promise<void> {
  if (!runtime) {
    postToMain({
      kind: "permissionAuthorizationStatusesResponse",
      requestId,
      ok: false,
      error: "permissionAuthorizationStatuses received before runtime is ready",
    });
    return;
  }
  try {
    const statuses = await runtime.permissionAuthorizationStatuses(
      productId,
      requests,
    );
    postToMain({
      kind: "permissionAuthorizationStatusesResponse",
      requestId,
      ok: true,
      statuses,
    });
  } catch (err) {
    postToMain({
      kind: "permissionAuthorizationStatusesResponse",
      requestId,
      ok: false,
      error: errorMessage(err),
    });
  }
}

export async function handleSetPermissionAuthorizationStatus(
  runtime: PermissionAuthorizationRuntime | null,
  postToMain: PostToMain,
  productId: ProductId,
  requestId: number,
  request: Uint8Array,
  status: PermissionAuthorizationStatus,
): Promise<void> {
  if (!runtime) {
    postToMain({
      kind: "setPermissionAuthorizationStatusResponse",
      requestId,
      ok: false,
      error:
        "setPermissionAuthorizationStatus received before runtime is ready",
    });
    return;
  }
  try {
    await runtime.setPermissionAuthorizationStatus(productId, request, status);
    postToMain({
      kind: "setPermissionAuthorizationStatusResponse",
      requestId,
      ok: true,
    });
  } catch (err) {
    postToMain({
      kind: "setPermissionAuthorizationStatusResponse",
      requestId,
      ok: false,
      error: errorMessage(err),
    });
  }
}

export async function handleRefreshPermissionAuthorization(
  runtime: PermissionAuthorizationRuntime | null,
  postToMain: PostToMain,
  productId: ProductId,
  requestId: number,
  request: Uint8Array,
): Promise<void> {
  try {
    if (!runtime) {
      throw new Error(
        "refreshPermissionAuthorization received before runtime is ready",
      );
    }
    await runtime.refreshPermissionAuthorization(productId, request);
    postToMain({
      kind: "refreshPermissionAuthorizationResponse",
      requestId,
      ok: true,
    });
  } catch (err) {
    postToMain({
      kind: "refreshPermissionAuthorizationResponse",
      requestId,
      ok: false,
      error: errorMessage(err),
    });
  }
}
