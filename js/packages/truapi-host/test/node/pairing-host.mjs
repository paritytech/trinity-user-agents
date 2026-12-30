// `@parity/truapi-host/node` under plain Node, with no browser API patched in.
// Needs the built package and WASM: `npm run build && npm run build:wasm`.
// Run with `npm run test:node`.

import assert from "node:assert/strict";
import { test } from "node:test";

import { createClient, createTransport } from "@parity/truapi";

import {
  createNodePairingHostRuntime,
  createHeadlessHostCallbacks,
} from "@parity/truapi-host/node";
import { wasmIsBuilt } from "../../dist/testing/require-wasm.js";
import { bundledStack } from "./support/stack.mjs";
import { openPorts, portsBackTo } from "./support/threads.mjs";

const hostConfig = {
  host: { name: "node entry test", platform: "Cli" },
  stack: bundledStack("nightly"),
  pairing: { deeplinkScheme: "polkadotapp" },
};

// The People, Bulletin and Asset Hub chains of the paseo-next-v2 stack.
const servedChains = [
  "0x4a2b5b737de1da59e209b0000a876ec2fa20035dc34fd292a848da32d255ad48",
  "0x8cfe6717dc4becfda2e13c488a1e2061ff2dfee96e7d031157f72d36716c0a22",
  "0x4349b00e54897e21196fd331015fc5be0f14e118beb0375ed2bb1793737bb57a",
];

/** A chain connection that accepts requests and never answers. */
const silentChain = {
  async connect() {
    let close;
    const closed = new Promise((resolve) => (close = resolve));
    return {
      send() {},
      async *responses() {
        await closed;
      },
      close,
    };
  },
};

const productStorage = {
  async read() {
    return undefined;
  },
  async write() {},
  async clear() {},
  async keys() {
    return [];
  },
  subscribeStorage() {
    return {
      [Symbol.asyncIterator]: () => ({ next: () => new Promise(() => {}) }),
    };
  },
};

test(
  "a product's requestLogin shows a pairing deeplink and persists the device identity",
  { skip: !wasmIsBuilt("web/truapi_server_bg.wasm") && "WASM not built" },
  async ({ mock }) => {
    const baseline = openPorts();
    const { createMockHost } = await import("@parity/truapi-host/testing");
    const { settingsStorage, secretStorage } = createMockHost().callbacks;
    const settingsWrites = mock.method(settingsStorage, "writeSetting");
    const secretWrites = mock.method(secretStorage, "writeSecret");
    let showDeeplink;
    const deeplink = new Promise((resolve) => (showDeeplink = resolve));
    const runtime = await createNodePairingHostRuntime(
      createHeadlessHostCallbacks({
        settingsStorage,
        secretStorage,
        chain: silentChain,
        auth: {
          authStateChanged(state) {
            if (state.tag === "Pairing") showDeeplink(state.value.deeplink);
          },
        },
        productStorage,
        servedChains,
        userConfirmation: {
          confirmUserAction: async () => false,
          confirmPermission: async () => "Deny",
        },
        permissions: {
          devicePermission: async () => "Deny",
          remotePermission: async () => "Deny",
        },
      }),
      { hostConfig },
    );
    try {
      await assert.rejects(runtime.activateStoredSession(), /absent/);
      const provider = await runtime.createProvider({
        productId: await runtime.parseProductId("node-entry-test.dot"),
      });
      const client = createClient(createTransport(provider));

      const login = client.account.requestLogin({ reason: "node entry test" });
      // Nothing follows the hex, since older signing hosts decode everything
      // after `?handshake=`. The handshake names the bundled stack by its key.
      const link = await deeplink;
      assert.match(link, /^polkadotapp:\/\/pair\?handshake=[0-9a-f]+$/);
      const { link: stackLink } = JSON.parse(
        new TextDecoder().decode(hostConfig.stack.config),
      );
      const stackId = new URL(stackLink).searchParams.get("key");
      assert.ok(link.includes(Buffer.from(stackId).toString("hex")));
      assert.equal(settingsWrites.mock.callCount(), 0);
      assert.deepEqual(
        secretWrites.mock.calls.map((call) => call.arguments[0].tag),
        ["PairingDeviceIdentity"],
      );
      assert.ok(
        await secretStorage.readSecret({ tag: "PairingDeviceIdentity" }),
      );
      // Cancelling must end the product's login, not leave it waiting forever.
      runtime.cancelPairing();
      assert.equal((await login)._unsafeUnwrap(), "Rejected");
    } finally {
      runtime.dispose();
    }
    // The README promises dispose() stops the thread that keeps the process up.
    await portsBackTo(baseline);
  },
);

