// Proves the one-liner actually carries a call: product client -> real core ->
// mock host, over a real MessagePort, with the result observable on the mock.
import { describe, expect, it } from "bun:test";

import {
  asProductId,
  type ChatFeedUpdate,
  type RemotePreimageLookupSubscribeItem,
} from "@parity/truapi";

import { mockTestStack } from "../web/create-mock-host.js";
import { createMockClient, type MockClient } from "./create-mock-client.js";
import { wasmIsBuilt } from "./require-wasm.js";

/** `0x`-prefixed lowercase hex, the shape the generated client takes. */
function hex(bytes: Uint8Array): `0x${string}` {
  const digits = Array.from(bytes, (byte) =>
    byte.toString(16).padStart(2, "0"),
  );
  return `0x${digits.join("")}`;
}

const suite = wasmIsBuilt("testing/truapi_server.js")
  ? describe
  : describe.skip;

suite("createMockClient", () => {
  it("round-trips a product call to the mock host", async () => {
    const { client, host, dispose } = await createMockClient();
    try {
      const result = await client.system.navigateTo({
        url: "https://polkadot.network/",
      });
      expect(result.isOk()).toBe(true);

      // The call reached the host seam, not just the client.
      expect(host.getNavigationLog()).toEqual(["https://polkadot.network/"]);
      expect(host.getHostCallCount()).toBeGreaterThan(0);
    } finally {
      dispose();
    }
  });

  it("round-trips product storage through the real dispatcher", async () => {
    const { client, host, dispose } = await createMockClient();
    try {
      const written = await client.localStorage.write({
        key: "greeting",
        value: "0x6869",
      });
      expect(written.isOk()).toBe(true);

      const read = await client.localStorage.read({ key: "greeting" });
      expect(read.isOk()).toBe(true);
      expect(read._unsafeUnwrap().value).toBe("0x6869");

      // And the host saw it, under the core's namespaced key.
      const stored = Object.entries(host.getProductStorage());
      expect(stored.length).toBeGreaterThan(0);
      expect(stored.some(([key]) => key.endsWith(":greeting"))).toBe(true);
    } finally {
      dispose();
    }
  });

  it("serves a scanner only when the test configures one", async () => {
    // The browser joins for an optional capability are written by hand, so
    // only a call through the real core proves the scanner is reachable.
    const receipt = {
      tag: "Scanned",
      value: { text: "https://greenmarket.example/r/1", format: "Qr" },
    } as const;
    const served = await createMockClient({ mock: { scanner: receipt } });
    const bare = await createMockClient();
    try {
      const scan = () => served.client.scanner.scan({ formats: ["Qr"] });
      expect((await scan())._unsafeUnwrap().outcome).toEqual(receipt);
      served.host.setScanAnswer({ tag: "Dismissed" });
      expect((await scan())._unsafeUnwrap().outcome).toEqual({
        tag: "Dismissed",
      });

      const unserved = await bare.client.scanner.scan({ formats: ["Qr"] });
      expect(unserved._unsafeUnwrapErr().tag).toBe("Unsupported");
      expect(() => bare.host.setScanAnswer({ tag: "Dismissed" })).toThrow();
    } finally {
      served.dispose();
      bare.dispose();
    }
  });

  it("resolves a seeded preimage, so the seeded key is the one the core asks for", async () => {
    // `seedPreimage` is only worth anything if the key it hands back is the key
    // the core asks the host for. The core content-addresses preimages and
    // downgrades a hash mismatch to a miss, so a mock that keys its store any
    // other way round-trips perfectly against itself while every seeded
    // preimage stays unreachable from a product. Only a lookup driven through
    // the client, with the core in the path, can tell those apart.
    const { client, host, dispose } = await createMockClient();
    try {
      const content = new TextEncoder().encode("seeded through the core");
      const key = host.seedPreimage(content);

      const item = await new Promise<RemotePreimageLookupSubscribeItem>(
        (resolve, reject) => {
          const subscription = client.preimage
            .lookupSubscribe({ request: { key: hex(key) } })
            .subscribe({
              next(value) {
                subscription.unsubscribe();
                resolve(value);
              },
              error: reject,
            });
        },
      );

      expect(item.value).toBe(hex(content));
    } finally {
      dispose();
    }
  });

  it("answers a permission prompt from the mock's policy, once", async () => {
    const { client, host, dispose } = await createMockClient({
      mock: { devicePermissions: "deny-all" },
    });
    try {
      const denied = await client.permissions.requestDevicePermission("Camera");
      expect(denied._unsafeUnwrap().granted).toBe(false);
      expect(host.getPermissionLog()).toEqual([
        {
          tag: "Camera",
          value: "Camera",
          approved: false,
          kind: "device",
          decision: "Deny",
          timestamp: expect.any(Number),
        },
      ]);

      // The core caches a decided authorization, so a product asking twice is
      // answered from that record and the second call never reaches the host.
      const repeated =
        await client.permissions.requestDevicePermission("Camera");
      expect(repeated._unsafeUnwrap().granted).toBe(false);
      expect(
        host.getPermissionLog(),
        "a decided permission must not re-prompt the host",
      ).toHaveLength(1);

      // Setting the answer is the suite talking to the host, not the product
      // asking again, so it retracts that record and the next request is put to
      // the host afresh. Without this a suite can only ever observe the answer
      // its first request happened to settle on.
      host.grantPermission("Camera");
      const granted =
        await client.permissions.requestDevicePermission("Camera");
      expect(granted._unsafeUnwrap().granted).toBe(true);
      expect(host.getPermissionLog()).toHaveLength(2);
    } finally {
      dispose();
    }
  });

  it("runs a product named under dot as the test stack's own", async () => {
    // The test stack is on `paseo`, where the name `tx-demo.dot` is the
    // product `tx-demo.paseo`. The core opens only that id, so a client that
    // passed the name on as written would not start.
    const { client, dispose } = await createMockClient({
      runtimeConfig: { productId: asProductId("tx-demo.dot") },
    });
    try {
      const context = await client.system.getProductContext();
      expect(context._unsafeUnwrap().productId).toBe("tx-demo.paseo");
    } finally {
      dispose();
    }
  });

  it("refuses a product the test stack does not serve", async () => {
    await expect(
      createMockClient({
        runtimeConfig: { productId: asProductId("tx-demo.testnet") },
      }),
    ).rejects.toThrow(
      "the paseo stack serves no product under the id tx-demo.testnet",
    );
  });

  it("passes HOP media to the host only from a node the test stack lists", async () => {
    // A host connects to the node of a HOP file to read it, so the core takes
    // media only from a node the stack lists. A suite lists its node in the
    // test stack, and the default stack lists none. Chat is served only to a
    // Worker with a session, so both products run as one.
    const listedNode = "wss://hop.test.invalid";
    const withMedia = (node: string) =>
      ({
        tag: "New",
        value: {
          messageId: "m1",
          origin: { participantId: "contact" },
          timestamp: 1_700_000_000_000n,
          body: {
            tag: "RichText",
            value: {
              text: undefined,
              media: [
                {
                  tag: "Image",
                  value: {
                    resource: {
                      tag: "Hop",
                      value: {
                        identifier: `0x${"07".repeat(32)}`,
                        ticket: `0x${"08".repeat(32)}`,
                        node,
                        size: 3n,
                      },
                    },
                    meta: {
                      mimeType: "image/png",
                      sizeBytes: 3n,
                      width: 4,
                      height: 5,
                      placeholder: undefined,
                      alt: undefined,
                      durationMs: undefined,
                    },
                  },
                },
              ],
            },
          },
          status: "Sent",
          reply: undefined,
          editedAt: undefined,
          reactions: [],
          request: false,
        },
      }) as const;
    const refused = {
      tag: "MalformedFrame",
      value: { reason: "media must name a HOP node of the stack" },
    };
    const listing = await createMockClient({
      runtimeConfig: {
        testStack: { ...mockTestStack(), hopNodes: [listedNode] },
      },
      executionKind: "Worker",
    });
    const bare = await createMockClient({ executionKind: "Worker" });
    try {
      const room = async ({ client }: MockClient) => {
        const created = await client.chat.createRoom({
          roomIdSource: "media",
          name: "Media",
          config: { productSource: true, reactionDetails: false },
        });
        return created._unsafeUnwrap().roomId;
      };
      const roomId = await room(listing);
      const send = (node: string) =>
        listing.client.chat.updateFeed({ roomId, update: withMedia(node) });

      expect(
        (await send("wss://other.test.invalid"))._unsafeUnwrapErr(),
      ).toEqual(refused);
      (await send(listedNode))._unsafeUnwrap();
      expect(listing.host.chatRoomDeclarations(roomId)?.feed).toEqual([
        { update: withMedia(listedNode), persist: false },
      ]);

      const bareRoomId = await room(bare);
      expect(
        (
          await bare.client.chat.updateFeed({
            roomId: bareRoomId,
            update: withMedia(listedNode),
          })
        )._unsafeUnwrapErr(),
      ).toEqual(refused);
      expect(bare.host.chatRoomDeclarations(bareRoomId)?.feed ?? []).toEqual(
        [],
      );
    } finally {
      listing.dispose();
      bare.dispose();
    }
  });

  it("answers a feed update with the decision of the core's room rules", async () => {
    // The core and the rules run in one WASM instance here, and the core
    // calls the mock from inside it, so this also proves the mock does not
    // call the rules re-entrantly.
    const { client, host, dispose } = await createMockClient({
      executionKind: "Worker",
    });
    try {
      const created = await client.chat.createRoom({
        roomIdSource: "stored",
        name: "Stored",
        config: { productSource: false, reactionDetails: false },
      });
      const roomId = created._unsafeUnwrap().roomId;
      const update: ChatFeedUpdate = {
        tag: "New",
        value: {
          messageId: "m1",
          origin: { participantId: "contact" },
          timestamp: 1_700_000_000_000n,
          body: { tag: "Text", value: { text: "hi" } },
          status: "Sent",
          reply: undefined,
          editedAt: undefined,
          reactions: [],
          request: false,
        },
      };

      (await client.chat.updateFeed({ roomId, update }))._unsafeUnwrap();
      const repeated = await client.chat.updateFeed({ roomId, update });

      expect(repeated._unsafeUnwrapErr()).toEqual({
        tag: "Domain",
        value: { tag: "V2", value: "DuplicateMessage" },
      });
      expect(
        host.chatRoomMessages(roomId)?.map((held) => held.storedId),
      ).toEqual([`${roomId}/m1`]);
    } finally {
      dispose();
    }
  });
});
