/**
 * Write the fixtures `rust/crates/truapi-worker/tests/replay.rs` replays:
 *
 * - `worker/worker.js`: `scripts/worker-replay-worker.ts` bundled as one
 *   minified ES module, as a product ships its worker.
 * - `corpus.bin`: the frames a host sends that worker and every frame it
 *   answers with, recorded by running the bundle in Polkadot Desktop's sandbox.
 *
 *   bun scripts/worker-replay-fixtures.ts [polkadot-desktop-community checkout]
 *
 * Without a checkout the script fetches Desktop at `DESKTOP_COMMIT` into a
 * temporary folder, with the two packages its sandbox imports, so it needs git
 * and network access. With a checkout it uses that one unchanged, and the
 * checkout needs its own dependencies installed.
 *
 * The script also needs the generated client (`./scripts/codegen.sh`) and the
 * root `node_modules`. Rerun it to move the fixtures to the current client, or
 * to another Desktop after changing `DESKTOP_COMMIT`. The two files only make
 * sense as a pair, so commit both.
 *
 * `corpus.bin` is "QJSC", a u32 version (1), a u32 step count, then the steps.
 * A step is a u32 length and an inbound frame, then a u32 count of outbound
 * frames, each a u32 length and its bytes. Integers are little-endian.
 */
import { execFileSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  decodeWireMessage,
  encodeWireMessage,
  scale,
  TRUAPI_CODEC_VERSION,
  VersionedHostHandshakeRequest,
  VersionedProductRendererRenderRequest,
} from "../js/packages/truapi/src/index";
import {
  RENDERER_RENDER,
  SYSTEM_HANDSHAKE,
} from "../js/packages/truapi/src/generated/wire-table";
import {
  MESSAGE_TYPE_RECEIVE,
  MESSAGE_TYPE_REQUEST,
  MESSAGE_TYPE_RESPONSE,
  MESSAGE_TYPE_START,
  MESSAGE_TYPE_STOP,
} from "../js/packages/truapi/src/transport";
import type { RenderPayload } from "./worker-replay-worker";

const DESKTOP_REPOSITORY =
  "https://github.com/paritytech/polkadot-desktop-community";
const DESKTOP_COMMIT = "f3c44c9e8757f3ec39b7bf1da9ec1d9b4f7e6d73";
const DESKTOP_SANDBOX_PACKAGES = ["quickjs-emscripten", "nanoid"];
const RENDER_REQUESTS = 200;
const DIAGNOSIS_METHOD_COUNT = 8;

interface Step {
  inbound: Uint8Array;
  outbound: Uint8Array[];
}

const fixtures = new URL(
  "../rust/crates/truapi-worker/tests/fixtures/replay/",
  import.meta.url,
);
const bundlePath = new URL("worker/worker.js", fixtures);

function encode(
  requestId: string,
  ids: { trait: number; method: number },
  messageType: number,
  value: Uint8Array,
): Uint8Array {
  const frame = encodeWireMessage({
    requestId,
    payload: { traitId: ids.trait, methodId: ids.method, messageType, value },
  });
  if (frame.isErr()) throw frame.error;
  return frame.value;
}

/** A handshake, then render requests for chat messages, each closed by a stop. */
function hostFrames(): Uint8Array[] {
  const handshake = VersionedHostHandshakeRequest.enc({
    tag: "V1",
    value: { codecVersion: TRUAPI_CODEC_VERSION },
  });
  const frames = [
    encode("hs:1", SYSTEM_HANDSHAKE, MESSAGE_TYPE_REQUEST, handshake),
  ];
  for (let step = 1; step <= RENDER_REQUESTS; step++) {
    const payload: RenderPayload = {
      step,
      passed: step % (DIAGNOSIS_METHOD_COUNT + 1),
    };
    const request = VersionedProductRendererRenderRequest.enc({
      tag: "V1",
      value: {
        context: {
          tag: "ChatMessage",
          value: {
            roomId: "replay-room",
            messageId: `m-${step}`,
            messageType: "truapi-chat-diagnosis",
          },
        },
        payload: scale.bytesToHex(
          new TextEncoder().encode(JSON.stringify(payload)),
        ),
      },
    });
    frames.push(
      encode(`h:${step}`, RENDERER_RENDER, MESSAGE_TYPE_START, request),
      encode(`h:${step}`, RENDERER_RENDER, MESSAGE_TYPE_STOP, new Uint8Array()),
    );
  }
  return frames;
}

/**
 * Desktop gives a product its `__HOST_API_PORT__`, which the client does not
 * read. This runs in the sandbox first and exposes that port as the transport
 * the client looks for.
 */
const TRANSPORT_OVER_DESKTOP_PORT = `
const port = globalThis.__HOST_API_PORT__;
globalThis.__HOST_API_TRANSPORT__ = {
  postMessage: (frame) => port.postMessage(frame),
  subscribe(callback) {
    const onMessage = (event) => callback(event.data);
    port.addEventListener("message", onMessage);
    return () => port.removeEventListener("message", onMessage);
  },
  subscribeReset: () => () => {},
  prepare: () => Promise.resolve(),
  subscribeConnectionStatus(callback) {
    callback("connected");
    return () => {};
  },
};
`;

interface DesktopSandbox {
  provider: {
    postMessage(frame: Uint8Array): void;
    subscribe(callback: (frame: Uint8Array) => void): () => void;
  };
  run(code: string, options: { name: string }): Promise<void>;
}

