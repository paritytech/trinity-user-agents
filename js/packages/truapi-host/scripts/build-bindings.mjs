import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { build } from "esbuild";
import { generateBindingConverters } from "./generate-binding-converters.mjs";
import {
  access,
  cp,
  mkdir,
  readFile,
  readdir,
  rm,
  symlink,
  writeFile,
} from "node:fs/promises";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repositoryRoot = resolve(packageRoot, "../../..");
const revision = "2c2a72425a483abea187453542afd2b27e8bf2ca";
const repository = "https://github.com/VIDLG/uniffi-bindgen-react-native";
const patch = resolve(packageRoot, "scripts/patches/ubrn.patch");
const toolsRoot = resolve(
  process.env.TRUAPI_BINDGEN_TOOLS_DIR ??
    resolve(repositoryRoot, "target/tools"),
);
const typescript = fileURLToPath(import.meta.resolve("typescript/bin/tsc"));

async function exists(path) {
  return access(path).then(
    () => true,
    () => false,
  );
}

function run(command, args, options = {}) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(command, args, {
      cwd: packageRoot,
      stdio: "inherit",
      ...options,
    });
    child.once("error", reject);
    child.once("exit", (code, signal) => {
      if (code === 0) resolvePromise();
      else reject(new Error(`${command} failed: ${signal ?? code}`));
    });
  });
}

let toolchain;
export async function prepareToolchain() {
  if (toolchain) return toolchain;
  const patchHash = createHash("sha256")
    .update(await readFile(patch))
    .digest("hex")
    .slice(0, 12);
  const installation = resolve(toolsRoot, `ubrn-${revision}-${patchHash}`);
  const source = resolve(installation, "source");
  const executable = resolve(installation, "bin/uniffi-bindgen-react-native");
  const patched = resolve(installation, "patched");
  if (!(await exists(patched))) {
    await rm(source, { recursive: true, force: true });
    await mkdir(source, { recursive: true });
    await run("git", ["init", source]);
    await run("git", [
      "-C",
      source,
      "fetch",
      "--depth",
      "1",
      repository,
      revision,
    ]);
    await run("git", ["-C", source, "checkout", "--detach", "FETCH_HEAD"]);
    await run("git", ["-C", source, "apply", patch]);
    await writeFile(patched, `${revision}\n${patchHash}\n`);
  }
  if (!(await exists(executable))) {
    await run(
      "cargo",
      [
        "+stable",
        "install",
        "--locked",
        "--path",
        resolve(source, "crates/ubrn_cli"),
        "--root",
        installation,
      ],
      {
        env: { ...process.env, CARGO_TARGET_DIR: resolve(toolsRoot, "build") },
      },
    );
  }
  let wasmBindgen = process.env.UBRN_WASM_BINDGEN;
  if (!wasmBindgen) {
    const lock = await readFile(resolve(repositoryRoot, "Cargo.lock"), "utf8");
    const version = lock.match(
      /\[\[package\]\]\nname = "wasm-bindgen"\nversion = "([^"]+)"/,
    )?.[1];
    if (!version) throw new Error("Cargo.lock does not contain wasm-bindgen");
    const installation = resolve(toolsRoot, `wasm-bindgen-${version}`);
    wasmBindgen = resolve(installation, "bin/wasm-bindgen");
    if (!(await exists(wasmBindgen))) {
      await run(
        "cargo",
        [
          "+stable",
          "install",
          "wasm-bindgen-cli",
          "--version",
          version,
          "--locked",
          "--root",
          installation,
        ],
        {
          env: {
            ...process.env,
            CARGO_TARGET_DIR: resolve(toolsRoot, "build"),
          },
        },
      );
    }
  }
  toolchain = { executable, source, wasmBindgen };
  return toolchain;
}

async function linkSources(bundle) {
  const source = resolve(packageRoot, "src/wasm", bundle);
  const output = resolve(packageRoot, "dist/wasm", bundle);
  await rm(source, { recursive: true, force: true });
  await mkdir(dirname(source), { recursive: true });
  await symlink(
    process.platform === "win32" ? output : relative(dirname(source), output),
    source,
    "junction",
  );
}

