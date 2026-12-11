#!/usr/bin/env node
import { execFile } from "node:child_process";
import { buildBindings, reuseBindings } from "./build-bindings.mjs";
import { prepareWasmOpt } from "./install-wasm-opt.mjs";
import { createHash } from "node:crypto";
import { cp, readFile, rm, writeFile } from "node:fs/promises";
import { delimiter, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import {
  brotliCompress,
  brotliDecompress,
  constants as zlibConstants,
  gzip,
  gunzip,
} from "node:zlib";

const execFileAsync = promisify(execFile);
const brotliCompressAsync = promisify(brotliCompress);
const brotliDecompressAsync = promisify(brotliDecompress);
const gzipAsync = promisify(gzip);
const gunzipAsync = promisify(gunzip);
const __dirname = dirname(fileURLToPath(import.meta.url));
const pkgRoot = resolve(__dirname, "..");
const repoRoot = resolve(pkgRoot, "../../..");
const wasmProfile = process.env.TRUAPI_WASM_PROFILE ?? "release";

function args(crate, outName, target, outDir, features = []) {
  const command = [
    "build",
    "--target",
    target,
    "--out-dir",
    outDir,
    "--out-name",
    outName,
  ];
  if (wasmProfile === "dev") {
    command.push("--dev");
  } else if (wasmProfile === "profiling") {
    command.push("--profiling");
  } else if (wasmProfile !== "release") {
    throw new Error(
      `Unsupported TRUAPI_WASM_PROFILE=${wasmProfile}; expected release, dev, or profiling`,
    );
  }
  command.push(
    resolve(repoRoot, "rust/crates", crate),
    "--no-default-features",
  );
  if (features.length > 0) {
    command.push("--features", features.join(","));
  }
  return command;
}

function formatBytes(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  const kib = bytes / 1024;
  if (kib < 1024) return `${kib.toFixed(1)} KiB`;
  return `${(kib / 1024).toFixed(2)} MiB`;
}

function readVarUint(bytes, cursor) {
  let result = 0;
  let shift = 0;
  let position = cursor;
  while (position < bytes.length) {
    const byte = bytes[position];
    result += (byte & 0x7f) * 2 ** shift;
    position += 1;
    if ((byte & 0x80) === 0) {
      return [result, position];
    }
    shift += 7;
  }
  throw new Error("unterminated wasm varuint");
}

function readCustomSectionNames(bytes) {
  if (
    bytes.length < 8 ||
    bytes[0] !== 0x00 ||
    bytes[1] !== 0x61 ||
    bytes[2] !== 0x73 ||
    bytes[3] !== 0x6d
  ) {
    throw new Error("generated file is not a wasm module");
  }

  const names = [];
  let offset = 8;
  while (offset < bytes.length) {
    const sectionId = bytes[offset];
    offset += 1;
    const [sectionSize, payloadStart] = readVarUint(bytes, offset);
    const payloadEnd = payloadStart + sectionSize;
    if (payloadEnd > bytes.length) {
      throw new Error("wasm section extends past end of file");
    }
    if (sectionId === 0) {
      const [nameLength, nameStart] = readVarUint(bytes, payloadStart);
      const nameEnd = nameStart + nameLength;
      if (nameEnd > payloadEnd) {
        throw new Error("wasm custom section name extends past section end");
      }
      names.push(
        Buffer.from(bytes.subarray(nameStart, nameEnd)).toString("utf8"),
      );
    }
    offset = payloadEnd;
  }
  return names;
}

async function optimizeReleaseWasm(executable, wasmPath) {
  if (wasmProfile !== "release") return;
  await execFileAsync(executable, [
    wasmPath,
    "-o",
    wasmPath,
    "-Oz",
    "--one-caller-inline-max-function-size",
    "0",
    "--enable-bulk-memory",
    "--enable-nontrapping-float-to-int",
    "--enable-reference-types",
    "--enable-sign-ext",
    "--strip-debug",
    "--strip-dwarf",
    "--strip-producers",
  ]);
}

async function validateReleaseWasm(wasmPath) {
  if (wasmProfile !== "release") return;

  const wasm = await readFile(wasmPath);
  const customSections = readCustomSectionNames(wasm);
  const forbidden = customSections.filter(
    (name) =>
      name === "name" || name === "producers" || name.startsWith(".debug"),
  );
  if (forbidden.length > 0) {
    throw new Error(
      `release wasm retained debug/metadata custom sections: ${forbidden.join(", ")}`,
    );
  }
}

async function writeCompressedSidecars(wasmPath) {
  if (wasmProfile !== "release") return;

  const wasm = await readFile(wasmPath);
  const gzipBytes = await gzipAsync(wasm, { level: 9 });
  const brotliBytes = await brotliCompressAsync(wasm, {
    params: {
      [zlibConstants.BROTLI_PARAM_QUALITY]: 11,
    },
  });

  await writeFile(`${wasmPath}.gz`, gzipBytes);
  await writeFile(`${wasmPath}.br`, brotliBytes);

  const [gzipRoundTrip, brotliRoundTrip] = await Promise.all([
    gunzipAsync(gzipBytes),
    brotliDecompressAsync(brotliBytes),
  ]);
  if (!gzipRoundTrip.equals(wasm) || !brotliRoundTrip.equals(wasm)) {
    throw new Error("compressed wasm sidecar round-trip validation failed");
  }

  process.stdout.write(
    [
      `wasm size: ${formatBytes(wasm.length)}`,
      `gzip: ${formatBytes(gzipBytes.length)}`,
      `brotli: ${formatBytes(brotliBytes.length)}`,
    ].join(" | ") + "\n",
  );
}

async function build(crate, outName, target, subdir, features = [], env = {}) {
  const outDir = resolve(pkgRoot, "dist/wasm", subdir);
  process.stdout.write(
    `wasm-pack build ${crate} --target ${target} --${wasmProfile}${
      features.length > 0 ? ` --features ${features.join(",")}` : ""
    } → ${outDir}\n`,
  );
  try {
    await execFileAsync(
      "wasm-pack",
      args(crate, outName, target, outDir, features),
      {
        cwd: repoRoot,
        env: { ...process.env, ...env },
      },
    );
  } catch (err) {
    if (err?.code === "ENOENT") {
      console.error(
        "wasm-pack is required. Install it with `cargo install wasm-pack --version 0.14.0 --locked` " +
          "or see https://rustwasm.github.io/wasm-pack/installer/",
      );
      process.exit(1);
    }
    throw err;
  }
  // wasm-pack writes a nested `.gitignore: *`; the repo-level ignore already
  // owns generated WASM outputs.
  await rm(resolve(outDir, ".gitignore"), { force: true });
  // The `package.json` wasm-pack writes declares no module type, so Node would
  // read the ES module glue beside it as CommonJS.
  const manifestPath = resolve(outDir, "package.json");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  await writeFile(
    manifestPath,
    `${JSON.stringify({ ...manifest, type: "module" }, null, 2)}\n`,
  );
  const wasmPath = resolve(outDir, `${outName}_bg.wasm`);
  await Promise.all([
    rm(`${wasmPath}.br`, { force: true }),
    rm(`${wasmPath}.gz`, { force: true }),
  ]);
  await validateReleaseWasm(wasmPath);
  await writeCompressedSidecars(wasmPath);
  return wasmPath;
}

export async function buildHostWasm(bundles = ["web", "testing"]) {
  const wasmOpt =
    wasmProfile === "release"
      ? await prepareWasmOpt(
          resolve(
            process.env.TRUAPI_BINDGEN_TOOLS_DIR ??
              resolve(repoRoot, "target/tools"),
          ),
        )
      : undefined;
  const optimizerEnvironment = wasmOpt
    ? { PATH: `${dirname(wasmOpt)}${delimiter}${process.env.PATH ?? ""}` }
    : {};
  const verifiableStage = resolve(pkgRoot, "dist/wasm/.verifiable");
  const verifiableWasm = await build(
    "truapi-verifiable",
    "truapi_verifiable",
    "web",
    ".verifiable",
    [],
    optimizerEnvironment,
  );
  const env = {
    TRUAPI_VERIFIABLE_SHA256: createHash("sha256")
      .update(await readFile(verifiableWasm))
      .digest("hex"),
  };
  const verifiableFiles = [
    "truapi_verifiable.js",
    "truapi_verifiable_bg.wasm",
    ...(wasmProfile === "release"
      ? ["truapi_verifiable_bg.wasm.br", "truapi_verifiable_bg.wasm.gz"]
      : []),
  ];
  for (const bundle of bundles) {
    const wasm = await buildBindings(bundle, wasmProfile, env);
    await optimizeReleaseWasm(wasmOpt, wasm);
    await validateReleaseWasm(wasm);
    await writeCompressedSidecars(wasm);
    for (const file of verifiableFiles) {
      await cp(
        resolve(verifiableStage, file),
        resolve(pkgRoot, "dist/wasm", bundle, file),
      );
    }
  }
  await rm(verifiableStage, { recursive: true, force: true });
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const bundles = process.argv.includes("--web-only")
    ? ["web"]
    : ["web", "testing"];
  if (
    !process.argv.includes("--if-missing") ||
    !(await reuseBindings(bundles))
  ) {
    await buildHostWasm(bundles);
  }
}
