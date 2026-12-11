import { hexToBytes } from "@parity/truapi/scale";
import type { CoreBindings } from "./core-loader.js";
import { createBindingConverters } from "./generated/binding-converters.js";
import type { TestStackConfig } from "./wasm/testing/truapi.js";
import type { HostConfiguration as WebHostConfiguration } from "./wasm/web/truapi.js";
import type { HostConfiguration as TestingHostConfiguration } from "./wasm/testing/truapi.js";

function object(value: unknown, path: string): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(`${path} is required and must be an object`);
  }
  return value as Record<string, unknown>;
}

function requiredString(value: unknown, path: string): string {
  if (typeof value !== "string") throw new Error(`${path} must be a string`);
  return value;
}

function optionalString(value: unknown, path: string): string | undefined {
  return value == null ? undefined : requiredString(value, path);
}

function refuseUnknownFields(
  value: Record<string, unknown>,
  path: string,
  fields: string[],
): void {
  const field = Object.keys(value).find((key) => !fields.includes(key));
  if (field)
    throw new Error(
      `${path}.${field} is not a field; ${path} takes ${fields.join(", ")}`,
    );
}

function strings(value: unknown, path: string): string[] {
  if (value == null) return [];
  if (!Array.isArray(value)) throw new Error(`${path} must be an array`);
  return value.map((item, index) => requiredString(item, `${path}[${index}]`));
}

function bytes(value: unknown, path: string): Uint8Array {
  if (!(value instanceof Uint8Array))
    throw new Error(`${path} must be a Uint8Array`);
  return value;
}

function hash(value: unknown, path: string): Uint8Array {
  const result =
    typeof value === "string"
      ? hexToBytes(value.startsWith("0x") ? value : `0x${value}`)
      : bytes(value, path);
  if (result.length !== 32) throw new Error(`${path} must be 32 bytes`);
  return result;
}

/** Read the test host's explicit stack without accepting retired or misspelled fields. */
export function testStackConfiguration(value: unknown): TestStackConfig {
  const path = "runtimeConfig.testStack";
  const stack = object(value, path);
  refuseUnknownFields(stack, path, [
    "id",
    "generation",
    "network",
    "tld",
    "relay",
    "assetHub",
    "people",
    "bulletin",
    "reservedValues",
    "hopNodes",
  ]);
  const chain = (role: string) =>
    hash(
      object(stack[role], `${path}.${role}`).genesisHash,
      `${path}.${role}.genesisHash`,
    );
  const reserved =
    stack.reservedValues == null
      ? {}
      : object(stack.reservedValues, `${path}.reservedValues`);
  refuseUnknownFields(reserved, `${path}.reservedValues`, [
    "allowed",
    "extraGenesisHashes",
    "extraTlds",
  ]);
  if (reserved.allowed != null && typeof reserved.allowed !== "boolean")
    throw new Error(`${path}.reservedValues.allowed must be a boolean`);
  const extra = reserved.extraGenesisHashes ?? [];
  if (!Array.isArray(extra))
    throw new Error(
      `${path}.reservedValues.extraGenesisHashes must be an array`,
    );
  return {
    identity: {
      id: requiredString(stack.id, `${path}.id`),
      generation: requiredString(stack.generation, `${path}.generation`),
    },
    network: requiredString(stack.network, `${path}.network`),
    tld: requiredString(stack.tld, `${path}.tld`),
    chains: {
      relay: stack.relay == null ? undefined : chain("relay"),
      assetHub: chain("assetHub"),
      people: chain("people"),
      bulletin: chain("bulletin"),
    },
    hopNodes: strings(stack.hopNodes, `${path}.hopNodes`),
    reservedValues: {
      allowed: reserved.allowed ?? false,
      extraGenesisHashes: extra.map((entry, index) =>
        hash(entry, `${path}.reservedValues.extraGenesisHashes[${index}]`),
      ),
      extraTlds: strings(
        reserved.extraTlds,
        `${path}.reservedValues.extraTlds`,
      ),
    },
  };
}

/** Translate host configuration into the generated records; Rust validates its domain rules. */
export function hostConfiguration(
  bindings: CoreBindings,
  value: unknown,
): WebHostConfiguration | TestingHostConfiguration {
  const config = object(value, "hostConfig");
  const host = object(config.host, "runtimeConfig.host");
  const platform =
    config.platform == null
      ? {}
      : object(config.platform, "runtimeConfig.platform");
  const pairing =
    config.pairing == null
      ? undefined
      : object(config.pairing, "runtimeConfig.pairing");
  const platformName = host.platform ?? "Unknown";
  if (
    platformName !== "Web" &&
    platformName !== "Android" &&
    platformName !== "Ios" &&
    platformName !== "Desktop" &&
    platformName !== "Cli" &&
    platformName !== "Unknown"
  ) {
    throw new Error(
      "runtimeConfig.host.platform must be one of Web, Android, Ios, Desktop, Cli, or Unknown",
    );
  }
  const converters = createBindingConverters(bindings);
  const stack = (() => {
    if (config.testStack != null && "Test" in bindings.HostStack) {
      return new bindings.HostStack.Test({
        stack: testStackConfiguration(config.testStack),
      });
    }
    const bundled = object(config.stack, "runtimeConfig.stack");
    refuseUnknownFields(bundled, "runtimeConfig.stack", [
      "config",
      "descriptor",
    ]);
    return new bindings.HostStack.Bundled({
      stack: {
        config: bytes(bundled.config, "runtimeConfig.stack.config"),
        descriptor: bytes(bundled.descriptor, "runtimeConfig.stack.descriptor"),
      },
    });
  })();
  return {
    host: {
      name: requiredString(host.name, "runtimeConfig.host.name"),
      icon: optionalString(host.icon, "runtimeConfig.host.icon"),
      version: optionalString(host.version, "runtimeConfig.host.version"),
      platform: converters.toHostPlatform(platformName),
    },
    platform: {
      kind: optionalString(platform.type, "runtimeConfig.platform.type"),
      version: optionalString(
        platform.version,
        "runtimeConfig.platform.version",
      ),
    },
    pairingDeeplinkScheme: pairing
      ? requiredString(
          pairing.deeplinkScheme,
          "runtimeConfig.pairing.deeplinkScheme",
        )
      : "",
    stack,
  };
}
