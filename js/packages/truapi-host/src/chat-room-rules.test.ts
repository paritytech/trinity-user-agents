import { describe, expect, it } from "bun:test";

import { chatStoredMessageId } from "./chat-room-rules.js";

// The core reads a pushed message at this id and decides writes under it, so
// a store that formats it another way finds no message. The expected values
// are the ones `host_logic/chat_rooms/message_id/tests.rs` pins.
describe("chatStoredMessageId", () => {
  it("stores a pushed message under its room, as the core names it", () => {
    expect(chatStoredMessageId("room-a", "m1")).toBe("room-a/m1");
    expect(chatStoredMessageId("room-a", "m1")).not.toBe(
      chatStoredMessageId("room-b", "m1"),
    );
  });
});