test(
  "one claim follows a callable worker through reload and failure while old handles close",
  {
    skip: !wasmIsBuilt("web/truapi_server_bg.wasm") && "WASM not built",
    timeout: 20_000,
  },
  async () => {
    const { createMockHost } = await import("@parity/truapi-host/testing");
    const starts = [];
    const stops = [];
    let nextStart = Promise.withResolvers();
    const runtime = await createNodePairingHostRuntime(
      createMockHost().callbacks,
      {
        hostConfig,
        workerEngine: {
          start(attempt) {
            starts.push(attempt);
            nextStart.resolve(attempt);
            return { stop: () => stops.push(attempt) };
          },
        },
      },
    );
    async function connectWorker() {
      const attempt = await nextStart.promise;
      nextStart = Promise.withResolvers();
      const provider = await attempt.openExecution();
      const client = createClient(createTransport(provider));
      attempt.moduleStarted();
      (await client.system.handshake())._unsafeUnwrap();
      return provider;
    }
    try {
      const productId = await runtime.parseProductId("shared-worker.dot");
      assert.equal(await runtime.claimWorker("outside.unserved"), undefined);
      const stream = runtime.workerExecutionState(productId);
      const states = stream[Symbol.asyncIterator]();
      const phase = async () => (await states.next()).value?.state;
      assert.equal(await phase(), "idle");
      for await (const state of stream) {
        assert.equal(state.state, "idle");
        break;
      }
      const action = {
        context: { tag: "PocketCard", value: { cardId: "loyalty" } },
        actionId: "open",
        payload: "0x",
      };
      const chat = await runtime.claimWorker(productId);
      const pocket = await runtime.claimWorker(productId);
      assert.equal(await phase(), "pending");
      const cancelled = [pocket.waitForExecution(), pocket.waitForExecution()];
      const waiting = [chat.waitForExecution(), chat.waitForExecution()];
      pocket.release();
      pocket.release();
      assert.deepEqual(await Promise.all(cancelled), [undefined, undefined]);
      assert.equal(await pocket.waitForExecution(), undefined);
      await connectWorker();
      const [first, concurrent] = await Promise.all(waiting);
      assert.equal(await phase(), "running");
      await first.publishRendererAction(action);
      await concurrent.publishRendererAction(action);
      const reopenedPocket = await runtime.claimWorker(productId);
      const ready = reopenedPocket.waitForExecution();
      reopenedPocket.release();
      assert.equal(await ready, undefined);
      runtime.reloadWorker(productId);
      const replacing = chat.waitForExecution();
      assert.equal(await phase(), "pending");
      await connectWorker();
      const second = await replacing;
      assert.equal(await phase(), "running");
      await assert.rejects(
        () => first.publishRendererAction(action),
        /closed/i,
      );
      await second.publishRendererAction(action);
      starts[1].failed("lost worker");
      const recovering = chat.waitForExecution();
      assert.equal(await phase(), "pending");
      const productProvider = await connectWorker();
      const third = await recovering;
      assert.equal(await phase(), "running");
      starts[0].failed("late failure");
      await assert.rejects(
        () => second.publishRendererAction(action),
        /closed/i,
      );
      await third.publishRendererAction(action);
      const renderOpened = Promise.withResolvers();
      const unsubscribeFrames = productProvider.subscribe(renderOpened.resolve);
      const closeRender = third.render(
        { context: action.context, payload: "0x" },
        { onUpdate() {}, onError: renderOpened.reject },
      );
      await renderOpened.promise;
      unsubscribeFrames();
      chat.release();
      assert.equal(await phase(), "idle");
      closeRender();
      await assert.rejects(
        () => third.publishRendererAction(action),
        /closed/i,
      );
      assert.equal(starts.length, 3);
      assert.deepEqual(stops, starts);
      await states.return();
    } finally {
      runtime.dispose();
    }
  },
);

test(
  "an invalid worker ID cannot bring down other products on the host",
  { skip: !wasmIsBuilt("web/truapi_server_bg.wasm") && "WASM not built" },
  async () => {
    const { createMockHost } = await import("@parity/truapi-host/testing");
    const runtime = await createNodePairingHostRuntime(
      createMockHost().callbacks,
      { hostConfig },
    );
    try {
      runtime.reloadWorker("not a product");
      const invalid = runtime.workerExecutionState("not a product");
      assert.equal((await invalid[Symbol.asyncIterator]().next()).done, true);

      const valid = await runtime.parseProductId("valid.dot");
      const states = runtime
        .workerExecutionState(valid)
        [Symbol.asyncIterator]();
      assert.deepEqual(await states.next(), {
        done: false,
        value: { state: "idle" },
      });
      await states.return();
    } finally {
      runtime.dispose();
    }
  },
);
