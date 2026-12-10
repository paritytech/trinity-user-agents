// The address a product account will be given, worked out without a host.
//
// A product account is derived from (session root, product id), so it exists
// before any host runs and is the same on every run. That is what lets a suite
// fund it once, in a `globalSetup`, rather than per test: funding is a property
// of the account, not of the run.
//
// The product id is the one the host's stack serves the product under. On a
// stack whose TLD is not `dot`, the name `tx-demo.dot` is the product
// `tx-demo.<tld>`, which is the id the test host opens and the one derived
// from here.

import type { ProductId } from "@parity/truapi";
import { createBindingConverters } from "../generated/binding-converters.js";
import { testStackConfiguration } from "../host-configuration.js";
import { loadTestingCore } from "./core-loader.js";

import { mockTestStack, type TestStack } from "../web/create-mock-host.js";
import {
  checkDerivationIndex,
  resolveAccount,
  type DevAccount,
  type DevAccountName,
} from "./dev-accounts.js";

/** Which account, product and index to derive. */
export interface ProductAccountQuery {
  /** The dev account whose session root the product account descends from. */
  account: DevAccountName | DevAccount;
  /** The product's dotNS identifier, e.g. `"tx-demo.dot"`. */
  productId: ProductId;
  /** Index within the product's subtree. Defaults to `0`. */
  index?: number;
  /**
   * The test stack the host runs, which decides the id the product is served
   * under. Defaults to the mock test stack.
   */
  testStack?: TestStack;
}

/**
 * The SS58 address of the product account `query` names.
 *
 * Encoded at the prefix the core mandates, which is not necessarily the one a
 * product displays. Pass it to a faucet or a transfer as it stands.
 *
 * Needs the built WASM bundle; see `wasmIsBuilt`.
 */
export async function productAccountAddress(
  query: ProductAccountQuery,
): Promise<string> {
  const { entropy } = resolveAccount(query.account);
  const core = await loadTestingCore();
  const index = createBindingConverters(core).toDerivationIndex({
    tag: "Index",
    value: checkDerivationIndex(query.index ?? 0),
  });
  const served = core.testStackServedProductId(
    testStackConfiguration(query.testStack ?? mockTestStack()),
    query.productId,
  );
  const subtree = core.deriveProductSubtreePublicKey(entropy, served);
  return core.productAccountAddress(
    core.deriveProductAccountPublicKey(subtree, index),
  );
}