/** Desktop at `DESKTOP_COMMIT` in `folder`, beside the packages its sandbox imports. */
function fetchDesktop(folder: string): string {
  const checkout = join(folder, "desktop");
  const git = (...args: string[]) =>
    execFileSync("git", ["-C", checkout, ...args], { stdio: "inherit" });
  mkdirSync(checkout);
  git("init", "--quiet");
  git("fetch", "--quiet", "--depth", "1", DESKTOP_REPOSITORY, DESKTOP_COMMIT);
  git("checkout", "--quiet", "FETCH_HEAD");

  const desktop = JSON.parse(
    readFileSync(join(checkout, "package.json"), "utf8"),
  ) as {
    dependencies: Record<string, string>;
  };
  const dependencies = Object.fromEntries(
    DESKTOP_SANDBOX_PACKAGES.map((name) => [name, desktop.dependencies[name]]),
  );
  writeFileSync(
    join(folder, "package.json"),
    JSON.stringify({ private: true, dependencies }),
  );
  execFileSync("bun", ["install", "--silent"], {
    cwd: folder,
    stdio: "inherit",
  });
  return checkout;
}

/** Let the timers the worker set, and the promise jobs they queue, run. */
async function settle(): Promise<void> {
  for (let round = 0; round < 3; round++)
    await new Promise((resolve) => setTimeout(resolve, 0));
}

/** Run `bundle` in Desktop's sandbox, recording what it sends after each frame. */
async function record(
  desktop: string,
  bundle: string,
  inbound: Uint8Array[],
): Promise<Step[]> {
  const { createSandbox } = (await import(
    join(desktop, "src/shared/sandbox/index.ts")
  )) as {
    createSandbox(
      productId: string,
      options: { resolveModule: () => null },
    ): Promise<DesktopSandbox>;
  };
  const sandbox = await createSandbox("worker-replay", {
    resolveModule: () => null,
  });
  let sent: Uint8Array[] = [];
  sandbox.provider.subscribe((frame) => sent.push(frame.slice()));
  await sandbox.run(TRANSPORT_OVER_DESKTOP_PORT, { name: "transport.js" });
  await sandbox.run(bundle, { name: "worker.js" });
  await settle();
  if (sent.length > 0)
    throw new Error(
      `the worker sent ${sent.length} frames before any inbound frame`,
    );

  const steps: Step[] = [];
  for (const frame of inbound) {
    sandbox.provider.postMessage(frame.slice());
    await settle();
    steps.push({ inbound: frame, outbound: sent });
    sent = [];
  }
  return steps;
}

/** Fail unless the worker answered the handshake once and every render with one tree. */
function check(steps: Step[]): void {
  let handshakeAnswers = 0;
  let renderTrees = 0;
  for (const frame of steps.flatMap((step) => step.outbound)) {
    const decoded = decodeWireMessage(frame);
    if (decoded.isErr()) throw decoded.error;
    const { traitId, methodId, messageType } = decoded.value.payload;
    const is = (ids: { trait: number; method: number }, type: number) =>
      traitId === ids.trait && methodId === ids.method && messageType === type;
    if (is(SYSTEM_HANDSHAKE, MESSAGE_TYPE_RESPONSE)) handshakeAnswers += 1;
    else if (is(RENDERER_RENDER, MESSAGE_TYPE_RECEIVE)) renderTrees += 1;
    else
      throw new Error(
        `unexpected outbound frame (${traitId}, ${methodId}, ${messageType})`,
      );
  }
  if (handshakeAnswers !== 1 || renderTrees !== RENDER_REQUESTS) {
    throw new Error(
      `expected 1 handshake answer and ${RENDER_REQUESTS} trees, got ${handshakeAnswers} and ${renderTrees}`,
    );
  }
}

function u32(value: number): Uint8Array {
  const out = new Uint8Array(4);
  new DataView(out.buffer).setUint32(0, value, true);
  return out;
}

function encodeCorpus(steps: Step[]): Uint8Array {
  const parts: Uint8Array[] = [
    new TextEncoder().encode("QJSC"),
    u32(1),
    u32(steps.length),
  ];
  for (const step of steps) {
    parts.push(
      u32(step.inbound.length),
      step.inbound,
      u32(step.outbound.length),
    );
    for (const frame of step.outbound) parts.push(u32(frame.length), frame);
  }
  return Uint8Array.from(parts.flatMap((part) => Array.from(part)));
}

const built = await Bun.build({
  entrypoints: [new URL("worker-replay-worker.ts", import.meta.url).pathname],
  format: "esm",
  target: "browser",
  minify: true,
});
if (!built.success) {
  for (const message of built.logs) console.error(message);
  process.exit(1);
}
mkdirSync(new URL("worker/", fixtures), { recursive: true });
const bundle = await built.outputs[0].text();
writeFileSync(bundlePath, bundle);

const ownFolder = process.argv[2]
  ? null
  : mkdtempSync(join(tmpdir(), "worker-replay-"));
let steps: Step[];
try {
  steps = await record(
    ownFolder ? fetchDesktop(ownFolder) : process.argv[2],
    bundle,
    hostFrames(),
  );
} finally {
  if (ownFolder) rmSync(ownFolder, { recursive: true, force: true });
}
check(steps);
const corpus = encodeCorpus(steps);
writeFileSync(new URL("corpus.bin", fixtures), corpus);

const outbound = steps.reduce((sum, step) => sum + step.outbound.length, 0);
console.log(
  `worker.js ${bundle.length} bytes; corpus.bin ${corpus.length} bytes, ${steps.length} inbound and ${outbound} outbound frames`,
);
process.exit(0);
