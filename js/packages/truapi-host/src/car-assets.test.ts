import { expect, test } from "bun:test";
import { encode as cbor } from "@ipld/dag-cbor";
import * as dagPb from "@ipld/dag-pb";
import { blake2b } from "@noble/hashes/blake2.js";
import { sha256 } from "@noble/hashes/sha2.js";
import { UnixFS } from "ipfs-unixfs";
import { CID } from "multiformats/cid";
import { create as multihash } from "multiformats/hashes/digest";
import {
  CarVerificationError,
  verifyCarAssets,
  type CarAssetLimits,
  type CarVerificationFailure,
} from "./car-assets.js";

interface Block {
  cid: CID;
  bytes: Uint8Array;
}

const limits: CarAssetLimits = {
  archiveBytes: 8192,
  blockBytes: 4096,
  blocks: 16,
  visits: 16,
  depth: 8,
  nestedArchives: 2,
  files: 8,
  fileBytes: 1024,
  totalBytes: 2048,
};

const encode = (text: string) => new TextEncoder().encode(text);

function raw(bytes: Uint8Array, blake = false): Block {
  const hash = blake
    ? multihash(0xb220, blake2b(bytes, { dkLen: 32 }))
    : multihash(0x12, sha256(bytes));
  return { cid: CID.createV1(0x55, hash), bytes };
}

function unixfs(data: UnixFS, links: dagPb.PBLink[]): Block {
  const bytes = dagPb.encode(
    dagPb.prepare({ Data: data.marshal(), Links: links }),
  );
  return {
    cid: CID.createV1(dagPb.code, multihash(0x12, sha256(bytes))),
    bytes,
  };
}

function directory(...links: Array<[string, Block]>): Block {
  return unixfs(
    new UnixFS({ type: "directory" }),
    links.map(([Name, block]) => ({ Name, Hash: block.cid })),
  );
}

function file(
  chunks: readonly Block[],
  sizes = chunks.map(({ bytes }) => BigInt(bytes.length)),
): Block {
  return unixfs(
    new UnixFS({ type: "file", blockSizes: sizes }),
    chunks.map(({ cid }) => ({ Hash: cid })),
  );
}

function frame(...parts: Uint8Array[]): Uint8Array {
  let length = parts.reduce((total, part) => total + part.length, 0);
  const prefix: number[] = [];
  while (length >= 128) {
    prefix.push((length % 128) + 128);
    length = Math.floor(length / 128);
  }
  return Uint8Array.from([
    ...prefix,
    length,
    ...parts.flatMap((part) => [...part]),
  ]);
}

function car(roots: CID[], ...blocks: Block[]): Uint8Array {
  return Uint8Array.from([
    ...frame(cbor({ version: 1, roots })),
    ...blocks.flatMap(({ cid, bytes }) => [...frame(cid.bytes, bytes)]),
  ]);
}

function rejects(code: CarVerificationFailure, check: () => unknown) {
  try {
    check();
  } catch (error) {
    expect(error).toBeInstanceOf(CarVerificationError);
    if (error instanceof CarVerificationError) expect(error.code).toBe(code);
    return;
  }
  throw new Error(`expected ${code}`);
}

test("verifies nested directories and reassembles UnixFS files in link order", () => {
  const chunk = raw(encode("abc"));
  const tail = raw(encode("xyz"));
  const program = file([chunk, tail, chunk]);
  const child = directory(["app.polkavm", program]);
  const root = directory(["assets", child]);
  const bytes = car([root.cid], root, child, program, chunk, tail);
  const assets = verifyCarAssets(bytes, root.cid.toString(), limits);
  bytes.fill(0);
  const decoder = new TextDecoder();
  expect(
    [...assets].map(([path, data]) => [path, decoder.decode(data)]),
  ).toEqual([["/assets/app.polkavm", "abcxyzabc"]]);
});

