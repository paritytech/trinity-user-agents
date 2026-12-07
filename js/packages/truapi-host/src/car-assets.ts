import * as dagCbor from "@ipld/dag-cbor";
import * as dagPb from "@ipld/dag-pb";
import { blake2b } from "@noble/hashes/blake2.js";
import { sha256 } from "@noble/hashes/sha2.js";
import { UnixFS } from "ipfs-unixfs";
import { CID } from "multiformats/cid";

const RAW = 0x55;
const SHA2_256 = 0x12;
const BLAKE2B_256 = 0xb220;
const MAX_HEADER_BYTES = 1024;

const LIMIT_NAMES = [
  "archiveBytes",
  "blockBytes",
  "blocks",
  "visits",
  "depth",
  "nestedArchives",
  "files",
  "fileBytes",
  "totalBytes",
] as const;

/** Limits apply before allocating output. Block and visit counts span nested CARs. */
export type CarAssetLimits = Readonly<
  Record<(typeof LIMIT_NAMES)[number], number>
>;

export type CarVerificationFailure =
  | "invalidCar"
  | "rootMismatch"
  | "invalidDigest"
  | "unsupportedCodec"
  | "duplicateBlock"
  | "missingBlock"
  | "invalidTree"
  | "limit";

export class CarVerificationError extends Error {
  constructor(
    readonly code: CarVerificationFailure,
    message: string,
  ) {
    super(message);
    this.name = "CarVerificationError";
  }
}

type Node =
  | { kind: "directory"; links: readonly dagPb.PBLink[] }
  | {
      kind: "file";
      data: Uint8Array | undefined;
      links: readonly dagPb.PBLink[];
      sizes: readonly bigint[];
    };

interface Block {
  bytes: Uint8Array;
  node?: Node;
}

interface Budget {
  limits: CarAssetLimits;
  blocks: number;
  visits: number;
}

/** Verify a CARv1 and return owned assets keyed by absolute package paths. */
export function verifyCarAssets(
  archive: Uint8Array,
  trustedCid: string,
  limits: CarAssetLimits,
): ReadonlyMap<string, Uint8Array> {
  for (const name of LIMIT_NAMES) {
    const value = limits[name];
    if (!Number.isSafeInteger(value) || value < 0) {
      throw new CarVerificationError(
        "limit",
        "CAR limits must be nonnegative integers",
      );
    }
  }
  if (limits.depth > 256) {
    throw new CarVerificationError("limit", "CAR depth cannot exceed 256");
  }
  if (
    Object.prototype.toString.call(archive.buffer) ===
    "[object SharedArrayBuffer]"
  ) {
    throw new CarVerificationError(
      "invalidCar",
      "CAR input must not have shared memory",
    );
  }
  if (trustedCid.length > MAX_HEADER_BYTES) {
    throw new CarVerificationError("rootMismatch", "trusted CID is too long");
  }
  let trusted: CID;
  try {
    trusted = CID.parse(trustedCid);
  } catch {
    throw new CarVerificationError("rootMismatch", "trusted CID is not valid");
  }
  const budget = { limits, blocks: 0, visits: 0 };
  let bytes = archive;
  let expected: CID | null = trusted;
  for (let nested = 0; ; nested++) {
    const { root, blocks } = readArchive(bytes, expected, budget);
    const tree = new Tree(blocks, budget);
    const node = tree.node(root, 0);
    if (node.kind === "directory") return tree.assets(node);
    if (nested >= limits.nestedArchives) {
      throw new CarVerificationError("limit", "nested CAR limit exceeded");
    }
    // The outer root authenticates the complete inner archive, including its root.
    bytes =
      node.links.length === 0 && node.data
        ? node.data
        : tree.file(node, 0, limits.archiveBytes);
    expected = null;
  }
}

