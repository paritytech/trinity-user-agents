import { spawn } from "node:child_process";
import { build } from "esbuild";
import { access, cp, mkdir, rm, symlink } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repositoryRoot = resolve(packageRoot, "../../..");
const revision = "2c2a72425a483abea187453542afd2b27e8bf2ca";
const toolsRoot = resolve(
  process.env.TRUAPI_BINDGEN_TOOLS_DIR ??
    resolve(repositoryRoot, "target/tools"),
);
const installation = resolve(toolsRoot, `ubrn-${revision}`);
const executable = resolve(installation, "bin/uniffi-bindgen-react-native");
const generated = resolve(repositoryRoot, "target/uniffi/truapi-host");
const declarations = resolve(generated, "types");
const sourceDeclarations = resolve(packageRoot, "src/wasm/bindings");
const output = resolve(packageRoot, "dist/wasm/bindings");
const typescript = fileURLToPath(import.meta.resolve("typescript/bin/tsc"));

if (process.argv.includes("--if-missing")) {
  const present = await Promise.all(
    [
      resolve(output, "truapi.wasm"),
      resolve(output, "index.js"),
      resolve(output, "truapi.js"),
      resolve(sourceDeclarations, "index.d.ts"),
      resolve(sourceDeclarations, "truapi.d.ts"),
    ].map((file) =>
      access(file).then(
        () => true,
        () => false,
      ),
    ),
  );
  if (present.every(Boolean)) process.exit(0);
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

try {
  await access(executable);
} catch {
  await run(
    "cargo",
    [
      "install",
      "--git",
      "https://github.com/VIDLG/uniffi-bindgen-react-native",
      "--rev",
      revision,
      "--locked",
      "--root",
      installation,
      "uniffi-bindgen-react-native",
    ],
    {
      env: { ...process.env, CARGO_TARGET_DIR: resolve(toolsRoot, "build") },
    },
  );
}

await rm(generated, { recursive: true, force: true });
await run(executable, [
  "build",
  "wasm2",
  "--config",
  "ubrn.config.yaml",
  "--release",
]);
await symlink(
  resolve(repositoryRoot, "node_modules"),
  resolve(generated, "node_modules"),
  "junction",
);
await run(process.execPath, [typescript, "-b", "../truapi"]);
await run(process.execPath, [typescript, "-p", "tsconfig.bindings.json"]);
await rm(output, { recursive: true, force: true });
await mkdir(output, { recursive: true });
await build({
  entryPoints: [
    resolve(generated, "index.ts"),
    resolve(generated, "truapi.ts"),
  ],
  outdir: output,
  bundle: true,
  splitting: true,
  format: "esm",
  platform: "neutral",
  packages: "external",
  target: "es2022",
});
await cp(resolve(generated, "truapi.wasm"), resolve(output, "truapi.wasm"));
await rm(sourceDeclarations, { recursive: true, force: true });
await cp(declarations, sourceDeclarations, { recursive: true });
await cp(declarations, output, { recursive: true });
