import { build } from "esbuild";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const sdk = resolve(root, "js/packages/truapi/src");

await build({
  absWorkingDir: root,
  entryPoints: ["js/quickjs-worker/bootstrap.js"],
  outfile: "rust/crates/truapi/src/generated/quickjs_bootstrap.js",
  bundle: true,
  format: "esm",
  banner: { js: "(async () => {" },
  footer: { js: "})();" },
  platform: "neutral",
  mainFields: ["module", "main"],
  alias: {
    "@parity/truapi": resolve(sdk, "index.ts"),
  },
  inject: ["js/quickjs-worker/sdk-globals.js"],
  define: { "process.env.NODE_ENV": '"production"' },
  drop: ["console"],
  minify: true,
  legalComments: "inline",
});
