import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const wasm = new URL(
  "../../dist/wasm/testing/truapi_server_bg.wasm",
  import.meta.url,
);
const glue = new URL(
  "../../dist/wasm/testing/truapi_server.js",
  import.meta.url,
);
const metadata = new URL(
  "../../../../../rust/crates/truapi/tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale",
  import.meta.url,
);

const artifactMissing = !existsSync(wasm);
assert.ok(
  !artifactMissing || process.env.REQUIRE_WASM !== "1",
  "build wasm/testing first",
);

test(
  "host ABI and pinned storage bindings preserve bytes and sign a V5 Revive call",
  { skip: artifactMissing },
  async () => {
    const {
      initSync,
      HostSr25519,
      PinnedChainAbi,
      decodeHostAbiReturns,
      encodeHostAbiCall,
      hostReviveAddress,
      verifyHostSr25519,
    } = await import(glue.href);
    initSync({ module: readFileSync(wasm) });
    const genesis = Array(32).fill(0x22);
    const block = Array(32).fill(0x33);
    const ctx = new PinnedChainAbi(
      JSON.stringify({
        genesis,
        block,
        number: 123456,
        specVersion: 3004000,
        transactionVersion: 1,
      }),
      readFileSync(metadata),
    );
    try {
      const address = Array(20).fill(0x40);
      const account = new Uint8Array([...address, ...Array(12).fill(0xee)]);
      assert.deepEqual([...hostReviveAddress(account)], address);
      const expectedBlock = `0x${"33".repeat(32)}`;
      const expectedKey = `0x735f040a5d490f1107ad9c56f5ca00d2c56ab6c1f203b345fe5879f819627723${"40".repeat(20)}`;
      const read = JSON.parse(
        ctx.reviveOriginalAccountRead(new Uint8Array(address)),
      );
      assert.deepEqual(read, {
        genesis: `0x${"22".repeat(32)}`,
        block: expectedBlock,
        method: "state_getStorage",
        params: [expectedKey, expectedBlock],
      });
      assert.equal(
        JSON.parse(
          ctx.reviveSimulation(
            account,
            new Uint8Array(address),
            new Uint8Array([0xff]),
          ),
        ).params[2],
        expectedBlock,
      );
      const transfer = encodeHostAbiCall(
        "transfer",
        JSON.stringify([
          { type: "address", value: address },
          { type: "uint256", value: "340282366920938463463374607431768211455" },
        ]),
      );
      assert.equal(
        Buffer.from(transfer.subarray(0, 4)).toString("hex"),
        "a9059cbb",
      );
      const word = new Uint8Array(32);
      word[31] = 1;
      assert.deepEqual(JSON.parse(decodeHostAbiReturns('["bool"]', word)), [
        { type: "bool", value: true },
      ]);
      word[31] = 2;
      assert.throws(
        () => decodeHostAbiReturns('["bool"]', word),
        /ABI|noncanonical|invalid/i,
      );
      assert.throws(() => ctx.decodeReviveSimulation(new Uint8Array([0xff])), {
        name: "InvalidContractResult",
      });
      // Synthetic key: scalar one, with the Ristretto base point as its public key.
      const secret = new Uint8Array(64).fill(0x56, 32);
      secret[0] = 1;
      const publicKey = Buffer.from(
        "e2f2ae0a6abc4e71a884a961c500515f58e30b6aa582dd8db6a65945e08d2d76",
        "hex",
      );
      const signer = new HostSr25519(secret, "schnorrkel", publicKey);
      try {
        const message = new Uint8Array([0x11, 0x22]);
        const signature = signer.sign("watermarked", message);
        assert.ok(
          verifyHostSr25519(publicKey, "watermarked", message, signature),
        );
        const tx = {
          nonce: 19,
          period: 64,
          v5Pipeline: 1,
          restrictOrigins: false,
        };
        const call = '{"call":"mapAccount"}';
        const extrinsic = await ctx.signReviveCall(
          signer,
          JSON.stringify(tx),
          call,
        );
        // This fixture's SCALE compact length occupies two bytes.
        assert.deepEqual([...extrinsic.subarray(2, 4)], [0x45, 1]);
        assert.deepEqual([...extrinsic.subarray(-2)], [0x64, 7]);
        await assert.rejects(
          ctx.signReviveCall(
            signer,
            JSON.stringify({ ...tx, v5Pipeline: 255 }),
            call,
          ),
          /pipeline|extension/i,
        );
      } finally {
        signer.free();
      }
    } finally {
      ctx.free();
    }
  },
);
