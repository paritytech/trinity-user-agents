#!/usr/bin/env node
// Runs the native UI flows against an app that is installed and signed in. See README.md.
//
//   node e2e/native-ui/run.mjs --platform <android|ios> --app-id <id> --username <name>
//     --mnemonic-file <path> --out <dir> [--device <id>]

import { spawn, spawnSync } from "node:child_process";
import { closeSync, mkdirSync, openSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { selectSimulator } from "../../scripts/lib/ios-simulator.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
// In this order: the smoke flow uses the account host-playground signed in, and onboarding
// then clears the app and restores the same account through its own screens.
const FLOWS = [
  { file: "smoke.yaml", name: "Settings and wallet smoke" },
  { file: "onboarding.yaml", name: "Onboarding restore" },
];
// A passing flow takes a few minutes; this stops a hung device from holding the job.
const FLOW_TIMEOUT_MS = 10 * 60_000;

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

const results = FLOWS.map(runFlow);
logcat?.kill();
scrubMnemonic(out);
const passed = results.every((r) => r.passed);
if (!passed && args.platform === "android") saveAndroidDiagnostics();
writeFileSync(
  join(out, "report.md"),
  `### Native UI (${args.platform})\n\n${results.map(summary).join("\n")}\n`,
);
process.exit(passed ? 0 : 1);

function runFlow({ file, name }) {
  const stem = file.replace(/\.yaml$/, "");
  const result = spawnSync(
    "maestro",
    [
      ...(device ? ["--device", device] : []),
      "test",
      "-e", `APP_ID=${args["app-id"]}`,
      "-e", `USERNAME=${args.username}`,
      "-e", `MNEMONIC=${mnemonic}`,
      "--format", "junit",
      "--output", join(out, `${stem}.junit.xml`),
      "--debug-output", join(out, "debug", stem),
      "--flatten-debug-output",
      join(HERE, file),
    ],
    { stdio: "inherit", timeout: FLOW_TIMEOUT_MS, killSignal: "SIGKILL" },
  );
  return { name, passed: result.status === 0, timedOut: result.error?.code === "ETIMEDOUT" };
}

function summary({ name, passed, timedOut }) {
  if (passed) return `- ${name} passed.`;
  if (timedOut) return `- ${name} timed out after ${FLOW_TIMEOUT_MS / 60_000} minutes.`;
  return `- ${name} failed. Its debug output in the uploaded results has a screenshot and the view hierarchy.`;
}

/**
 * Maestro and the iOS test runner log what they type, the runner a few characters at a time,
 * so every line that holds two words of the phrase in a row, or reports typing, is replaced.
 */
function scrubMnemonic(dir) {
  const words = mnemonic.split(" ");
  const pairs = words.slice(1).map((word, i) => `${words[i]} ${word}`);
  const typing = /remaining text:|Typing |type text event/;
  const leaks = (line) => typing.test(line) || pairs.some((pair) => line.includes(pair));
  for (const entry of readdirSync(dir, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile() || !/\.(json|log|txt|xml)$/.test(entry.name)) continue;
    const path = join(entry.parentPath, entry.name);
    const lines = readFileSync(path, "utf8").split("\n");
    if (!lines.some(leaks)) continue;
    writeFileSync(path, lines.map((line) => (leaks(line) ? "<removed: typed text>" : line)).join("\n"));
  }
}

function streamLogcat() {
  const file = openSync(join(out, "logcat.txt"), "w");
  spawnSync(adb, ["logcat", "-c"], { timeout: 10_000 });
  const child = spawn(adb, ["logcat", "-b", "all", "-v", "threadtime"], { stdio: ["ignore", file, file] });
  closeSync(file);
  return child;
}

/** Keeps what the device saw, since a Maestro driver failure leaves no screenshot of its own. */
function saveAndroidDiagnostics() {
  // Bounded, since adb waits forever on a device that has gone offline.
  const save = (name, command, encoding = "utf8") => {
    const { stdout } = spawnSync(adb, command, { encoding, maxBuffer: 256 * 1024 * 1024, timeout: 20_000 });
    if (stdout?.length) writeFileSync(join(out, name), stdout);
  };
  save("screen.png", ["exec-out", "screencap", "-p"], "buffer");
  save("meminfo.txt", ["shell", "dumpsys", "meminfo"]);
  save("gfxinfo.txt", ["shell", "dumpsys", "gfxinfo", args["app-id"]]);
}