function* frames(bytes: Uint8Array): Generator<Uint8Array> {
  let offset = 0;
  while (offset < bytes.length) {
    let size = 0;
    for (let factor = 1; ; factor *= 128) {
      const byte = bytes[offset++];
      if (byte === undefined || (factor > 1 && byte === 0)) {
        throw new CarVerificationError(
          "invalidCar",
          "invalid CAR section length",
        );
      }
      size += (byte & 127) * factor;
      if (size > bytes.length - offset || !Number.isSafeInteger(size)) {
        throw new CarVerificationError("invalidCar", "truncated CAR section");
      }
      if (byte < 128) break;
    }
    if (size === 0) {
      throw new CarVerificationError("invalidCar", "empty CAR section");
    }
    yield bytes.subarray(offset, offset + size);
    offset += size;
  }
}

function readArchive(
  archive: Uint8Array,
  expected: CID | null,
  budget: Budget,
) {
  if (archive.length > budget.limits.archiveBytes) {
    throw new CarVerificationError("limit", "CAR byte limit exceeded");
  }
  const sections = frames(archive);
  const first = sections.next();
  if (first.done || first.value.length > MAX_HEADER_BYTES) {
    throw new CarVerificationError(
      "invalidCar",
      "missing or oversized CAR header",
    );
  }
  let header: unknown;
  try {
    header = dagCbor.decode(first.value);
  } catch {
    throw new CarVerificationError("invalidCar", "invalid CAR header");
  }
  if (
    typeof header !== "object" ||
    header === null ||
    !("version" in header) ||
    header.version !== 1 ||
    !("roots" in header) ||
    !Array.isArray(header.roots) ||
    header.roots.length !== 1
  ) {
    throw new CarVerificationError(
      "invalidCar",
      "expected one root in a CARv1 header",
    );
  }
  const root = CID.asCID(header.roots[0]);
  if (!root || (expected && !expected.equals(root))) {
    throw new CarVerificationError(
      "rootMismatch",
      "CAR root does not match the trusted CID",
    );
  }
  const blocks = new Map<string, Block>();
  for (const section of sections) {
    if (++budget.blocks > budget.limits.blocks) {
      throw new CarVerificationError("limit", "CAR block count limit exceeded");
    }
    let cid: CID;
    let bytes: Uint8Array;
    try {
      [cid, bytes] = CID.decodeFirst(section);
    } catch {
      throw new CarVerificationError("invalidCar", "malformed block CID");
    }
    if (bytes.length > budget.limits.blockBytes) {
      throw new CarVerificationError("limit", "CAR block byte limit exceeded");
    }
    if (cid.code !== RAW && cid.code !== dagPb.code) {
      throw new CarVerificationError(
        "unsupportedCodec",
        "expected raw or DAG-PB block",
      );
    }
    const key = cid.toString();
    if (blocks.has(key)) {
      throw new CarVerificationError(
        "duplicateBlock",
        `duplicate CAR block ${key}`,
      );
    }
    const hash = cid.multihash;
    const digest =
      hash.code === SHA2_256
        ? sha256(bytes)
        : hash.code === BLAKE2B_256
          ? blake2b(bytes, { dkLen: 32 })
          : null;
    if (
      !digest ||
      hash.digest.length !== digest.length ||
      !digest.every((byte, index) => byte === hash.digest[index])
    ) {
      throw new CarVerificationError(
        "invalidDigest",
        `invalid digest for CAR block ${key}`,
      );
    }
    blocks.set(key, { bytes });
  }
  return { root, blocks };
}

