import { createClient, createTransport } from "@parity/truapi";
import { productTransport, provider } from "./connection.js";
import * as globals from "./sdk-globals.js";

const transport = createTransport(provider, { requestIdPrefix: "host:" });
const client = createClient(transport);
const handshake = await client.system.handshake();
if (handshake.isErr()) {
  throw new Error(`TrUAPI handshake failed: ${handshake.error.tag}`);
}
Object.assign(globalThis, globals, {
  console: { debug() {}, log() {}, info() {}, warn() {}, error() {} },
});
Object.defineProperties(globalThis, {
  window: { value: globalThis },
  __HOST_API_TRANSPORT__: { value: productTransport(transport) },
  truapi: { value: client },
});
