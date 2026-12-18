import { createClient, createTransport } from "@parity/truapi";
import { provider } from "./connection.js";

const client = createClient(createTransport(provider));
const handshake = await client.system.handshake();
if (handshake.isErr()) {
  throw new Error(`TrUAPI handshake failed: ${handshake.error.tag}`);
}
Object.defineProperty(globalThis, "truapi", { value: client });
