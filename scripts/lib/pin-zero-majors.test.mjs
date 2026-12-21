import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const script = fileURLToPath(
  new URL("../pin-zero-majors.mjs", import.meta.url),
);

function formatManifest(name, version, dependencies) {
  return `${JSON.stringify({ name, version, dependencies }, null, 2)}\n`;
}

function formatChangelog(name, ...sections) {
  return `# ${name}\n${sections.map((section) => `\n${section}\n`).join("")}`;
}

// A repository with `headFiles` committed and `changesetOutput`, what
// `changeset version` wrote, over them. Both map repo paths to file contents.
function createFixture(context, headFiles, changesetOutput) {
  const root = mkdtempSync(join(tmpdir(), "pin-zero-majors-"));
  context.after(() => rmSync(root, { recursive: true, force: true }));
  const writeFiles = (files) => {
    for (const [path, contents] of Object.entries(files)) {
      mkdirSync(dirname(join(root, path)), { recursive: true });
      writeFileSync(join(root, path), contents);
    }
  };
  const runGit = (...args) =>
    execFileSync(
      "git",
      [
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
        ...args,
      ],
      { cwd: root },
    );

  mkdirSync(join(root, "scripts"));
  copyFileSync(script, join(root, "scripts/pin-zero-majors.mjs"));
  writeFiles(headFiles);
  runGit("init", "--quiet");
  runGit("add", ".");
  runGit("commit", "--quiet", "--message", "head");
  writeFiles(changesetOutput);

  const runScript = () =>
    spawnSync(process.execPath, [join(root, "scripts/pin-zero-majors.mjs")], {
      encoding: "utf8",
    });
  const readFiles = (paths) =>
    Object.fromEntries(
      paths.map((path) => [path, readFileSync(join(root, path), "utf8")]),
    );
  return { runScript, readFiles };
}

// Below 1.0 a `^0.34.2` range already excludes 0.35.0, so the next minor version
// marks a breaking change, while 1.0.0 would declare the API stable.
test("next minor version for major changeset below 1.0", (context) => {
  const truapiChangelog = "## 0.34.2\n\n- Earlier fix.";
  const hostChangelog = "## 0.34.2\n\n- Earlier host fix.";
  const providerChangelog = "## 0.7.0\n\n- Earlier provider change.";
  const stackChangelog = "## 1.0.0\n\n- First stable release.";
  const { runScript, readFiles } = createFixture(
    context,
    {
      "js/packages/truapi/package.json": formatManifest(
        "@parity/truapi",
        "0.34.2",
      ),
      "js/packages/truapi/CHANGELOG.md": formatChangelog(
        "@parity/truapi",
        truapiChangelog,
      ),
      "js/packages/truapi-host/package.json": formatManifest(
        "@parity/truapi-host",
        "0.34.2",
        { "@parity/truapi": "^0.34.2" },
      ),
      "js/packages/truapi-host/CHANGELOG.md": formatChangelog(
        "@parity/truapi-host",
        hostChangelog,
      ),
      "js/packages/truapi-provider/package.json": formatManifest(
        "@parity/truapi-provider",
        "0.7.0",
      ),
      "js/packages/truapi-provider/CHANGELOG.md": formatChangelog(
        "@parity/truapi-provider",
        providerChangelog,
      ),
      "js/packages/trinity-stack/package.json": formatManifest(
        "@parity/trinity-stack",
        "1.0.0",
      ),
      "js/packages/trinity-stack/CHANGELOG.md": formatChangelog(
        "@parity/trinity-stack",
        stackChangelog,
      ),
    },
    {
      "js/packages/truapi/package.json": formatManifest(
        "@parity/truapi",
        "1.0.0",
      ),
      "js/packages/truapi/CHANGELOG.md": formatChangelog(
        "@parity/truapi",
        "## 1.0.0\n\n### Major Changes\n\n- Breaking change.",
        truapiChangelog,
      ),
      "js/packages/truapi-host/package.json": formatManifest(
        "@parity/truapi-host",
        "1.0.0",
        { "@parity/truapi": "^1.0.0" },
      ),
      "js/packages/truapi-host/CHANGELOG.md": formatChangelog(
        "@parity/truapi-host",
        "## 1.0.0\n\n### Patch Changes\n\n- Updated dependencies [abc1234]\n  - @parity/truapi@1.0.0",
        hostChangelog,
      ),
      "js/packages/truapi-provider/package.json": formatManifest(
        "@parity/truapi-provider",
        "0.8.0",
      ),
      "js/packages/truapi-provider/CHANGELOG.md": formatChangelog(
        "@parity/truapi-provider",
        "## 0.8.0\n\n### Minor Changes\n\n- Provider feature.",
        providerChangelog,
      ),
    },
  );

  const result = runScript();

  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(
    readFiles([
      "js/packages/truapi/package.json",
      "js/packages/truapi/CHANGELOG.md",
      "js/packages/truapi-host/package.json",
      "js/packages/truapi-host/CHANGELOG.md",
      "js/packages/truapi-provider/package.json",
      "js/packages/truapi-provider/CHANGELOG.md",
      "js/packages/trinity-stack/package.json",
      "js/packages/trinity-stack/CHANGELOG.md",
    ]),
    {
      "js/packages/truapi/package.json": formatManifest(
        "@parity/truapi",
        "0.35.0",
      ),
      "js/packages/truapi/CHANGELOG.md": formatChangelog(
        "@parity/truapi",
        "## 0.35.0\n\n### Major Changes\n\n- Breaking change.",
        truapiChangelog,
      ),
      "js/packages/truapi-host/package.json": formatManifest(
        "@parity/truapi-host",
        "0.35.0",
        { "@parity/truapi": "^0.35.0" },
      ),
      "js/packages/truapi-host/CHANGELOG.md": formatChangelog(
        "@parity/truapi-host",
        "## 0.35.0\n\n### Patch Changes\n\n- Updated dependencies [abc1234]\n  - @parity/truapi@0.35.0",
        hostChangelog,
      ),
      "js/packages/truapi-provider/package.json": formatManifest(
        "@parity/truapi-provider",
        "0.8.0",
      ),
      "js/packages/truapi-provider/CHANGELOG.md": formatChangelog(
        "@parity/truapi-provider",
        "## 0.8.0\n\n### Minor Changes\n\n- Provider feature.",
        providerChangelog,
      ),
      "js/packages/trinity-stack/package.json": formatManifest(
        "@parity/trinity-stack",
        "1.0.0",
      ),
      "js/packages/trinity-stack/CHANGELOG.md": formatChangelog(
        "@parity/trinity-stack",
        stackChangelog,
      ),
    },
  );
});
