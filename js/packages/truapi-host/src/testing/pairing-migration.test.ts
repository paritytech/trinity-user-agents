import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { createWasmRawCallbacks } from "../generated/host-callbacks-adapter.js";
import { createMockHost } from "../web/create-mock-host.js";
import { wasmIsBuilt } from "./require-wasm.js";
import { bundledStack } from "../../test/node/support/stack.mjs";

const wasm = new URL(
  "../../dist/wasm/testing/truapi_server_bg.wasm",
  import.meta.url,
);
const glue = new URL(
  "../../dist/wasm/testing/truapi_server.js",
  import.meta.url,
);
const fixtures = new URL(
  "../../../../../rust/crates/truapi/src/runtime/pairing_migration/fixtures/",
  import.meta.url,
);

const chainHashes = [
  "4349b00e54897e21196fd331015fc5be0f14e118beb0375ed2bb1793737bb57a",
  "4a2b5b737de1da59e209b0000a876ec2fa20035dc34fd292a848da32d255ad48",
  "8cfe6717dc4becfda2e13c488a1e2061ff2dfee96e7d031157f72d36716c0a22",
];
const externalPeer = Buffer.from(
  "c4754a07ba764637b83416b7c2833a421e9e88513f7f3d0b795afe69f1859126",
  "hex",
);

const artifactTest = wasmIsBuilt("testing/truapi_server_bg.wasm")
  ? test
  : test.skip;

artifactTest(
  "stages pairing credentials before canonical restore and cannot reopen after disconnect",
  async () => {
    const { initSync, WasmPairingHostRuntime } = await import(glue.href);
    initSync({ module: readFileSync(wasm) });
    const mock = createMockHost({
      servedChains: chainHashes.map((hash) => `0x${hash}`),
    });
    const runtime = await WasmPairingHostRuntime.create(
      {
        ...createWasmRawCallbacks(mock.callbacks),
        requestWorkerTransition() {},
      },
      {
        host: { name: "Pairing migration fixture", platform: "Cli" },
        stack: bundledStack("paseo-next-v2"),
        pairing: { deeplinkScheme: "polkadotapp" },
      },
    );
    const device = readFileSync(new URL("desktop-v2-device.scale", fixtures));
    const session = readFileSync(new URL("desktop-v2-session.scale", fixtures));
    try {
      const records = runtime.stageLegacyPairing(
        Buffer.from(chainHashes.join(""), "hex"),
        device,
        session,
        externalPeer,
      );
      expect(records).toHaveLength(1);
      const [[key, value]] = records;
      expect([...key]).toEqual([0]);
      await expect(runtime.activateStoredSession()).rejects.toBeDefined();
      await mock.callbacks.coreStorage.writeCoreStorage(
        { tag: "AuthSession" },
        value,
      );
      await runtime.activateStoredSession();
      expect(runtime.exportActivePairing()).toEqual(value);
      expect(mock.authStates().at(-1)?.tag).toBe("Connected");
      await runtime.resetSessionState();
      await expect(runtime.activateStoredSession()).rejects.toBeDefined();
      expect(runtime.exportActivePairing()).toBeUndefined();
    } finally {
      device.fill(0);
      session.fill(0);
      runtime.free();
    }
  },
);
