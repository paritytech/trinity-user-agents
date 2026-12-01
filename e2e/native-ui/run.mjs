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
import { homedir, tmpdir } from "node:os";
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
// Maestro keeps a zip of each run's log here as well as in the debug output.
const MAESTRO_LOGS = join(homedir(), "Library", "Logs", "maestro");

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

// Streamed to the host while the flow runs, so the log survives a device that stops answering.
const logcat = args.platform === "android" ? streamLogcat() : undefined;

// Maestro writes outside --out, which CI uploads, and only scrubbed copies reach --out. A job
// cancelled midway leaves nothing with the phrase in it to upload.
const work = mkdtempSync(join(process.env.RUNNER_TEMP || tmpdir(), "native-ui-"));
const maestroLogsBefore = new Set(listDir(MAESTRO_LOGS));
let results;
try {
  // Throwaway for #2361: restore through onboarding on a fresh install, then the smoke flow.
  const flows = process.env.NATIVE_UI_ONBOARDING_FIRST ? [...FLOWS].reverse() : FLOWS;
  results = flows.map(runFlow);
} finally {
  logcat?.kill();
  rmSync(work, { recursive: true, force: true });
  for (const name of listDir(MAESTRO_LOGS)) {
    if (!maestroLogsBefore.has(name)) rmSync(join(MAESTRO_LOGS, name), { force: true });
  }
}
const passed = results.every((r) => r.passed);
// A screenshot of the device could show the phrase field if onboarding stopped on it.
if (!passed && args.platform === "android") saveAndroidDiagnostics({ screenshot: results.find((r) => r.name === "Onboarding restore").passed });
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
  return {
    name,
    timeoutMinutes,
    passed: result.status === 0,
    timedOut: result.error?.code === "ETIMEDOUT",
  };
}

function summary({ name, timeoutMinutes, passed, timedOut }) {
  if (passed) return `- ${name} passed.`;
  if (timedOut) return `- ${name} timed out after ${timeoutMinutes} minutes.`;
  return `- ${name} failed. Its debug output in the uploaded results has the view hierarchy and Maestro's log.`;
}

/**
 * Copies Maestro's text output with every line that could hold the phrase replaced: Maestro and
 * the iOS test runner log what they type, the runner a few characters at a time, so that is every
 * line holding two words of the phrase in a row, or reporting typing. Other files are left out.
 */
function copyScrubbed(from, to, screenshots) {
  const words = mnemonic.split(" ");
  const pairs = words.slice(1).map((word, i) => `${words[i]} ${word}`);
  const typing = /remaining text:|Typing |type text event/;
  const leaks = (line) => typing.test(line) || pairs.some((pair) => line.includes(pair));
  if (!existsSync(from)) return;
  for (const entry of readdirSync(from, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const source = join(entry.parentPath ?? entry.path, entry.name);
    const target = join(to, relative(from, source));
    const text = /\.(json|log|txt|xml)$/.test(entry.name);
    if (!text && !(screenshots && entry.name.endsWith(".png"))) continue;
    mkdirSync(dirname(target), { recursive: true });
    if (!text) {
      copyFileSync(source, target);
      continue;
    }
    const lines = readFileSync(source, "utf8").split("\n");
    writeFileSync(target, lines.map((line) => (leaks(line) ? "<removed: typed text>" : line)).join("\n"));
  }
}

function listDir(dir) {
  return existsSync(dir) ? readdirSync(dir) : [];
}

function streamLogcat() {
  const file = openSync(join(out, "logcat.txt"), "w");
  spawnSync(adb, ["logcat", "-c"], { timeout: 10_000 });
  const child = spawn(adb, ["logcat", "-b", "all", "-v", "threadtime"], { stdio: ["ignore", file, file] });
  closeSync(file);
  return child;
}

/** Keeps what the device saw, since a Maestro driver failure leaves no screenshot of its own. */
function saveAndroidDiagnostics({ screenshot }) {
  // Bounded, since adb waits forever on a device that has gone offline.
  const save = (name, command, encoding = "utf8") => {
    const { stdout } = spawnSync(adb, command, { encoding, maxBuffer: 256 * 1024 * 1024, timeout: 20_000 });
    if (stdout?.length) writeFileSync(join(out, name), stdout);
  };
  if (screenshot) save("screen.png", ["exec-out", "screencap", "-p"], "buffer");
  save("meminfo.txt", ["shell", "dumpsys", "meminfo"]);
  save("gfxinfo.txt", ["shell", "dumpsys", "gfxinfo", args["app-id"]]);
}