function decodeNode(cid: CID, { bytes }: Block): Node {
  if (cid.code === RAW)
    return { kind: "file", data: bytes, links: [], sizes: [] };
  let node: dagPb.PBNode;
  let unixfs: UnixFS | undefined;
  try {
    node = dagPb.decode(bytes);
    if (node.Data) unixfs = UnixFS.unmarshal(node.Data);
  } catch {
    throw new CarVerificationError(
      "invalidTree",
      "malformed DAG-PB or UnixFS data",
    );
  }
  if (
    unixfs?.type === "directory" &&
    !unixfs.data?.length &&
    !unixfs.blockSizes.length
  ) {
    return { kind: "directory", links: node.Links };
  }
  if (
    unixfs?.type === "file" ||
    (unixfs?.type === "raw" && !node.Links.length)
  ) {
    if (
      node.Links.length === unixfs.blockSizes.length &&
      node.Links.every(({ Name }) => !Name)
    ) {
      return {
        kind: "file",
        data: unixfs.data,
        links: node.Links,
        sizes: unixfs.blockSizes,
      };
    }
  }
  throw new CarVerificationError(
    "invalidTree",
    "unsupported or inconsistent UnixFS node",
  );
}

class Tree {
  constructor(
    private readonly blocks: Map<string, Block>,
    private readonly budget: Budget,
  ) {}

  node(cid: CID, depth: number): Node {
    if (
      depth > this.budget.limits.depth ||
      ++this.budget.visits > this.budget.limits.visits
    ) {
      throw new CarVerificationError(
        "limit",
        "CAR tree depth or visit limit exceeded",
      );
    }
    const key = cid.toString();
    const block = this.blocks.get(key);
    if (!block)
      throw new CarVerificationError(
        "missingBlock",
        `missing CAR block ${key}`,
      );
    return (block.node ??= decodeNode(cid, block));
  }

  file(root: Node, depth: number, limit: number): Uint8Array {
    const chunks: Uint8Array[] = [];
    let total = 0;
    const collect = (node: Node, level: number) => {
      if (node.kind !== "file") {
        throw new CarVerificationError(
          "invalidTree",
          "UnixFS file links to a directory",
        );
      }
      if (node.data?.length) {
        total += node.data.length;
        if (total > limit)
          throw new CarVerificationError(
            "limit",
            "CAR file byte limit exceeded",
          );
        chunks.push(node.data);
      }
      for (const [index, link] of node.links.entries()) {
        const start = total;
        collect(this.node(link.Hash, level + 1), level + 1);
        if (BigInt(total - start) !== node.sizes[index]) {
          throw new CarVerificationError(
            "invalidTree",
            "incorrect UnixFS chunk size",
          );
        }
      }
    };
    collect(root, depth);
    const bytes = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, offset);
      offset += chunk.length;
    }
    return bytes;
  }

  assets(root: Node): ReadonlyMap<string, Uint8Array> {
    const assets = new Map<string, Uint8Array>();
    const limits = this.budget.limits;
    let total = 0;
    const visit = (node: Node, path: string, depth: number) => {
      if (node.kind === "file") {
        if (assets.size >= limits.files)
          throw new CarVerificationError(
            "limit",
            "CAR file count limit exceeded",
          );
        const bytes = this.file(
          node,
          depth,
          Math.min(limits.fileBytes, limits.totalBytes - total),
        );
        total += bytes.length;
        assets.set(path, bytes);
        return;
      }
      const names = new Set<string>();
      for (const { Name: name, Hash: cid } of node.links) {
        if (
          !name ||
          name.length > 255 ||
          name === "." ||
          name === ".." ||
          /[\\/%?#\u0000-\u001f\u007f]/u.test(name)
        ) {
          throw new CarVerificationError(
            "invalidTree",
            "unsafe or duplicate CAR path component",
          );
        }
        // NFC plus uppercasing approximates case folding. It does not model all
        // Unicode or filesystem case-equivalence rules; use path-safe storage.
        const diskName = name.normalize("NFC").toUpperCase().normalize("NFC");
        if (names.has(diskName)) {
          throw new CarVerificationError(
            "invalidTree",
            "CAR path components collide on disk",
          );
        }
        names.add(diskName);
        visit(this.node(cid, depth + 1), `${path}/${name}`, depth + 1);
      }
    };
    visit(root, "", 0);
    return assets;
  }
}
