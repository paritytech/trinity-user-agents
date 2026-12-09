import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

import {
  createClient,
  createMessagePortProvider,
  createTransport,
} from "@parity/truapi";
import { createDesktopHostCallbacks } from "@parity/truapi-host/desktop";
import { createHeadlessHostCallbacks } from "@parity/truapi-host/node";
import { bundledStack } from "./support/stack.mjs";

const artifact = new URL(
  "../../dist/wasm/desktop/truapi_server_bg.wasm",
  import.meta.url,
);

test(
  "the desktop signing core verifies its stack and signs only after host consent",
  { skip: process.env.REQUIRE_WASM !== "1" && !existsSync(artifact) },
  async () => {
    const { initSync, WasmSigningHostRuntime } =
      await import("@parity/truapi-host/wasm/desktop");
    initSync({ module: readFileSync(artifact) });
    let approveSigning = false;
    const reviews = [];
    const chainRequests = [];
    const callbacks = createDesktopHostCallbacks(
      createHeadlessHostCallbacks({
        chain: {
          async connect(genesis) {
            chainRequests.push(genesis);
            return null;
          },
        },
        servedChains: [],
        auth: { authStateChanged() {} },
        coreStorage: {
          readCoreStorage: async () => undefined,
          writeCoreStorage: async () => {},
          clearCoreStorage: async () => {},
        },
        productStorage: {
          read: async () => undefined,
          write: async () => {},
          clear: async () => {},
          clearProduct: async () => {},
          async *subscribeStorage() {},
        },
        permissions: {
          remotePermission: async () => "AllowOnce",
          devicePermission: async () => "Deny",
        },
        userConfirmation: {
          async confirmUserAction(review) {
            reviews.push(review.tag);
            return review.tag === "ResourceAllocation"
              ? false
              : review.tag !== "SignRaw" || approveSigning;
          },
          confirmPermission: async () => "AllowOnce",
        },
      }),
      { requestWorkerTransition() {} },
    );
    const config = {
      host: { name: "Desktop test", platform: "Desktop" },
      stack: bundledStack("previewnet"),
    };
    await assert.rejects(
      WasmSigningHostRuntime.create(callbacks, {
        ...config,
        stack: {
          ...config.stack,
          descriptor: bundledStack("paseo-next-v2").descriptor,
        },
      }),
      (error) => String(error).includes("signature does not verify"),
    );
    const host = await WasmSigningHostRuntime.create(callbacks, config);
    const channel = new MessageChannel();
    const provider = createMessagePortProvider(channel.port2);
    const productId = host.parseProductId("desktop-signing.dot");
    const core = host.productRuntime(
      { productId },
      { emitFrame: (frame) => channel.port1.postMessage(frame) },
    );
    channel.port1.onmessage = ({ data }) => void core.receiveFrame(data);
    const client = createClient(
      createTransport(provider, { requestTimeoutMs: 1000 }),
    );
    const request = {
      account: {
        dotNsIdentifier: productId,
        derivationIndex: { tag: "Index", value: 0 },
      },
      payload: { tag: "Bytes", value: { bytes: "0x6869" } },
    };
    try {
      const index = Uint8Array.of(0, 0, 0, 0, 0);
      await assert.rejects(
        host.prewarmSmartContractAllowance(productId, index),
        (error) => String(error).includes("Disconnected"),
      );
      await host.activateLocalSession(new Uint8Array(32).fill(4));
      await assert.rejects(
        host.prewarmSmartContractAllowance(
          productId,
          Uint8Array.of(...index, 0),
        ),
        (error) => String(error).includes("invalid SCALE DerivationIndex"),
      );
      await assert.rejects(
        host.prewarmSmartContractAllowance("desktop-signing.paseo", index),
        (error) => String(error).includes("desktop-signing.paseo"),
      );
      await new Promise(setImmediate);
      const beforePrewarm = chainRequests.length;
      await assert.rejects(
        host.prewarmSmartContractAllowance(productId, index),
        (error) => String(error) === "Rejected",
      );
      assert.equal(reviews.at(-1), "ResourceAllocation");
      assert.equal(
        chainRequests.length,
        beforePrewarm,
        "denial must not reach a chain",
      );
      assert.equal((await client.signing.signRaw(request)).isErr(), true);
      approveSigning = true;
      const result = await client.signing.signRaw(request);
      assert.ok(result.isOk(), JSON.stringify(result.error));
      assert.match(result.value.signature, /^0x[0-9a-f]{128}$/);
      assert.equal(reviews.filter((tag) => tag === "SignRaw").length, 2);
      await host.disconnectSession();
      assert.equal((await client.signing.signRaw(request)).isErr(), true);
    } finally {
      provider.dispose();
      core.dispose();
      channel.port1.close();
      channel.port2.close();
      await host.disconnectSession();
      host.free();
    }
  },
);
