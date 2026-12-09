import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const wasm = new URL(
  "../../dist/wasm/web/truapi_server_bg.wasm",
  import.meta.url,
);
const skip = process.env.REQUIRE_WASM !== "1" && !existsSync(wasm);
const account = Uint8Array.from({ length: 32 }, (_, index) => index);
let core;

function testCodecs(name, run) {
  test(name, { skip }, async () => {
    if (!core) {
      core = await import("@parity/truapi-host/wasm/web");
      core.initSync({ module: readFileSync(wasm) });
    }
    run(core);
  });
}

testCodecs(
  "Bulletin CID uses the preimage digest as-is",
  ({ bulletinCidFromPreimageKey }) => {
    assert.equal(
      bulletinCidFromPreimageKey(account),
      "bafk2bzaceaaacaqdaqcqmbyibefawdanbyhraeiscmkbkfqxdamrugy4dupb6",
    );
    for (const len of [31, 33]) {
      assert.throws(
        () => bulletinCidFromPreimageKey(new Uint8Array(len)),
        /32 bytes/,
      );
    }
  },
);

testCodecs(
  "SS58 matches one-byte and two-byte prefix vectors",
  ({ decodeSs58Address, encodeSs58Address, productAccountAddress }) => {
    const vectors = [
      [0, "11JNArUumxYJcSQpbuxuroRZtcSMVLcy5WbYGt14SRkztH"],
      [42, "5C4iA2und8WV6mbvTBYupm2eZwtxk3wCYUM2SFHXSyQuapGp"],
      [63, "7HbZasHFhEskP16fUN2Qkgca98u8tuA8WDynMbnrAvu9VUUu"],
      [64, "cEVaD4SjwVPbTCTnwnZGMLCTVaxYkTj13nAkUZfR8d68hWBnP"],
      [1000, "vjdHX4Qs7vTvWxmj6vceoUvigWYXFjo2xWAtaPjCKPUCxK4yh"],
      [16383, "yNVL54JLniBp2EhVnWGPByU9gdubjpZgMV9bivrTajT9yTyBh"],
    ];
    for (const [prefix, address] of vectors) {
      assert.equal(encodeSs58Address(account, prefix), address);
      assert.deepEqual(decodeSs58Address(address, prefix), account);
    }
    const address42 = vectors[1][1];
    assert.equal(productAccountAddress(account), address42);
    assert.deepEqual(decodeSs58Address(address42), account);
    assert.throws(
      () => decodeSs58Address(address42, 0),
      /prefix does not match/,
    );
  },
);

testCodecs(
  "SS58 refuses malformed or noncanonical account addresses",
  ({ decodeSs58Address, encodeSs58Address }) => {
    assert.throws(() => encodeSs58Address(account.subarray(1), 42), /32 bytes/);
    for (const prefix of [-1, 1.5, 46, 47, 16384, 65536, Infinity, NaN]) {
      assert.throws(() => encodeSs58Address(account, prefix), /SS58 prefix/);
    }
    assert.throws(() => decodeSs58Address("0OIl"), /Base58/);
    assert.throws(() => decodeSs58Address("1".repeat(51)), /length/);
    assert.throws(() => decodeSs58Address("1"), /format/);
    assert.throws(
      () =>
        decodeSs58Address("5C4iA2und8WV6mbvTBYupm2eZwtxk3wCYUM2SFHXSyQuapGq"),
      /checksum/,
    );
    assert.throws(
      () =>
        decodeSs58Address("5bDMC15QAJ1Pj1Dn5K51LN6M9tU8xnTHJEZYtyrjJPnrhvXR"),
      /reserved SS58 prefix/,
    );
    assert.throws(
      () =>
        decodeSs58Address("Zp19T7aQGMkA5HpBnWvcufQ1BbmCjBgSCBpjcKHuCh8v9FLgR"),
      /noncanonical SS58 prefix/,
    );
  },
);
