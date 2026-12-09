import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const wasm = new URL(
  "../../dist/wasm/web/truapi_server_bg.wasm",
  import.meta.url,
);
const skip = process.env.REQUIRE_WASM !== "1" && !existsSync(wasm);

test(
  "DotNS release lookup keeps successful, missing, and failed views distinct",
  { skip },
  async () => {
    const { initSync, lookupDotnsAppRelease } =
      await import("@parity/truapi-host/wasm/web");
    initSync({ module: readFileSync(wasm) });
    const resolver = new Uint8Array(20).fill(4);
    const hash = Buffer.from(
      "e3010155a0e40220000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
      "hex",
    );
    const abiBytes = (bytes) => {
      const output = new Uint8Array(64 + Math.ceil(bytes.length / 32) * 32);
      output[31] = 32;
      output[63] = bytes.length;
      output.set(bytes, 64);
      return output;
    };
    const resolve = (view) =>
      lookupDotnsAppRelease("browse.paseo", "paseo", undefined, resolver, view);
    const release = await resolve(async (contract, call) => {
      assert.deepEqual(contract, resolver);
      assert.equal(
        Buffer.from(call).toString("hex"),
        "bc1c58d11850561ffded63ac23dac8fd5e793fca1f349729ed6ade91c45f44a9f7b6b781",
      );
      return abiBytes(hash);
    });
    assert.deepEqual(release, {
      status: "found",
      layout: "legacy",
      cid: "bafk2bzaceaaacaqdaqcqmbyibefawdanbyhraeiscmkbkfqxdamrugy4dupb6",
      owner: null,
    });
    assert.deepEqual(await resolve(() => abiBytes(new Uint8Array())), {
      status: "missing",
    });
    assert.deepEqual(
      await resolve(() => Promise.reject("provider unavailable")),
      {
        status: "failed",
        reason: "contenthash(bytes32): provider unavailable",
      },
    );
  },
);
