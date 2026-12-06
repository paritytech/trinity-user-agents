import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const wasm = new URL(
  "../../dist/wasm/web/truapi_server_bg.wasm",
  import.meta.url,
);
const skip = process.env.REQUIRE_WASM !== "1" && !existsSync(wasm);
const signer = Uint8Array.from(
  Buffer.from(
    "7c0f469d3bd340bae718203fa30ca071a5e37c751e891dbded837b213d45d91d",
    "hex",
  ),
);
const signature = Uint8Array.from(
  Buffer.from(
    "e8b42d321c2bdc651fb2ac8858561875fe148bbfc2d7ce2d392297a797cbf65d11e0270247718f56dcabac63c8e82b80283cc7617226a1018512e017d0a23d87",
    "hex",
  ),
);
const topic = new Uint8Array(32).fill(4);
const data = new Uint8Array([65, 66]);

test(
  "privileged statement signing, reading and submitting uses canonical bytes",
  { skip },
  async () => {
    const core = await import("@parity/truapi-host/wasm/web");
    core.initSync({ module: readFileSync(wasm) });
    const expiry = core.hostStatementV2Expiry(1_763_164_802, 2);
    assert.equal(expiry, 0x6917d09200000002n);
    const draft = new core.HostStatement(expiry, topic, data);
    let signed;
    try {
      signed = await draft.sign(signer, async (payload) => {
        assert.equal(
          Buffer.from(payload).toString("hex"),
          "020200000092d0176904040404040404040404040404040404040404040404040404040404040404040408084142",
        );
        return signature;
      });
      await assert.rejects(
        draft.sign(new Uint8Array(32), () => signature),
        /signature verification failed/,
      );
    } finally {
      draft.free();
    }
    assert.deepEqual(core.decodeVerifiedHostStatement(signed, signer), {
      data,
      signer,
      expiry,
    });
    const noAllowance = { status: "rejected", reason: "noAllowance" };
    assert.deepEqual(
      await core.submitHostStatement(signed, async (method, params) => {
        assert.equal(method, "statement_submit");
        assert.deepEqual(params, [`0x${Buffer.from(signed).toString("hex")}`]);
        return noAllowance;
      }),
      { status: "rejected", response: noAllowance },
    );
    const transport = await core.submitHostStatement(signed, () =>
      Promise.reject("disconnected"),
    );
    assert.deepEqual(transport, {
      status: "failed",
      code: "transport",
      reason: "statement transport failed: disconnected",
    });
    assert.equal(
      (await core.submitHostStatement(signed, () => ({}))).code,
      "malformedResult",
    );
    const batch = core.parseHostStatementBatch(
      "sub-1",
      JSON.stringify({
        event: "newStatements",
        data: {
          statements: [`0x${Buffer.from(signed).toString("hex")}`],
          remaining: 0,
        },
      }),
    );
    assert.deepEqual(batch, { statements: [signed], remaining: 0n });
    assert.deepEqual(core.hostStatementSubscriptionParams("matchAll", topic), [
      { matchAll: [`0x${Buffer.from(topic).toString("hex")}`] },
    ]);
  },
);
