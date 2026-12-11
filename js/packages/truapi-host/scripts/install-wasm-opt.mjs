import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { access, mkdir, rename, rm, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const version = "117";
const archives = {
  "linux-x64": [
    "x86_64-linux",
    "3dc677006555b355ea2da5e82602065a161d5e83eaefd3f759afa00b96e83212",
  ],
  "linux-arm64": [
    "aarch64-linux",
    "ad560204426015a815faa45693c83bef7d58677d38a39422c272a30ba4b6da2a",
  ],
  "darwin-x64": [
    "x86_64-macos",
    "c0be7b448888f2c851a853ca19299b09d42cac8c3090c716d14cc8ec3c0ac849",
  ],
  "darwin-arm64": [
    "arm64-macos",
    "f2d962ff294b38ea3cfbbae8f6c728089d9375a57bac9a1880eb86779d6d3a84",
  ],
  "win32-x64": [
    "x86_64-windows",
    "b09f260176483bd30194303ccb15ac81c2247e4e566894f9d931e4313cb36d58",
  ],
};

export async function prepareWasmOpt(toolsRoot) {
  const archive = archives[`${process.platform}-${process.arch}`];
  if (!archive)
    throw new Error(`Binaryen ${version} has no build for this platform`);
  const [target, checksum] = archive;
  const installation = resolve(toolsRoot, `binaryen-${version}-${target}`);
  const executableName =
    process.platform === "win32" ? "wasm-opt.exe" : "wasm-opt";
  const executable = resolve(installation, "bin", executableName);
  if (
    await access(executable).then(
      () => true,
      () => false,
    )
  )
    return executable;
  const url = `https://github.com/WebAssembly/binaryen/releases/download/version_${version}/binaryen-version_${version}-${target}.tar.gz`;
  const response = await fetch(url);
  if (!response.ok)
    throw new Error(`Failed to download Binaryen: ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  if (createHash("sha256").update(bytes).digest("hex") !== checksum)
    throw new Error("Binaryen archive checksum does not match");
  const stage = `${installation}.staging`;
  await rm(stage, { recursive: true, force: true });
  await mkdir(stage, { recursive: true });
  const archivePath = resolve(stage, "binaryen.tar.gz");
  await writeFile(archivePath, bytes);
  await execFileAsync("tar", [
    "-xzf",
    archivePath,
    "-C",
    stage,
    "--strip-components=1",
  ]);
  await rm(archivePath);
  await rename(stage, installation);
  return executable;
}
