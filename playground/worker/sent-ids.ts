import type { TrUApiClient } from "@parity/truapi";
import { bytesToHex, hexToBytes } from "@parity/truapi/scale";

// The newest ids a worker keeps. A repeat of an older id is handed on again,
// and the other device keeps it once.
export const SENT_IDS_KEPT = 256;

export type SentStorage = Pick<TrUApiClient["localStorage"], "read" | "write">;

/**
 * The ids of the messages of the user a worker handed to the other device,
 * for one room, kept in product storage so the next worker knows them too.
 *
 * It narrows repeats; it does not stop them. A worker that stops after the
 * link took a message and before `record` finished, a storage write that
 * fails, and an id older than the newest `SENT_IDS_KEPT` all hand a repeat on.
 */
export class SentIds {
  readonly #storage: SentStorage | undefined;
  readonly #key: string;
  #roomId: string | undefined;
  #ids: string[] = [];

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
        "conversation room: the sent messages were not read",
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
    if (!this.#storage || !this.#roomId) return;
    const value = bytesToHex(
      new TextEncoder().encode(
        JSON.stringify({ roomId: this.#roomId, sent: this.#ids }),
      ),
    );
    const written = await this.#storage.write({ key: this.#key, value });
    if (written.isErr()) {
      console.error(
        "conversation room: the sent messages were not kept",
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
