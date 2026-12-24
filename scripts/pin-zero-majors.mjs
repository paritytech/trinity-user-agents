#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

/**
 * Releases the breaking changes of a package below 1.0 as its next minor
 * version. Run after `changeset version`, which moves such a package to 1.0.0:
 * the package gets `0.<minor + 1>.0` of the version committed at HEAD instead,
 * in its manifest and changelog heading, and in the ranges and changelog
 * entries of the packages that depend on it.
 */

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const packagesRoot = join(repoRoot, "js/packages");
const dependencyFields = [
  "dependencies",
  "devDependencies",
  "peerDependencies",
  "optionalDependencies",
];

const packages = readdirSync(packagesRoot)
  .map((entry) => join(packagesRoot, entry))
  .map((dir) => ({
    manifestPath: join(dir, "package.json"),
    changelogPath: join(dir, "CHANGELOG.md"),
  }))
  .filter(({ manifestPath }) => existsSync(manifestPath))
  .map((paths) => ({
    ...paths,
    manifest: JSON.parse(readFileSync(paths.manifestPath, "utf8")),
  }));

const nextMinorVersions = new Map();
for (const { manifestPath, manifest } of packages) {
  if (manifest.version !== "1.0.0") continue;
  const [major, minor] = readHeadVersion(manifestPath).split(".").map(Number);
  if (major === 0) nextMinorVersions.set(manifest.name, `0.${minor + 1}.0`);
}

for (const { manifestPath, changelogPath, manifest } of packages) {
  const ownVersion = nextMinorVersions.get(manifest.name);
  let hasManifestEdit = false;
  if (ownVersion) {
    manifest.version = ownVersion;
    hasManifestEdit = true;
  }
  for (const field of dependencyFields) {
    for (const [name, range] of Object.entries(manifest[field] ?? {})) {
      const version = nextMinorVersions.get(name);
      if (version && range === "^1.0.0") {
        manifest[field][name] = `^${version}`;
        hasManifestEdit = true;
      }
    }
  }
  if (hasManifestEdit) {
    writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
  }

  if (!existsSync(changelogPath)) continue;
  const changelog = readFileSync(changelogPath, "utf8");
  let nextChangelog = ownVersion
    ? changelog.replace(/^## 1\.0\.0$/m, `## ${ownVersion}`)
    : changelog;
  for (const [name, version] of nextMinorVersions) {
    nextChangelog = nextChangelog.replaceAll(
      `${name}@1.0.0\n`,
      `${name}@${version}\n`,
    );
  }
  if (nextChangelog !== changelog) {
    writeFileSync(changelogPath, nextChangelog);
  }
}

for (const [name, version] of nextMinorVersions) {
  console.log(`pin-zero-majors: ${name} 1.0.0 -> ${version}`);
}

function readHeadVersion(manifestPath) {
  const headManifest = execFileSync(
    "git",
    ["show", `HEAD:${relative(repoRoot, manifestPath)}`],
    { cwd: repoRoot, encoding: "utf8" },
  );
  return JSON.parse(headManifest).version;
}
