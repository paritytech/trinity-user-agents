import { describe, expect, it } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// The worker names the wasm glue in a literal import so bundlers resolve it
// statically and emit it alongside `truapi.wasm`. Hidden behind a
// variable or `@vite-ignore` the import leaves the module graph, every bundler
// silently omits both files, and the failure only surfaces when a host's worker
// tries to instantiate the core. These assertions run against the compiled
// output because that is what a consuming bundler reads.

const packageRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const workerEntry = join(packageRoot, "dist/core-loader.js");
const GLUE_SPECIFIER = "./wasm/web/index.js";
const gluePath = join(packageRoot, "dist", GLUE_SPECIFIER);

const GLUE_EXPORTS = [
  "uniffiInitAsync",
  "PairingHostRuntime",
  "ProductExecution",
  "setLogLevel",
] as const;

describe("worker wasm import", () => {
  it("names the glue in a statically analysable import", () => {
    expect(
      existsSync(workerEntry),
      `${workerEntry} is missing; run \`npm run build\` first`,
    ).toBe(true);
    const compiled = readFileSync(workerEntry, "utf8");

    expect(compiled).toContain(`import("${GLUE_SPECIFIER}")`);
    expect(compiled).toContain(
      'new URL("./wasm/web/truapi.wasm", import.meta.url)',
    );
  });

  // `make wasm` is a local step, so CI reaches here without the artifact. Skip
  // visibly rather than returning early: a silent `return` reports as a pass
  // and hides that the assertions never ran.
  it.skipIf(!existsSync(gluePath))(
    "resolves that specifier against a glue exporting the surface the worker uses",
    async () => {
      const glue: Record<string, unknown> = await import(
        pathToFileURL(gluePath).href
      );

      for (const name of GLUE_EXPORTS) {
        expect(typeof glue[name], `glue must export \`${name}\``).toBe(
          "function",
        );
      }
    },
  );
});
