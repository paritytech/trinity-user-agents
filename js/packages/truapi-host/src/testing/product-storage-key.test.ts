import { describe, expect, it } from "bun:test";
import { asProductId } from "@parity/truapi";
import { testStackConfiguration } from "../host-configuration.js";
import { loadTestingCore } from "./core-loader.js";

import {
  coreProductStorageKey,
  mockTestStack,
} from "../web/create-mock-host.js";
import { wasmIsBuilt } from "./require-wasm.js";

const suite = wasmIsBuilt("testing/index.js") ? describe : describe.skip;

async function productStorageKey(
  productId: string,
  key: string,
): Promise<string> {
  return (await loadTestingCore()).productStorageKey(
    asProductId(productId),
    key,
  );
}

suite("the key a seeded product storage entry is stored under", () => {
  it("is the key the core reads that entry by", async () => {
    // The format is the host callback ABI, so a seed that rebuilt it any other
    // way would land where the core never looks.
    expect(await productStorageKey("localhost:5173", "browse:labels")).toBe(
      "truapi:product-storage:v1:14:localhost:5173:browse:labels",
    );
  });

  it("reads back as the product's own key", async () => {
    const stored = await productStorageKey("calc.dot", "mykey");
    expect(coreProductStorageKey(stored)).toBe("mykey");
  });

  it("refuses a product id the core would refuse", async () => {
    await expect(productStorageKey("", "mykey")).rejects.toThrow(
      "product_id must not be empty",
    );
  });

  it("names the product as the host's stack serves it", async () => {
    // On the mock stack the name `calc.dot` is the product `calc.paseo`, and
    // the core reads its storage by that id, so a seed keyed by the id as
    // written would land where the product never looks.
    const { testStackServedProductId } = await loadTestingCore();
    const onDot = {
      ...mockTestStack(),
      tld: "dot",
      reservedValues: { allowed: true },
    };
    expect([
      testStackServedProductId(
        testStackConfiguration(mockTestStack()),
        asProductId("calc.dot"),
      ),
      testStackServedProductId(
        testStackConfiguration(mockTestStack()),
        asProductId("localhost:5173"),
      ),
      testStackServedProductId(
        testStackConfiguration(onDot),
        asProductId("calc.dot"),
      ),
    ]).toEqual(["calc.paseo", "localhost:5173", "calc.dot"]);
    expect(() =>
      testStackServedProductId(
        testStackConfiguration(mockTestStack()),
        asProductId("calc.testnet"),
      ),
    ).toThrow(
      expect.objectContaining({
        inner: {
          reason: "the paseo stack serves no product under the id calc.testnet",
        },
      }),
    );
  });
});
