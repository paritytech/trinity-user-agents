import { spawn } from "node:child_process";
import { cp, mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { build } from "esbuild";
import { prepareToolchain } from "./build-bindings.mjs";

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repositoryRoot = resolve(packageRoot, "../../..");
const output = resolve(repositoryRoot, "target/uniffi/crypto-vectors");
const generated = resolve(output, "generated");

function run(command, args, capture = false) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(command, args, {
      cwd: repositoryRoot,
      stdio: ["ignore", capture ? "pipe" : "inherit", "inherit"],
    });
    let stdout = "";
    child.stdout?.setEncoding("utf8");
    child.stdout?.on("data", (data) => {
      stdout += data;
    });
    child.once("error", reject);
    child.once("exit", (code, signal) => {
      if (code === 0) resolvePromise(stdout);
      else reject(new Error(`${command} failed: ${signal ?? code}`));
    });
  });
}

const toolchain = await prepareToolchain();
const messages = await run(
  "cargo",
  [
    "+stable",
    "rustc",
    "--locked",
    "-p",
    "truapi-crypto-vectors",
    "--lib",
    "--target",
    "wasm32-unknown-unknown",
    "--message-format=json-render-diagnostics",
    "--",
    "-C",
    "link-arg=--export-table",
    "-C",
    "link-arg=--growable-table",
  ],
  true,
);
const artifact = messages
  .trim()
  .split("\n")
  .map((message) => JSON.parse(message))
  .find(
    (message) =>
      message.reason === "compiler-artifact" &&
      message.target.name === "truapi_crypto_vectors",
  )
  ?.filenames.find((filename) => filename.endsWith(".wasm"));
if (!artifact) throw new Error("Cargo did not emit the crypto vectors WASM");
await rm(output, { recursive: true, force: true });
await mkdir(generated, { recursive: true });
const raw = resolve(output, "truapi_crypto_vectors.wasm");
await cp(artifact, raw);
await run(toolchain.executable, [
  "generate",
  "wasm2",
  "bindings",
  "--library",
  "--no-format",
  "--ts-dir",
  generated,
  "--config",
  resolve(packageRoot, "bindings.toml"),
  raw,
]);
const module = await WebAssembly.compile(await readFile(raw));
if (
  WebAssembly.Module.imports(module).some(
    (entry) => entry.module === "__wbindgen_placeholder__",
  )
) {
  await run(toolchain.wasmBindgen, [
    raw,
    "--target",
    "bundler",
    "--keep-lld-exports",
    "--omit-default-module-path",
    "--out-dir",
    generated,
    "--out-name",
    "truapi_crypto_vectors",
  ]);
  await rename(
    resolve(generated, "truapi_crypto_vectors_bg.wasm"),
    resolve(generated, "truapi_crypto_vectors.wasm"),
  );
  for (const extension of ["js", "d.ts"]) {
    await rm(resolve(generated, `truapi_crypto_vectors.${extension}`));
  }
  await cp(
    resolve(toolchain.source, "crates/ubrn_common/src/templates/glue.d.ts"),
    resolve(generated, "truapi_crypto_vectors_bg.d.ts"),
  );
} else {
  await cp(raw, resolve(generated, "truapi_crypto_vectors.wasm"));
}
await writeFile(resolve(generated, "package.json"), '{"type":"module"}\n');
await build({
  entryPoints: [resolve(generated, "index.ts")],
  outdir: generated,
  bundle: true,
  format: "esm",
  platform: "neutral",
  packages: "external",
  alias: {
    "@ubjs/core": resolve(toolchain.source, "typescript/src/index.ts"),
    "@ubjs/wasm": resolve(
      toolchain.source,
      "runtimes/wasm/browser/src/index.ts",
    ),
  },
  target: "es2022",
});
const bindings = await import(pathToFileURL(resolve(generated, "index.js")));
await bindings.uniffiInitAsync(
  await readFile(resolve(generated, "truapi_crypto_vectors.wasm")),
);
for (const name of [
  "productAccountAndEntropyVectorsMatchMobile",
  "pairingDeeplinkTopicAndScaleVectorsMatchMobile",
  "x25519Chacha20Poly1305VectorsRoundTrip",
  "sessionCryptoAndStatementProofVectorsRoundTrip",
  "coreStorageDescriptorsAreStrictAndStable",
]) {
  bindings[name]();
  console.log(`PASS ${name}`);
}