test("unwraps raw and chunked root archives without treating raw assets as archives", () => {
  const payload = raw(
    dagPb.encode(dagPb.prepare({ Data: encode("not UnixFS"), Links: [] })),
  );
  const root = directory(["payload.bin", payload]);
  const inner = car([root.cid], root, payload);
  const wrapper = raw(inner, true);
  const left = raw(inner.subarray(0, 50));
  const right = raw(inner.subarray(50));
  const chunked = file([left, right]);
  for (const [outer, ...blocks] of [[wrapper], [chunked, left, right]]) {
    if (!outer) throw new Error("missing fixture root");
    expect(
      verifyCarAssets(
        car([outer.cid], outer, ...blocks),
        outer.cid.toString(),
        limits,
      ).get("/payload.bin"),
    ).toEqual(payload.bytes);
  }
  const archiveFile = raw(inner);
  const tree = directory(["asset.car", archiveFile]);
  expect(
    verifyCarAssets(
      car([tree.cid], tree, archiveFile),
      tree.cid.toString(),
      limits,
    ).get("/asset.car"),
  ).toEqual(inner);
});

test("rejects substituted roots, forged blocks, duplicate blocks and truncated sections", () => {
  const asset = raw(encode("authentic"));
  const root = directory(["index.html", asset]);
  const replacement = raw(encode("untrusted"));
  rejects("rootMismatch", () =>
    verifyCarAssets(
      car([root.cid], root, asset),
      replacement.cid.toString(),
      limits,
    ),
  );
  rejects("invalidDigest", () =>
    verifyCarAssets(
      car([root.cid], root, asset, {
        cid: replacement.cid,
        bytes: asset.bytes,
      }),
      root.cid.toString(),
      limits,
    ),
  );
  rejects("duplicateBlock", () =>
    verifyCarAssets(
      car([root.cid], root, asset, asset),
      root.cid.toString(),
      limits,
    ),
  );
  rejects("invalidCar", () =>
    verifyCarAssets(
      car([root.cid], root, asset).subarray(0, -1),
      root.cid.toString(),
      limits,
    ),
  );
  rejects("invalidCar", () =>
    verifyCarAssets(
      car([root.cid, asset.cid], root, asset),
      root.cid.toString(),
      limits,
    ),
  );
});

test("rejects missing chunks, inconsistent sizes, unsafe paths and UnixFS links", () => {
  const chunk = raw(encode("data"));
  const leaf = file([chunk]);
  const root = directory(["index.html", leaf]);
  rejects("missingBlock", () =>
    verifyCarAssets(car([root.cid], root, leaf), root.cid.toString(), limits),
  );
  const wrongSize = file([chunk], [40n]);
  const wrongRoot = directory(["index.html", wrongSize]);
  rejects("invalidTree", () =>
    verifyCarAssets(
      car([wrongRoot.cid], wrongRoot, wrongSize, chunk),
      wrongRoot.cid.toString(),
      limits,
    ),
  );
  const symlink = unixfs(
    new UnixFS({ type: "symlink", data: encode("../index.html") }),
    [],
  );
  for (const [tree, ...blocks] of [
    [directory(["..", chunk]), chunk],
    [directory(["%2e%2e", chunk]), chunk],
    [directory(["same", chunk], ["same", chunk]), chunk],
    [directory(["INDEX.html", chunk], ["index.html", chunk]), chunk],
    [directory(["caf\u00e9", chunk], ["cafe\u0301", chunk]), chunk],
    [directory(["redirect", symlink]), symlink],
  ]) {
    if (!tree) throw new Error("missing fixture root");
    rejects("invalidTree", () =>
      verifyCarAssets(
        car([tree.cid], tree, ...blocks),
        tree.cid.toString(),
        limits,
      ),
    );
  }
});

test("bounds traversal and output even when the archive reuses one block", () => {
  const asset = raw(encode("repeat"));
  const repeated = file([asset, asset, asset]);
  const leaf = directory(["one", repeated], ["two", repeated]);
  const root = directory(["files", leaf]);
  const archive = car([root.cid], root, leaf, repeated, asset);
  const cid = root.cid.toString();
  for (const cap of [
    { depth: 2 },
    { visits: 5 },
    { totalBytes: 30 },
    { fileBytes: 10 },
    { files: 1 },
    { blocks: 3 },
    { archiveBytes: 3 },
  ]) {
    rejects("limit", () =>
      verifyCarAssets(archive, cid, { ...limits, ...cap }),
    );
  }
  const wrapped = raw(archive);
  rejects("limit", () =>
    verifyCarAssets(car([wrapped.cid], wrapped), wrapped.cid.toString(), {
      ...limits,
      nestedArchives: 0,
    }),
  );
});
