import type { RemoteStorageClient } from "./generated/client.js";
import { bytesToHex, type HexString } from "./scale.js";

/** What `storeFile` sends with the file and reports while it uploads. */
export interface StoreFileOptions {
  /** MIME type of the file. Defaults to a `Blob`'s own type, then to `application/octet-stream`. */
  contentType?: string;
  /** Length of the file in bytes. Required for a `ReadableStream`, whose length is not known up front. */
  length?: bigint;
  /** Called with the bytes uploaded so far. */
  onProgress?: (bytesSent: bigint) => void;
}

/** What `storeFile` reads a file from. */
export type StoreFileSource = Blob | Uint8Array | ReadableStream<Uint8Array>;

/**
 * Store `source` at `path` in the product's remote storage, replacing any file
 * already there, and resolve with the stored file's version.
 *
 * The host pulls the file in chunks, so neither side holds the whole file:
 * a `Blob` (or `File`) is sliced per chunk and a `ReadableStream` is read only
 * as far as the host has asked. Rejects with the call error of `store` or of
 * `storeChunk`, or with an `Error` when the stream ends before `Stored`.
 */
export function storeFile(
  remoteStorage: Pick<RemoteStorageClient, "store" | "storeChunk">,
  path: string,
  source: StoreFileSource,
  options: StoreFileOptions = {},
): Promise<HexString> {
  const length = options.length ?? lengthOf(source);
  if (length === undefined) {
    return Promise.reject(new TypeError("storeFile needs `options.length` for a ReadableStream"));
  }
  const blobType = source instanceof Blob && source.type !== "" ? source.type : undefined;
  const request = { path, length, contentType: options.contentType ?? blobType };
  const chunks = chunkReader(source);
  return new Promise((resolve, reject) => {
    const fail = (error: unknown) => {
      chunks.close();
      reject(error);
    };
    let answering: Promise<void> = Promise.resolve();
    const subscription = remoteStorage.store({ request }).subscribe({
      next: (item) => {
        switch (item.tag) {
          case "NeedChunk": {
            const { uploadId, offset, length } = item.value;
            answering = answering
              .then(() => chunks.read(offset, length))
              .then((bytes) => remoteStorage.storeChunk({ uploadId, offset, bytes: bytesToHex(bytes) }))
              .then((answer) => {
                if (answer.isErr()) {
                  subscription.unsubscribe();
                  fail(answer.error);
                }
              })
              .catch((error: unknown) => {
                subscription.unsubscribe();
                fail(error);
              });
            break;
          }
          case "Progress":
            options.onProgress?.(item.value.bytesSent);
            break;
          case "Stored":
            chunks.close();
            resolve(item.value.version);
            break;
        }
      },
      error: (error) => fail(error.reason ?? error),
      complete: () => fail(new Error(`storing ${path} ended before the file was stored`)),
    });
  });
}

function lengthOf(source: StoreFileSource): bigint | undefined {
  if (source instanceof Blob) return BigInt(source.size);
  if (source instanceof Uint8Array) return BigInt(source.byteLength);
  return undefined;
}

interface ChunkReader {
  read(offset: bigint, length: bigint): Promise<Uint8Array>;
  close(): void;
}

function chunkReader(source: StoreFileSource): ChunkReader {
  if (source instanceof Blob) {
    return {
      read: async (offset, length) =>
        new Uint8Array(await source.slice(Number(offset), Number(offset + length)).arrayBuffer()),
      close() {},
    };
  }
  if (source instanceof Uint8Array) {
    return {
      read: async (offset, length) => source.subarray(Number(offset), Number(offset + length)),
      close() {},
    };
  }
  return streamReader(source);
}

/**
 * Reads a stream front to back. The host asks for chunks in order, so a read
 * that does not start where the previous one ended is a host bug.
 */
function streamReader(stream: ReadableStream<Uint8Array>): ChunkReader {
  const reader = stream.getReader();
  let position = 0n;
  let buffered = new Uint8Array(0);
  return {
    async read(offset, length) {
      if (offset !== position) {
        throw new Error(`the host asked for byte ${offset} of a stream already read to ${position}`);
      }
      while (BigInt(buffered.byteLength) < length) {
        const { done, value } = await reader.read();
        if (done) throw new Error(`the stream ended at byte ${position + BigInt(buffered.byteLength)}`);
        const joined = new Uint8Array(buffered.byteLength + value.byteLength);
        joined.set(buffered);
        joined.set(value, buffered.byteLength);
        buffered = joined;
      }
      const chunk = buffered.subarray(0, Number(length));
      buffered = buffered.subarray(Number(length));
      position += length;
      return chunk;
    },
    close() {
      void reader.cancel().catch(() => {});
    },
  };
}
