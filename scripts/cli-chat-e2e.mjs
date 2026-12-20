// Run from the repo root on macOS with the CLI, container, Playground deps
// and Playwright Chromium already built or installed. No live stack or wallet.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { accessSync, existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const cli = resolve(process.env.TRUAPI_HOST_BIN || "target/debug/truapi-host");
const playground = resolve("playground");
const product = process.argv.includes("--product");
const logged = process.argv.includes("--log");
const reactions = process.argv.includes("--reactions");
const retry = process.argv.includes("--retry");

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

async function checkPaneLayout(page) {
  const panes = ["rooms", "chat", "log"];
  const toggle = (name) => page.locator(`#toggle-${name}`).click();
  const widths = () => page.locator("#rooms-pane, #chat-pane, #logpane").evaluateAll(
    (elements) => elements.map((element) => element.getBoundingClientRect().width),
  );
  await toggle("log");
  const initial = await widths();
  for (const pane of panes) {
    const others = panes.filter((name) => name !== pane);
    for (const name of others) await toggle(name);
    const main = await page.locator("#main").boundingBox();
    assert.deepEqual(await widths(), panes.map((name) => name === pane ? main.width : 0));
    for (const name of others) await toggle(name);
    assert.deepEqual(await widths(), initial, `restore split after showing only ${pane}`);
  }
  await toggle("log");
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
  let relay, peer, host, browser;
  const messages = [];
  const changes = [];
  async function connect(port) {
    relay = spawn("bun", ["scripts/peer-relay.ts", port], {
      cwd: playground, stdio: ["ignore", "pipe", "inherit"],
    });
    const [, address] = await notice(relay, /peer relay on (ws:\/\/127\.0\.0\.1:\d+)\//);
    const channel = `${address}/test`;
    peer = new WebSocket(product ? `${channel}/product` : channel);
    peer.addEventListener("message", (event) => {
      const frame = JSON.parse(event.data);
      if (frame.kind === "message") messages.push(frame);
      else if (frame.kind !== "status") changes.push(frame);
    });
    await once(peer, "open", { signal: AbortSignal.timeout(5000) });
    return channel;
  }
  try {
    const channel = reactions ? null : await connect("0");
    const build = reactions ? spawnSync("bun", [
      "build", "scripts/cli-chat-reactions.mjs", "--target=browser", "--outfile", join(bundle, "index.js"),
    ], { stdio: "inherit" }) : spawnSync(process.execPath, [
      "node_modules/vite/bin/vite.js", "build", "--config", "vite.config.worker.ts", "--outDir", bundle,
    ], {
      cwd: playground, stdio: "inherit",
      env: { ...process.env, PLAYGROUND_PEER_RELAY: channel, PLAYGROUND_PEER_STORE: product ? "product" : "host" },
    });
    assert.equal(build.status, 0, "Worker build failed");
    host = spawn(cli, [
      "--stack", stack, "--chain-backend", "rpc", "dev", "--port", "0",
      "--base-path", join(directory, "state"), "--worker-bundle", join(bundle, "index.js"),
    ], {
      stdio: ["ignore", "pipe", "inherit"],
      env: {
        ...process.env, TRUAPI_HOST_NO_UPDATE: "1",
        // Public BIP-39 test vector, not the caller's identity.
        HOST_CLI_SIGNER_MNEMONIC: "abandon ".repeat(11) + "about",
        ...(logged ? { TRUAPI_CHAT_LOG: log } : {}),
      },
    });
    const [, url] = await notice(host, /(http:\/\/127\.0\.0\.1:\d+\/chat)\b/);
    browser = await chromium.launch({
      executablePath: process.env.CHROMIUM_PATH,
      args: ["--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"],
    });
    const page = await browser.newPage({ serviceWorkers: "block" });
    const errors = [];
    page.on("console", (line) => {
      if (line.type() === "error") console.error(line.text().slice(0, 300));
    });
    page.on("pageerror", (error) => {
      errors.push(error.message);
      console.error(error);
    });
    page.on("websocket", (socket) => {
      if (new URL(socket.url()).hostname !== "127.0.0.1") errors.push("nonlocal WebSocket");
    });
    await page.route("**/*", (route) => {
      if (new URL(route.request().url()).origin === new URL(url).origin) return route.continue();
      errors.push("unexpected browser request");
      return route.abort();
    });
    // Holds the page's answers to edits or posts while a hold is set, so the user can act before they are answered.
    // Only the chat page's own socket is wrapped: Playwright's routeWebSocket would replace WebSocket for the
    // whole page, and the worker bridge needs the native one.
    await page.addInitScript(() => {
      const NativeWebSocket = WebSocket;
      const hold = { op: null, answers: null };
      window.__chatHold = {
        start(op) { hold.op = op; hold.answers = []; },
        count: () => hold.answers?.length ?? 0,
        release() {
          const answers = hold.answers ?? [];
          hold.op = null;
          hold.answers = null;
          for (const answer of answers) answer();
        },
      };
      function PageWebSocket(url, protocols) {
        const socket = new NativeWebSocket(url, protocols);
        if (!new URL(url, location.href).pathname.endsWith("/chat/ws")) return socket;
        const ops = new Map();
        socket.send = (data) => {
          const op = JSON.parse(data);
          ops.set(op.reqId, op.op);
          NativeWebSocket.prototype.send.call(socket, data);
        };
        let handler = null;
        Object.defineProperty(socket, "onmessage", { get: () => handler, set: (value) => { handler = value; } });
        NativeWebSocket.prototype.addEventListener.call(socket, "message", (event) => {
          const answer = () => handler?.call(socket, event);
          if (hold.answers && ops.get(JSON.parse(event.data).reqId) === hold.op) hold.answers.push(answer);
          else answer();
        });
        return socket;
      }
      Object.setPrototypeOf(PageWebSocket, NativeWebSocket);
      PageWebSocket.prototype = NativeWebSocket.prototype;
      window.WebSocket = PageWebSocket;
    });
    const holdEdits = () => page.evaluate(() => window.__chatHold.start("edit"));
    const holdPosts = () => page.evaluate(() => window.__chatHold.start("post"));
    const heldAnswers = () => page.evaluate(() => window.__chatHold.count());
    const releaseAnswers = () => page.evaluate(() => window.__chatHold.release());
    page.setDefaultTimeout(12_000);
    await Promise.all([relay && notice(relay, /: 2 connected/), page.goto(url)]);
    await expect(page.locator("#worker")).toContainText("running", { timeout: 30_000 });
    await checkPaneLayout(page);
    if (!reactions) {
      await Promise.all([
        notice(relay, /: 2 connected/),
        page.waitForEvent("load"),
        page.locator("#restart").click(),
      ]);
      await expect(page.locator("#worker")).toContainText("running", { timeout: 30_000 });
      console.log("PASS: pane widths and Worker reconnected after restart");
    }
    const open = async (name) => {
      await page.getByText(name, { exact: true }).and(page.locator("#rooms b")).click();
      await expect(page.locator("#roomname")).toHaveText(name);
    };
    const send = async (text) => {
      await page.locator("#input").fill(text);
      await page.locator("#send").click();
    };
    const select = async (row, item) => {
      await row.locator("[data-menu]").click();
      await page.locator(`#menu [data-item="${item}"]`).click();
    };
    if (reactions) {
      for (const name of ["Stored", "Kept"]) {
        await open(name);
        const row = page.locator("#thread .msg").filter({ hasText: `${name} message` });
        await expect(row).toContainText("👍");
        await select(row, "WhoReacted");
        const reader = page.locator(`#sheetbody [data-participant="${name}-reader"]`);
        await expect(reader).toBeVisible();
        await expect(reader).toHaveText(`👍${name}-reader`);
        console.log(`PASS: ${name} room shows ${name}-reader`);
        await page.locator("#sheet").click({ position: { x: 5, y: 5 } });
      }
      assert.deepEqual(errors, []);
      console.log("PASS: Who reacted shows the right participant in both storage modes");
      return;
    }
    await open("TrUAPI Playground");
    await send("!echo local");
    await expect(page.locator("#thread .msg.product .text").filter({ hasText: /^Echo: local$/ })).toHaveCount(1);
    const conversation = `TrUAPI Playground · ${product ? "product " : ""}conversation`;
    await open(conversation);
    await send("local message");
    await expect.poll(() => messages.length).toBe(1);
    const [message] = messages;
    assert.equal(message.text, "local message");
    const mine = (text) => page.locator("#thread .msg.person").filter({ has: page.getByText(text, { exact: true }).and(page.locator(".text")) });
    const row = mine("local message");
    await expect(row).toHaveAttribute("data-message-id", message.messageId);
    await expect(row).toHaveAttribute("data-status", "Sent");
    peer.send(JSON.stringify({ kind: "status", messageId: message.messageId, status: "Delivered" }));
    await expect(row).toHaveAttribute("data-status", "Delivered");
    peer.send(JSON.stringify({ kind: "status", messageId: message.messageId, status: "Read" }));
    await expect(row).toHaveAttribute("data-status", "Read");
    await select(row, "Reply");
    await send("quoted reply");
    await expect.poll(() => messages.length).toBe(2);
    assert.equal(messages[1].replyTo, message.messageId);
    const reply = mine("quoted reply");
    await expect(reply).toHaveAttribute("data-status", "Sent");
    await expect(reply.locator(".quote")).toContainText("local message");
    await reply.locator(".quote").click();
    await expect(row).toHaveClass(/flash/);
    await open("TrUAPI Playground");
    await expect(row).toHaveCount(0);
    await expect(reply).toHaveCount(0);
    await open(conversation);
    await expect(row).toHaveAttribute("data-status", "Read");
    await select(reply, "Edit");
    await send("edited reply");
    const edited = mine("edited reply");
    const replyId = messages[1].messageId;
    await expect(edited).toHaveAttribute("data-message-id", replyId);
    await expect.poll(() => changes[0]).toMatchObject({ kind: "edit", messageId: replyId, text: "edited reply" });
    await edited.locator("[data-menu]").click();
    await page.locator('#menu [data-emoji="👍"]').click();
    const chip = edited.locator('.chip.mine[data-emoji="👍"]');
    await expect(chip).toBeVisible();
    await expect.poll(() => changes[1]).toMatchObject({ kind: "reaction", messageId: replyId, placed: true });
    await chip.click();
    await expect.poll(() => changes[2]).toMatchObject({ kind: "reaction", messageId: replyId, placed: false });
    await expect(chip).toHaveCount(0);
    // An edit of a message that is gone stays in the input, still aimed at it. The store refuses it with an
    // error in a room it keeps; a room the product keeps answers with the product-room refusal.
    const refusedEdit = product
      ? "The app did not take your edit, so it was undone."
      : "edit: Refused: chat message not found";
    await page.evaluate(() => { state.editing = "missing-message"; renderFooter(roomOf(state.selected)); });
    await send("rejected edit");
    await expect(page.locator("#status")).toHaveText(refusedEdit);
    await expect(page.locator("#input")).toHaveValue("rejected edit");
    await expect(page.locator("#banner")).toContainText("Editing missing-message");
    await page.locator("#banner button").click();
    await expect(page.locator("#input")).toHaveValue("");
    // The user leaves an edit before its answer arrives. The late answer must not clear what the user did
    // since, and the edit text must never stay behind to go out as a new message or a reply.
    const input = page.locator("#input");
    const banner = page.locator("#banner");
    const first = page.locator(`#thread .msg.person[data-message-id="${message.messageId}"]`);
    const editHeld = async (target, text) => {
      await holdEdits();
      await select(target, "Edit");
      await send(text);
      await expect.poll(heldAnswers).toBe(1);
      await expect.poll(() => changes.at(-1)).toMatchObject({ kind: "edit", messageId: message.messageId, text });
    };
    await editHeld(first, "held edit");
    await input.press("Escape");
    await expect(input).toHaveValue("");
    await expect(banner).toBeHidden();
    await input.fill("typed after leaving the edit");
    await releaseAnswers();
    await expect(first.locator(".text")).toHaveText("held edit");
    await expect(input).toHaveValue("typed after leaving the edit");
    await expect(banner).toBeHidden();
    await input.fill("");
    await editHeld(first, "held before a reply");
    await select(edited, "Reply");
    await expect(input).toHaveValue("");
    await expect(banner).toContainText(`Replying to ${replyId}`);
    await releaseAnswers();
    await expect(first.locator(".text")).toHaveText("held before a reply");
    await expect(input).toHaveValue("");
    await expect(banner).toContainText(`Replying to ${replyId}`);
    await page.locator("#banner button").click();
    await holdEdits();
    await select(first, "Edit");
    await send("edit of the first message");
    await expect.poll(heldAnswers).toBe(1);
    await select(edited, "Edit");
    await releaseAnswers();
    await expect.poll(() => changes.at(-1)).toMatchObject({ kind: "edit", text: "edit of the first message" });
    await expect(input).toHaveValue("edited reply");
    await expect(banner).toContainText(`Editing ${replyId}`);
    await input.press("Escape");
    await expect(page.locator("#status")).toHaveText("");
    await holdEdits();
    await page.evaluate(() => { state.editing = "missing-message"; renderFooter(roomOf(state.selected)); });
    await send("refused while held");
    await expect.poll(heldAnswers).toBe(1);
    await page.locator("#banner button").click();
    await input.fill("typed after cancelling");
    await releaseAnswers();
    await expect(page.locator("#status")).toHaveText(refusedEdit);
    await expect(input).toHaveValue("typed after cancelling");
    await expect(banner).toBeHidden();
    await input.fill("");
    assert.equal(messages.length, 2, "leaving an edit never posts its text");
    if (product) {
      await select(edited, "Delete");
      await expect.poll(() => changes.at(-1)).toMatchObject({ kind: "delete", messageId: replyId });
      await expect(edited).toHaveCount(0);
    }
    await send("x".repeat(16 * 1024 + 1));
    const rejected = page.locator('#thread [data-outbox="Failed"]');
    await expect(rejected.locator(".failure")).toContainText("too long for the other device");
    await select(rejected, "Discard");
    await expect(rejected).toHaveCount(0);
    assert.equal(messages.length, 2, "the Worker must not relay a refused message");
    if (retry) {
      const port = new URL(channel).port;
      await stop(relay);
      await send("retry after outage");
      const failed = mine("retry after outage");
      await expect(failed).toHaveAttribute("data-outbox", "Failed", { timeout: 90_000 });
      const id = await failed.getAttribute("data-message-id");
      assert.ok(id);
      await connect(port);
      await select(failed, "Retry");
      await expect(failed).toHaveAttribute("data-status", "Sent", { timeout: 15_000 });
      await expect(failed).toHaveAttribute("data-message-id", id);
      await expect.poll(() => messages.length).toBe(3);
      assert.equal(messages[2].messageId, id);
      console.log("PASS: relay outage, failed send and retry with original ID");
    }
    if (logged) {
      const entries = readFileSync(log, "utf8").trim().split("\n").map((line) => JSON.parse(line));
      const posts = entries.filter((entry) => entry.author === "person");
      assert.equal(posts.length, retry ? 5 : 4);
      assert.equal(posts[1].messageId, product ? null : message.messageId);
      assert.equal(posts[2].replyTo, message.messageId);
      assert.ok(entries.every((entry) => entry.productId === "localhost:3000"));
    } else {
      assert.equal(existsSync(log), false);
    }
    // A post the core took leaves the input even when the user dropped or changed its quote before the answer.
    const relayed = messages.length;
    const replyHeld = async (target, text) => {
      await holdPosts();
      await select(target, "Reply");
      await send(text);
      await expect.poll(heldAnswers).toBe(1);
    };
    await replyHeld(first, "posted after escape");
    await input.press("Escape");
    await releaseAnswers();
    await expect.poll(() => messages.length).toBe(relayed + 1);
    await expect(input).toHaveValue("");
    await expect(banner).toBeHidden();
    const escaped = mine("posted after escape");
    const escapedId = await escaped.getAttribute("data-message-id");
    await replyHeld(first, "posted after switching");
    await select(escaped, "Reply");
    await releaseAnswers();
    await expect.poll(() => messages.length).toBe(relayed + 2);
    await expect(input).toHaveValue("");
    await expect(banner).toContainText(`Replying to ${escapedId}`);
    await page.locator("#banner button").click();
    assert.deepEqual(errors, []);
    console.log("PASS: Playground Worker, echo, conversation, receipts, quotes, room isolation, edits, reactions and discard");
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
    env: { PATH: process.env.PATH, HOME: homedir(), TMPDIR: tmpdir(), TRUAPI_HOST_BIN: cli, CHROMIUM_PATH: process.env.CHROMIUM_PATH, CLI_CHAT_SANDBOX: "active" },
  });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
}