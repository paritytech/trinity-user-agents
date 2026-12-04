import { expect, test } from "bun:test";
import { errAsync, okAsync } from "neverthrow";
import type { RemoteStorageClient } from "./generated/client.js";
import type {
  RemoteStorageStoreChunkRequest,
  RemoteStorageStoreItem,
  RemoteStorageStoreRequest,
} from "./generated/types.js";
import { storeFile } from "./store-file.js";
import { SubscriptionError } from "./transport.js";

const CHUNK = 4;

/** A host that asks for the file in chunks of four bytes, and waits for each. */
function fakeRemoteStorage(chunkError?: unknown) {
  const received: RemoteStorageStoreChunkRequest[] = [];
  const requests: RemoteStorageStoreRequest[] = [];
  let waiting: (() => void) | undefined;
  const remoteStorage: Pick<RemoteStorageClient, "store" | "storeChunk"> = {
    store: ({ request }) => ({
      subscribe(observer = {}) {
        requests.push(request);
        const length = Number(request.length);
        void (async () => {
          for (let offset = 0; offset < length; offset += CHUNK) {
            const answered = new Promise<void>((resolve) => (waiting = resolve));
            const item: RemoteStorageStoreItem = {
              tag: "NeedChunk",
              value: { uploadId: 9n, offset: BigInt(offset), length: BigInt(Math.min(CHUNK, length - offset)) },
            };
            observer.next?.(item);
            await answered;
            observer.next?.({ tag: "Progress", value: { bytesSent: BigInt(Math.min(offset + CHUNK, length)) } });
          }
          observer.next?.({ tag: "Stored", value: { version: "0xabcd" } });
          observer.complete?.();
        })();
        return { unsubscribe() {}, requestId: "store" };
      },
      [Symbol.observable]() {
        return this;
      },
    }),
    storeChunk: (request) => {
      received.push(request);
      if (chunkError !== undefined) {
        return errAsync(chunkError as never);
      }
      waiting?.();
      return okAsync(undefined);
    },
  } as Pick<RemoteStorageClient, "store" | "storeChunk">;
  return { remoteStorage, received, requests };
}

const SIX_BYTES_IN_TWO_CHUNKS = [
  { uploadId: 9n, offset: 0n, bytes: "0x01020304" },
  { uploadId: 9n, offset: 4n, bytes: "0x0506" },
];

test("each chunk the host asks for is answered from the file", async () => {
  const { remoteStorage, received, requests } = fakeRemoteStorage();
  const progress: bigint[] = [];
  const content = new Blob([new Uint8Array([1, 2, 3, 4, 5, 6])], { type: "image/jpeg" });
  const version = await storeFile(remoteStorage, "/a.jpg", content, {
    onProgress: (sent) => progress.push(sent),
  });
  expect({ requests, received, progress, version }).toEqual({
    requests: [{ path: "/a.jpg", length: 6n, contentType: "image/jpeg" }],
    received: SIX_BYTES_IN_TWO_CHUNKS,
    progress: [4n, 6n],
    version: "0xabcd",
  });
});

test("a stream is read only as far as the host asks, whatever its own chunking", async () => {
  const { remoteStorage, received, requests } = fakeRemoteStorage();
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(new Uint8Array([1, 2, 3]));
      controller.enqueue(new Uint8Array([4, 5, 6]));
      controller.close();
    },
  });
  await storeFile(remoteStorage, "/a.bin", stream, { length: 6n });
  expect({ requests, received }).toEqual({
    requests: [{ path: "/a.bin", length: 6n, contentType: undefined }],
    received: SIX_BYTES_IN_TWO_CHUNKS,
  });
});

test("a stream without a length is refused before anything is sent", async () => {
  const { remoteStorage, requests } = fakeRemoteStorage();
  await expect(storeFile(remoteStorage, "/a.bin", new ReadableStream<Uint8Array>())).rejects.toBeInstanceOf(
    TypeError,
  );
  expect(requests).toEqual([]);
});

test("a refused chunk fails the store instead of hanging it", async () => {
  const refusal = { tag: "Domain", value: { tag: "V1", value: { tag: "UnknownUpload" } } };
  const { remoteStorage } = fakeRemoteStorage(refusal);
  await expect(storeFile(remoteStorage, "/a.bin", new Uint8Array([1]))).rejects.toEqual(refusal);
});

test("a store the host interrupts fails with the host's error", async () => {
  const quota = { tag: "Domain", value: { tag: "V1", value: { tag: "QuotaExhausted" } } };
  const remoteStorage = {
    store: () => ({
      subscribe(observer: { error?: (error: SubscriptionError<typeof quota>) => void } = {}) {
        queueMicrotask(() => observer.error?.(new SubscriptionError("interrupted", { reason: quota })));
        return { unsubscribe() {}, requestId: "store" };
      },
      [Symbol.observable]() {
        return this;
      },
    }),
    storeChunk: () => okAsync(undefined),
  } as unknown as Pick<RemoteStorageClient, "store" | "storeChunk">;
  await expect(storeFile(remoteStorage, "/a.bin", new Uint8Array([1]))).rejects.toEqual(quota);
});
