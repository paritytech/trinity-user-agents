import { asProductId } from "@parity/truapi";
import { expect, test } from "bun:test";
import { SecretKey, SettingsKey } from "./generated/host-callbacks.js";
import { encodeCoreStorageKey } from "./runtime.js";

test("permission storage codecs preserve Rust's shared label scopes", () => {
  const encoded = new Uint8Array([
    2, 24, 99, 97, 108, 108, 101, 114, 4, 24, 116, 97, 114, 103, 101, 116, 2,
  ]);
  const key: SettingsKey = {
    tag: "PermissionAuthorization",
    value: {
      scope: "caller",
      request: {
        tag: "CrossProductSignature",
        value: { target: "target", kind: "Raw" },
      },
    },
  };
  expect({
    decoded: SettingsKey.dec(encoded),
    encoded: SettingsKey.enc(key),
  }).toEqual({ decoded: key, encoded });
});

test("persisted secrets keep their slot numbers and are never settings", () => {
  const keys: [number, SecretKey][] = [
    [0, { tag: "AuthSession" }],
    [1, { tag: "PairingDeviceIdentity" }],
    [3, { tag: "AllowanceKeys", value: { sessionId: "session" } }],
    [
      5,
      { tag: "AutoSigningKey", value: { productId: asProductId("demo.dot") } },
    ],
    [6, { tag: "AutoSigningKeys" }],
    [9, { tag: "DeviceEncryptionKey" }],
    [19, { tag: "PendingSessionRotation" }],
    [23, { tag: "NftReceiveKey", value: { publicKey: new Uint8Array(32) } }],
    [24, { tag: "NftItemSecret", value: { publicKey: new Uint8Array(32) } }],
  ];
  for (const [slot, key] of keys) {
    const encoded = encodeCoreStorageKey(key);
    expect(encoded[0]).toBe(slot);
    expect(SecretKey.dec(encoded)).toEqual(key);
    expect(() => SettingsKey.dec(encoded)).toThrow();
  }
});