export async function buildBindings(bundle, profile, env) {
  const { executable, source, wasmBindgen } = await prepareToolchain();
  const generated = resolve(
    repositoryRoot,
    "target/uniffi/truapi-host",
    bundle,
  );
  const declarations = resolve(generated, "types");
  const output = resolve(packageRoot, "dist/wasm", bundle);
  await rm(generated, { recursive: true, force: true });
  const args = ["build", "wasm2", "--config", `ubrn.${bundle}.config.yaml`];
  if (profile !== "dev") args.push("--release");
  await run(executable, args, {
    env: {
      ...process.env,
      ...env,
      ...(profile === "profiling"
        ? {
            CARGO_PROFILE_RELEASE_DEBUG: "2",
            CARGO_PROFILE_RELEASE_STRIP: "none",
          }
        : {}),
      UBRN_WASM_BINDGEN: wasmBindgen,
    },
  });
  await symlink(
    resolve(repositoryRoot, "node_modules"),
    resolve(generated, "node_modules"),
    "junction",
  );
  await writeFile(
    resolve(generated, "tsconfig.json"),
    JSON.stringify({
      extends: resolve(packageRoot, "tsconfig.bindings.json"),
      compilerOptions: { rootDir: ".", outDir: "types" },
      include: ["*.ts"],
    }),
  );
  await run(process.execPath, [typescript, "-b", "../truapi"]);
  await run(process.execPath, [
    typescript,
    "-p",
    resolve(generated, "tsconfig.json"),
  ]);
  await rm(output, { recursive: true, force: true });
  await mkdir(output, { recursive: true });
  const namespaces = (await readdir(generated)).filter(
    (file) =>
      file.endsWith(".ts") &&
      !file.endsWith(".d.ts") &&
      !file.endsWith("-ffi.ts"),
  );
  await build({
    entryPoints: namespaces.map((file) => resolve(generated, file)),
    outdir: output,
    bundle: true,
    splitting: true,
    format: "esm",
    platform: "neutral",
    packages: "external",
    alias: {
      "@ubjs/core": resolve(source, "typescript/src/index.ts"),
      "@ubjs/wasm": resolve(source, "runtimes/wasm/browser/src/index.ts"),
    },
    target: "es2022",
  });
  await cp(resolve(generated, "truapi.wasm"), resolve(output, "truapi.wasm"));
  await cp(declarations, output, { recursive: true });
  await linkSources(bundle);
  if (bundle === "web")
    await generateBindingConverters(resolve(generated, "truapi.ts"));
  const licenseDirectory = resolve(output, "licenses/ubrn");
  await mkdir(licenseDirectory, { recursive: true });
  await cp(resolve(source, "LICENSE"), resolve(licenseDirectory, "LICENSE"));
  await cp(
    resolve(source, "typescript/src/objects.ts"),
    resolve(licenseDirectory, "objects.ts.txt"),
  );
  await cp(
    resolve(source, "runtimes/wasm/core/src/module.ts"),
    resolve(licenseDirectory, "module.ts.txt"),
  );
  await writeFile(
    resolve(licenseDirectory, "SOURCE.txt"),
    `uniffi-bindgen-react-native\n${repository}/tree/${revision}\n` +
      "Licensed under MPL-2.0. The modified sources are included as objects.ts.txt and module.ts.txt beside this file.\n",
  );
  return resolve(output, "truapi.wasm");
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const bundles = process.argv.includes("--web-only")
    ? ["web"]
    : ["web", "testing"];
  if (process.argv.includes("--if-missing")) {
    const files = bundles.flatMap((bundle) => [
      ...[
        "truapi.wasm",
        "index.js",
        "truapi.js",
        "truapi_verifiable.js",
        "truapi_verifiable_bg.wasm",
      ].map((file) => resolve(packageRoot, "dist/wasm", bundle, file)),
      ...["index.d.ts", "truapi.d.ts"].map((file) =>
        resolve(packageRoot, "dist/wasm", bundle, file),
      ),
    ]);
    if ((await Promise.all(files.map(exists))).every(Boolean)) {
      for (const bundle of bundles) await linkSources(bundle);
      process.exit(0);
    }
  }
  const { buildHostWasm } = await import("./build-wasm.mjs");
  await buildHostWasm(bundles);
}
