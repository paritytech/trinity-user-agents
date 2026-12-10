import assert from "node:assert/strict";
import { test } from "node:test";

import { parseProductId, ProductIdError } from "@parity/truapi-host/product-id";

test("normalizes product identity without choosing a host stack", () => {
  const cases = [
    ["peopl.dot", "peopl.dot"],
    [" PEOPL.DOT ", "peopl.dot"],
    ["\u00a0App.Peopl.DOT\u2003", "app.peopl.dot"],
    ["Worker.Arena.Coinflip.PASEO", "worker.arena.coinflip.paseo"],
    ["worker.truapi-playground.paseo", "worker.truapi-playground.paseo"],
    ["browse.fork", "browse.fork"],
    ["game.paseo", "game.paseo"],
    ["browse.com", "browse.com"],
    ["dim2-two.x1", "dim2-two.x1"],
    ["localhost", "localhost"],
    ["\tLOCALHOST:3000\n", "localhost:3000"],
    ["localhost:00080", "localhost:00080"],
    ["localhost:65536", "localhost:65536"],
    ["localhosting.dot", "localhosting.dot"],
    [
      "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.dot",
      "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.dot",
    ],
  ];
  assert.deepEqual(
    cases.map(([input]) => parseProductId(input)),
    cases.map(([, expected]) => expected),
  );
});

test("rejects malformed identities with the canonical error type", () => {
  for (const input of [
    "browse",
    "browse.",
    ".dot",
    "dim2..dot",
    "../../etc/passwd.dot",
    "https://peopl.dot",
    "a b c.dot",
    " Bad_ID.DOT ",
    "-dim2.dot",
    "dim2-.dot",
    "browse.my_tld",
    "t\u00e9st.dot",
    "\uff44\uff49\uff4d2.dot",
    "LOCALHOST.DOT",
    "localhost:",
    "localhost:80a",
    "localhost:3000.evil.dot",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.dot",
    "dim2\u0000.dot",
    "\u202edim2.dot",
    "dim2\u200b.dot",
  ]) {
    assert.throws(
      () => parseProductId(input),
      ProductIdError.Invalid.instanceOf,
    );
  }
  assert.throws(() => parseProductId("not a product"), {
    tag: "Invalid",
    message:
      'ProductIdError.Invalid: product_id must be a name of DNS labels ending in a TLD, or a localhost identifier, got "not a product"',
  });
});

test("distinguishes empty identities from malformed identities", () => {
  for (const input of ["", " ", "\t\n"]) {
    assert.throws(() => parseProductId(input), {
      tag: "Empty",
      message: "ProductIdError.Empty: product_id must not be empty",
    });
  }
});

test("checks the normalized byte limit without truncating identity", () => {
  const label = "a".repeat(63);
  const atLimit = `${label}.${label}.${label}.${"a".repeat(62)}.a`;
  const overLimit = `${label}.${label}.${label}.${label}.a`;
  assert.equal(parseProductId(` ${atLimit.toUpperCase()} `), atLimit);
  for (const [input, bytes] of [
    [overLimit, 257],
    ["é".repeat(129), 258],
  ]) {
    assert.throws(() => parseProductId(input), {
      tag: "TooLong",
      message: `ProductIdError.TooLong: product_id must be at most 256 bytes, got ${bytes}`,
    });
  }
});
