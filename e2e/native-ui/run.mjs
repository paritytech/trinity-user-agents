#!/usr/bin/env node
// Runs the native UI flows against an app that is installed and signed in. See README.md.
//
//   node e2e/native-ui/run.mjs --platform <android|ios> --app-id <id> --username <name>
//     --mnemonic-file <path> --out <dir> [--device <id>]

import { spawn, spawnSync } from "node:child_process";
import {
  closeSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { selectSimulator } from "../../scripts/lib/ios-simulator.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
// In this order: the smoke flow uses the account host-playground signed in, and onboarding
// then clears the app and restores the same account through its own screens.
// A passing flow takes a few minutes. The timeout stops a hung device from holding the job and
// sits above the flow's own waits, so a slow failure still reports its failing step. Screenshots
// are kept only where the recovery phrase is never on screen.
const FLOWS = [
  { file: "smoke.yaml", name: "Settings and wallet smoke", timeoutMinutes: 10, screenshots: true },
  { file: "onboarding.yaml", name: "Onboarding restore", timeoutMinutes: 15, screenshots: false },
];

const { values: args } = parseArgs({
  options: {
    platform: { type: "string" },
    "app-id": { type: "string" },
    username: { type: "string" },
    "mnemonic-file": { type: "string" },
    out: { type: "string" },
    device: { type: "string" },
  },
});
if (
  !["android", "ios"].includes(args.platform) ||
  !args["app-id"] ||
  !args.username ||
  !args["mnemonic-file"] ||
  !args.out
) {
  console.error(
    "usage: run.mjs --platform <android|ios> --app-id <id> --username <name> --mnemonic-file <path> --out <dir> [--device <id>]",
  );
  process.exit(2);
}

const out = resolve(args.out);
mkdirSync(out, { recursive: true });
const mnemonic = readFileSync(args["mnemonic-file"], "utf8").trim().split(/\s+/).join(" ");

// The simulator the host-playground run used, chosen the same way.
const device = args.device ?? (args.platform === "ios" ? selectSimulator().udid : undefined);

const sdk = process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT;
const adb = sdk ? join(sdk, "platform-tools", "adb") : "adb";

// Maestro and logcat write outside --out, which CI uploads, and only scrubbed copies reach --out.
// A job cancelled midway leaves nothing with the phrase in it to upload.
const work = mkdtempSync(join(process.env.RUNNER_TEMP || tmpdir(), "native-ui-"));

// Streamed to the host while the flow runs, so the log survives a device that stops answering.
const logcat = args.platform === "android" ? streamLogcat(join(work, "logcat.txt")) : undefined;

let results;
try {
  results = FLOWS.map(runFlow);
} finally {
  logcat?.kill();
  if (logcat) copyScrubbedFile(join(work, "logcat.txt"), join(out, "logcat.txt"));
  rmSync(work, { recursive: true, force: true });
}
const passed = results.every((r) => r.passed);
writeFileSync(
  join(out, "report.md"),
  `### Native UI (${args.platform})\n\n${results.map(summary).join("\n")}\n`,
);
process.exit(passed ? 0 : 1);

function runFlow({ file, name, timeoutMinutes, screenshots }) {
  const stem = file.replace(/\.yaml$/, "");
  const raw = join(work, stem);
  const result = spawnSync(
    "maestro",
    [
      ...(device ? ["--device", device] : []),
      "test",
      "-e", `APP_ID=${args["app-id"]}`,
      "-e", `USERNAME=${args.username}`,
      "--format", "junit",
      "--output", join(raw, `${stem}.junit.xml`),
      "--debug-output", join(raw, "debug"),
      "--flatten-debug-output",
      join(HERE, file),
    ],
    {
      stdio: "inherit",
      timeout: timeoutMinutes * 60_000,
      killSignal: "SIGKILL",
      // Through the environment, which Maestro reads for MAESTRO_ names, to keep it off the command line.
      env: { ...process.env, MAESTRO_MNEMONIC: mnemonic },
    },
  );
  copyScrubbed(raw, join(out, stem), screenshots);
  const passed = result.status === 0;
  // Taken before the next flow relaunches the app. A screenshot is kept only where the flow
  // keeps its own, since one could show the phrase field.
  if (!passed && args.platform === "android") saveAndroidDiagnostics(join(out, stem), { screenshot: screenshots });
  return {
    name,
    timeoutMinutes,
    passed,
    timedOut: result.error?.code === "ETIMEDOUT",
  };
}

function summary({ name, timeoutMinutes, passed, timedOut }) {
  if (passed) return `- ${name} passed.`;
  if (timedOut) return `- ${name} timed out after ${timeoutMinutes} minutes.`;
  return `- ${name} failed. Its debug output in the uploaded results has the view hierarchy and Maestro's log.`;
}

/**
 * Whether a log line could hold the phrase. Maestro and the iOS test runner log what they type,
 * the runner a few characters at a time, and Maestro's Android driver logs each typed character's
 * code under its own tag. So that is every line holding two words of the phrase in a row,
 * reporting typing, or holding a bare number under the Maestro tag.
 */
function leaks(line) {
  const words = mnemonic.split(" ");
  return (
    /remaining text:|Typing |type text event|\bMaestro\s*:\s*\d+\s*$/.test(line) ||
    words.slice(1).some((word, i) => line.includes(`${words[i]} ${word}`))
  );
}

function copyScrubbedFile(source, target) {
  if (!existsSync(source)) return;
  const lines = readFileSync(source, "utf8").split("\n");
  writeFileSync(target, lines.map((line) => (leaks(line) ? "<removed: typed text>" : line)).join("\n"));
}

/** Copies Maestro's text output with every line that could hold the phrase replaced. Other files are left out. */
function copyScrubbed(from, to, screenshots) {
  if (!existsSync(from)) return;
  for (const entry of readdirSync(from, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const source = join(entry.parentPath ?? entry.path, entry.name);
    const target = join(to, relative(from, source));
    const text = /\.(json|log|txt|xml)$/.test(entry.name);
    if (!text && !(screenshots && entry.name.endsWith(".png"))) continue;
    mkdirSync(dirname(target), { recursive: true });
    if (text) copyScrubbedFile(source, target);
    else copyFileSync(source, target);
  }
}

function streamLogcat(path) {
  const file = openSync(path, "w");
  spawnSync(adb, ["logcat", "-c"], { timeout: 10_000 });
  const child = spawn(adb, ["logcat", "-b", "all", "-v", "threadtime"], { stdio: ["ignore", file, file] });
  closeSync(file);
  return child;
}

/** Keeps what the device saw, since a Maestro driver failure leaves no screenshot of its own. */
function saveAndroidDiagnostics(dir, { screenshot }) {
  // Bounded, since adb waits forever on a device that has gone offline.
  const save = (name, command, encoding = "utf8") => {
    const { stdout } = spawnSync(adb, command, { encoding, maxBuffer: 256 * 1024 * 1024, timeout: 20_000 });
    if (stdout?.length) {
      mkdirSync(dir, { recursive: true });
      writeFileSync(join(dir, name), stdout);
    }
  };
  if (screenshot) save("screen.png", ["exec-out", "screencap", "-p"], "buffer");
  save("meminfo.txt", ["shell", "dumpsys", "meminfo"]);
  save("gfxinfo.txt", ["shell", "dumpsys", "gfxinfo", args["app-id"]]);
}
