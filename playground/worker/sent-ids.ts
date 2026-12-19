import type { TrUApiClient } from "@parity/truapi";
import { bytesToHex, hexToBytes } from "@parity/truapi/scale";

// The newest ids a worker keeps per key. Older repeats can go through.
export const SENT_IDS_KEPT = 256;

export type SentStorage = Pick<TrUApiClient["localStorage"], "read" | "write">;

/**
 * Recent message ids for one room, kept under separate keys for sends and
 * deletions so the next worker can recognize repeats of either.
 *
 * It narrows repeats; it does not stop them. A worker that stops after the
 * link took a message and before `record` finished, a storage write that
 * fails, and an id older than the newest `SENT_IDS_KEPT` all hand a repeat on.
 */
export class RecentIds {
  readonly #storage: SentStorage | undefined;
  readonly #key: string;
  #roomId: string | undefined;
  #ids: string[] = [];
  #writing = Promise.resolve();

  constructor(options: { storage?: SentStorage; key: string }) {
    this.#storage = options.storage;
    this.#key = options.key;
  }

  /** Read back the ids an earlier worker kept for `roomId`. */
  async recall(roomId: string): Promise<void> {
    this.#roomId = roomId;
    this.#ids = [];
    if (!this.#storage) return;
    const read = await this.#storage.read({ key: this.#key });
    if (read.isErr()) {
      console.error(
        `conversation room: could not read ${this.#key}`,
        JSON.stringify(read.error),
      );
      return;
    }
    this.#ids = parseSent(read.value.value, roomId);
  }

  has(messageId: string): boolean {
    return this.#ids.includes(messageId);
  }

  /**
   * Keep `messageId`, also for the next worker. A write that fails keeps it
   * for this worker only.
   */
  async record(messageId: string): Promise<void> {
    this.#ids = [...this.#ids, messageId].slice(-SENT_IDS_KEPT);
    // Local and peer deletions can overlap. An older write must not land last.
    this.#writing = this.#writing.then(() => this.#persist());
    return this.#writing;
  }

  async #persist(): Promise<void> {
    if (!this.#storage || !this.#roomId) return;
    const value = bytesToHex(
      new TextEncoder().encode(
        JSON.stringify({ roomId: this.#roomId, sent: this.#ids }),
      ),
    );
    const written = await this.#storage.write({ key: this.#key, value });
    if (written.isErr()) {
      console.error(
        `conversation room: could not write ${this.#key}`,
        JSON.stringify(written.error),
      );
    }
  }
}

/** The ids stored for `roomId`, or none for another room or other bytes. */
export function parseSent(value: string | undefined, roomId: string): string[] {
  if (value === undefined) return [];
  try {
    const parsed: unknown = JSON.parse(
      new TextDecoder().decode(hexToBytes(value)),
    );
    if (typeof parsed !== "object" || parsed === null) return [];
    const { roomId: storedRoom, sent } = parsed as Record<string, unknown>;
    if (storedRoom !== roomId || !Array.isArray(sent)) return [];
    const ids = sent.filter((id): id is string => typeof id === "string");
    return ids.slice(-SENT_IDS_KEPT);
  } catch {
    return [];
  }
}
