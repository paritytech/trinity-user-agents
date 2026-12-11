// The browser core does not link `verifiable`: it fetches the module from
// `truapi_verifiable_bg.wasm` beside its own files and checks it against the hash `make wasm`
// compiled in. A wrong path or a stale copy still builds and loads, and fails
// only on the first ring-VRF call, which no product call reaches here without a
// chain. So this checks each bundle's layout and pin, and drives the testing
// core's own load through its test-host export.
import { describe, expect, it } from "bun:test";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";

import { loadTestingCore } from "./core-loader.js";
import { wasmArtifact, wasmIsBuilt } from "./require-wasm.js";

const suite = wasmIsBuilt("testing/index.js", "testing/truapi_verifiable.js")
  ? describe
  : describe.skip;

const bundles = ["web", "testing"];

const layoutSuite = wasmIsBuilt(
  ...bundles.flatMap((bundle) => [
    `${bundle}/truapi.wasm`,
    `${bundle}/truapi_verifiable_bg.wasm`,
  ]),
)
  ? describe
  : describe.skip;

suite("verifiable module", () => {
  it("loads beside the testing core and derives the member it derives directly", async () => {
    const core = await loadTestingCore();
    const verifiable: typeof import("../wasm/testing/truapi_verifiable.js") =
      await import(
        pathToFileURL(wasmArtifact("testing/truapi_verifiable.js")).href
      );
    await verifiable.default({
      module_or_path: readFileSync(
        wasmArtifact("testing/truapi_verifiable_bg.wasm"),
      ),
    });
    const entropy = new Uint8Array(32).fill(4);

    // `member` answers a SCALE `Result<[u8; 32], String>`: `0x00`, then the key.
    const direct = verifiable.member(entropy);
    expect(direct[0]).toBe(0);
    expect(await core.ringVrfMember(entropy)).toEqual(direct.subarray(1));
  });
});

layoutSuite("verifiable module in each bundle", () => {
  for (const bundle of bundles) {
    it(`${bundle}: the core pins the module shipped beside it`, () => {
      const digest = createHash("sha256")
        .update(
          readFileSync(wasmArtifact(`${bundle}/truapi_verifiable_bg.wasm`)),
        )
        .digest("hex");
      const core = readFileSync(wasmArtifact(`${bundle}/truapi.wasm`));
      expect(core.includes(digest)).toBe(true);
    });

    it(`${bundle}: the core's loader resolves to the module`, () => {
      const loader = fileURLToPath(
        new URL(
          bundle === "web"
            ? "../../dist/core-loader.js"
            : "../../dist/testing/core-loader.js",
          import.meta.url,
        ),
      );
      const source = readFileSync(loader, "utf8");
      const targets = [
        ...source.matchAll(/new URL\("([^"]+)", import\.meta\.url\)/g),
      ]
        .filter(([, relative]) => relative.includes("truapi_verifiable"))
        .map(([, relative]) =>
          fileURLToPath(new URL(relative, pathToFileURL(loader))),
        );
      expect(targets).toEqual([
        wasmArtifact(`${bundle}/truapi_verifiable_bg.wasm`),
        wasmArtifact(`${bundle}/truapi_verifiable.js`),
      ]);
      expect(targets.every((target) => existsSync(target))).toBe(true);
    });
  }
});
