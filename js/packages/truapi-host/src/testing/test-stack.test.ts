import { loadTestingCore } from "./core-loader.js";
import { createPairingHost } from "../host-runtime.js";
import { createHostCallbackBridge } from "../generated/host-callbacks-adapter.js";
// A test host builds its stack from parts, on its own path through the core's
// config reader. This holds that path to the host's reserved values, against
// the testing bundle, the only one that reads `testStack`.
import { describe, expect, it } from "bun:test";

import {
  createMockHost,
  mockRuntimeConfig,
  mockTestStack,
  type TestStack,
} from "../web/create-mock-host.js";
import { wasmIsBuilt } from "./require-wasm.js";

const suite = wasmIsBuilt("testing/truapi.wasm") ? describe : describe.skip;

suite("test stack against the real core", () => {
  it("holds a test stack to the host's reserved values", async () => {
    const bindings = await loadTestingCore();
    const { productId: _productId, ...hostConfig } = mockRuntimeConfig();
    const starting = (testStack: TestStack) =>
      createPairingHost(
        bindings,
        createHostCallbackBridge(createMockHost().callbacks),
        { ...hostConfig, testStack },
        { requestWorkerTransition: () => {} },
      );
    const onDot = { ...mockTestStack(), tld: "dot" };

    await expect(starting(onDot)).rejects.toThrow(
      "stack uses the reserved tld dot",
    );
    await expect(
      starting({ ...onDot, reservedValues: { allowed: true } }),
    ).resolves.toBeDefined();
    await expect(
      starting({
        ...mockTestStack(),
        reservedValues: { extraTlds: ["paseo"] },
      }),
    ).rejects.toThrow("stack uses the reserved tld paseo");
    await expect(
      starting({ ...onDot, allowsReservedValues: true } as TestStack),
    ).rejects.toThrow(
      "runtimeConfig.testStack.allowsReservedValues is not a field; runtimeConfig.testStack takes id, generation, network, tld, relay, assetHub, people, bulletin, reservedValues",
    );
  });
});
