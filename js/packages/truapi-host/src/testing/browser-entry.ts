// Entry point of the bundle the test host server serves.
//
// Reads what to run from the page URL rather than from a generated script, so
// the server can bundle once and serve every test: the fixture varies the
// query string, not the bundle.

import { asProductId } from "@parity/truapi";
import { startTestHost } from "./host-page.js";
import { productUrlFor } from "./host-page-url.js";
import type { MockHostConfig } from "../web/create-mock-host.js";
import type { DevAccount, DevAccountName } from "./dev-accounts.js";

const params = new URLSearchParams(window.location.search);
const productUrl = params.get("product");
const rawMock = params.get("mock");

if (!productUrl) {
  throw new Error(
    "test host page needs a ?product= URL; the Playwright fixture sets it",
  );
}

const container = document.getElementById("product-container");
if (!container) {
  throw new Error("test host page is missing its #product-container element");
}

// `name` for a built-in, `name:<64 hex>` when the test supplied entropy.
const accounts = params
  .get("accounts")
  ?.split(",")
  .filter(Boolean)
  .map((entry) => {
    const separator = entry.indexOf(":");
    if (separator === -1) return entry;
    const name = entry.slice(0, separator);
    const hex = entry.slice(separator + 1);
    const bytes = hex.match(/../g) ?? [];
    return {
      name,
      entropy: Uint8Array.from(bytes.map((b) => parseInt(b, 16))),
    };
  });
const login = params.get("login");
const rawProductId = params.get("productId");
const productId = rawProductId === null ? undefined : asProductId(rawProductId);
const rawRuntimeConfig = params.get("runtimeConfig");
const topology = params.get("topology");
const allowances = params.get("allowances");
const withheld = params.get("withheld");
const logLevel = params.get("logLevel") ?? undefined;
const rawStorage = params.get("storage");
const executionKind = params.get("executionKind");

void startTestHost({
  // A deep link on the host page reaches the product, as on a real host.
  productUrl: productUrlFor(productUrl, window.location),
  container,
  mock: rawMock ? (JSON.parse(rawMock) as MockHostConfig) : undefined,
  runtimeConfig: {
    ...(rawRuntimeConfig
      ? (JSON.parse(rawRuntimeConfig) as Record<string, unknown>)
      : {}),
    ...(productId ? { productId } : {}),
  },
  accounts: accounts as (DevAccountName | DevAccount)[] | undefined,
  loginBehavior: login === "manual" ? "manual" : "auto",
  topology: topology === "main-thread" ? "main-thread" : "worker",
  allowances: allowances === "chain" ? "chain" : "granted",
  withheldResources: withheld ? withheld.split(",").filter(Boolean) : undefined,
  logLevel,
  productStorage: rawStorage
    ? (JSON.parse(rawStorage) as Record<string, string>)
    : undefined,
  executionKind:
    executionKind === "Worker" || executionKind === "Widget"
      ? executionKind
      : undefined,
}).catch((error: unknown) => {
  // Surface boot failures in the page rather than only the console: a fixture
  // that times out waiting for the control surface should be able to read why.
  const message = error instanceof Error ? error.message : String(error);
  const banner = document.createElement("pre");
  banner.id = "test-host-error";
  banner.textContent = `test host failed to start: ${message}`;
  document.body.append(banner);
  throw error;
});
