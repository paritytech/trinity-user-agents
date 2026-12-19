// Run from the repo root on macOS with the CLI, container, Playground deps
// and Playwright Chromium already built or installed. No live stack or wallet.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { accessSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const cli = resolve(process.env.TRUAPI_HOST_BIN || "target/debug/truapi-host");
const playground = resolve("playground");
const product = process.argv.includes("--product");
const logged = process.argv.includes("--log");

function localStack() {
  const signed = JSON.parse(readFileSync("stacks/paseo-next-v2.json", "utf8"));
  const stack = JSON.parse(Buffer.from(signed.payload, "base64").toString());
  for (const chain of stack.chains) {
    chain.rpc = ["ws://127.0.0.1:1"];
    for (const spec of [chain.fullSpec, chain.lightSpec]) {
      if (spec) spec.url = `http://127.0.0.1:1/${chain.role}.json`;
    }
  }
  const services = {
    hop: "ws://127.0.0.1:1",
    stun: "stun:127.0.0.1:1",
    "web-gateway": "http://localhost:1/",
  };
  for (const service of stack.services) {
    service.urls = [services[service.kind] ?? "http://127.0.0.1:1/"];
  }
  return JSON.stringify(stack);
}

// Wait for the child's own ephemeral address, not an existing listener.
function notice(child, pattern) {
  return new Promise((resolve, reject) => {
    const lines = createInterface({ input: child.stdout });
    const timer = setTimeout(() => finish(new Error(`Timeout: ${pattern}`)), 60_000);
    const ended = () => finish(new Error(`Process stopped before ${pattern}`));
    function finish(error, match) {
      clearTimeout(timer);
      child.off("exit", ended);
      lines.close();
      child.stdout.resume();
      if (error) reject(error);
      else resolve(match);
    }
    child.once("exit", ended);
    child.once("error", finish);
    lines.on("line", (line) => {
      const match = line.match(pattern);
      if (match) finish(null, match);
    });
  });
}

async function stop(child) {
  if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
  const exit = once(child, "exit");
  child.kill("SIGTERM");
  const timer = setTimeout(() => child.kill("SIGKILL"), 5000);
  await exit;
  clearTimeout(timer);
}

async function run() {
  const require = createRequire(join(playground, "package.json"));
  const { chromium, expect } = require("@playwright/test");
  accessSync(cli);
  const directory = mkdtempSync(join(tmpdir(), "truapi-cli-chat-"));
  console.log(`Isolated test state: ${directory}`);
  const stack = join(directory, "stack.json");
  const log = join(directory, "chat.jsonl");
  const bundle = join(directory, "worker");
  writeFileSync(stack, localStack());
  const relay = spawn("bun", ["scripts/peer-relay.ts", "0"], {
    cwd: playground, stdio: ["ignore", "pipe", "inherit"],
  });
  let peer, host, browser;
  try {
    const [, address] = await notice(relay, /peer relay on (ws:\/\/127\.0\.0\.1:\d+)\//);
    const channel = `${address}/test`;
    const build = spawnSync(process.execPath, [
      "node_modules/vite/bin/vite.js", "build", "--config", "vite.config.worker.ts", "--outDir", bundle,
    ], {
      cwd: playground, stdio: "inherit",
      env: { ...process.env, PLAYGROUND_PEER_RELAY: channel, PLAYGROUND_PEER_STORE: product ? "product" : "host" },
    });
    assert.equal(build.status, 0, "Playground Worker build failed");
    peer = new WebSocket(product ? `${channel}/product` : channel);
    await once(peer, "open", { signal: AbortSignal.timeout(5000) });
    host = spawn(cli, [
      "--stack", stack, "--chain-backend", "rpc", "dev", "--port", "0",
      "--base-path", join(directory, "state"), "--worker-bundle", join(bundle, "index.js"),
    ], {
      stdio: ["ignore", "pipe", "ignore"],
      env: {
        ...process.env, TRUAPI_HOST_NO_UPDATE: "1",
        // Public BIP-39 test vector, not the caller's identity.
        HOST_CLI_SIGNER_MNEMONIC: "abandon ".repeat(11) + "about",
        ...(logged ? { TRUAPI_CHAT_LOG: log } : {}),
      },
    });
    const [, url] = await notice(host, /(http:\/\/127\.0\.0\.1:\d+\/chat)\b/);
    browser = await chromium.launch({ args: ["--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND"] });
    const page = await browser.newPage({ serviceWorkers: "block" });
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("websocket", (socket) => {
      if (new URL(socket.url()).hostname !== "127.0.0.1") errors.push("nonlocal WebSocket");
    });
    await page.route("**/*", (route) => {
      if (new URL(route.request().url()).origin === new URL(url).origin) return route.continue();
      errors.push("unexpected browser request");
      return route.abort();
    });
    await Promise.all([notice(relay, /: 2 connected/), page.goto(url)]);
    await expect(page.locator("#worker")).toContainText("running", { timeout: 30_000 });
    const open = async (name) => {
      await page.getByText(name, { exact: true }).and(page.locator("#rooms b")).click();
      await expect(page.locator("#roomname")).toHaveText(name);
    };
    const send = async (text) => {
      await page.locator("#input").fill(text);
      await page.locator("#send").click();
    };
    await open("TrUAPI Playground");
    await send("!echo local");
    await expect(page.locator("#thread .msg.product .text").filter({ hasText: /^Echo: local$/ })).toHaveCount(1);
    await open(`TrUAPI Playground · ${product ? "product " : ""}conversation`);
    const incoming = once(peer, "message", { signal: AbortSignal.timeout(30_000) });
    await send("local message");
    const [event] = await incoming;
    const message = JSON.parse(event.data);
    assert.equal(message.kind, "message");
    assert.equal(message.text, "local message");
    const row = page.locator("#thread .msg.person").filter({ hasText: "local message" });
    await expect(row).toHaveAttribute("data-message-id", message.messageId);
    await expect(row).toHaveAttribute("data-status", "Sent");
    peer.send(JSON.stringify({ kind: "status", messageId: message.messageId, status: "Delivered" }));
    await expect(row).toHaveAttribute("data-status", "Delivered");
    if (logged) {
      const entries = readFileSync(log, "utf8").trim().split("\n").map((line) => JSON.parse(line));
      assert.equal(entries.filter((entry) => entry.author === "person").length, 2);
      assert.ok(entries.every((entry) => entry.productId === "localhost:3000"));
    }
    assert.deepEqual(errors, []);
    console.log("PASS: real Worker handshake, echo, conversation and delivery receipt");
  } finally {
    peer?.close();
    await Promise.all([browser?.close(), stop(host), stop(relay)]);
  }
}

if (process.env.CLI_CHAT_SANDBOX === "active") {
  await run();
} else {
  // Apply the same network boundary to the CLI, relay, driver and Chromium.
  const profile = `(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*"))`;
  const result = spawnSync("/usr/bin/sandbox-exec", ["-p", profile, process.execPath, ...process.argv.slice(1)], {
    stdio: "inherit",
    env: { PATH: process.env.PATH, HOME: homedir(), TMPDIR: tmpdir(), TRUAPI_HOST_BIN: cli, CLI_CHAT_SANDBOX: "active" },
  });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
}