import { expect, test } from "bun:test";
import {
  DotAppLifecycle,
  type DotAppBinding,
  type DotAppInstallation,
} from "./dot-app-lifecycle.js";

const productId = "example.dot";
const first = { cid: "first" };
const second = { cid: "second" };
const third = { cid: "third" };

function fixture(
  fetchVerified: (cid: string) => Promise<string>,
  beforePublish?: (cid: string) => Promise<void>,
  afterRead?: () => Promise<void>,
) {
  const installations = new Map<string, DotAppInstallation<typeof first>>();
  const packages = new Map<string, string>();
  const documents = new Map<string, DotAppBinding<typeof first> | null>();
  const lifecycle = new DotAppLifecycle({
    installations: {
      read: async (product) => {
        const snapshot = installations.get(product) ?? null;
        await afterRead?.();
        return snapshot;
      },
      compareAndSwap: async (product, revision, next) => {
        await beforePublish?.(next.active.cid);
        if ((installations.get(product)?.revision ?? null) !== revision) {
          return false;
        }
        if (!packages.has(next.active.cid)) {
          throw new Error("uncommitted package cannot be activated");
        }
        installations.set(product, next);
        return true;
      },
    },
    packages: {
      readVerified: async (cid) => packages.get(cid) ?? null,
      fetchVerified,
      commitVerified: async (cid, value) => {
        packages.set(cid, value);
      },
    },
    bindings: {
      read: async (document) => documents.get(document) ?? null,
      bindIfUnbound: async (document, binding) => {
        if (documents.get(document) !== null) return false;
        documents.set(document, binding);
        return true;
      },
    },
  });
  return { lifecycle, installations, packages, documents };
}

const content = async (cid: string) => `package:${cid}`;

test("live documents keep their release across updates and repair only that CID", async () => {
  const { lifecycle, packages, documents } = fixture(content);
  await lifecycle.install({ productId, release: first });
  documents.set("old-document", null);
  await lifecycle.pin({ productId, documentId: "old-document" });
  await lifecycle.update({ productId, expectedRevision: 1, release: second });
  documents.set("new-document", null);
  expect(
    await lifecycle.pin({ productId, documentId: "new-document" }),
  ).toEqual({
    release: second,
    packageValue: "package:second",
  });

  packages.delete(first.cid);
  expect(
    await lifecycle.readPinned({ productId, documentId: "old-document" }),
  ).toEqual({
    release: first,
    packageValue: "package:first",
  });
  expect(packages.get(first.cid)).toBe("package:first");
  expect(
    await lifecycle.pin({ productId: "other.dot", documentId: "old-document" }),
  ).toBeNull();
  expect(
    await lifecycle.pin({ productId, documentId: "closed-document" }),
  ).toBeNull();
});

test("rollback restores one prior release and live pins outlive the rollback target", async () => {
  const { lifecycle, documents, packages } = fixture(content);
  await lifecycle.install({ productId, release: first });
  documents.set("first-document", null);
  await lifecycle.pin({ productId, documentId: "first-document" });
  await lifecycle.update({ productId, expectedRevision: 1, release: second });
  await lifecycle.update({ productId, expectedRevision: 2, release: third });
  packages.delete(second.cid);
  expect(await lifecycle.rollback({ productId, expectedRevision: 3 })).toEqual({
    kind: "applied",
    installation: { revision: 4, active: second, previous: third },
  });
  expect(packages.get(second.cid)).toBe("package:second");

  const binding = documents.get("first-document");
  if (!binding) throw new Error("first release was not pinned");
  expect(await lifecycle.retainedDotAppCids(productId, [binding])).toEqual(
    new Set(["first", "second", "third"]),
  );
  documents.delete("first-document");
  expect(await lifecycle.retainedDotAppCids(productId, [])).toEqual(
    new Set(["second", "third"]),
  );
});

test("cleanup retains packages committed before their installation pointer is published", async () => {
  for (const active of [null, first]) {
    const publishing = Promise.withResolvers<void>();
    const resume = Promise.withResolvers<void>();
    const { lifecycle, packages } = fixture(
      content,
      async (cid) => {
        if (cid === second.cid) {
          publishing.resolve();
          await resume.promise;
        }
      },
    );
    if (active) await lifecycle.install({ productId, release: active });
    const pending = active
      ? lifecycle.update({ productId, expectedRevision: 1, release: second })
      : lifecycle.install({ productId, release: second });
    await publishing.promise;
    try {
      expect(packages.has(second.cid)).toBe(true);
      const retained = await lifecycle.retainedDotAppCids(productId, []);
      for (const cid of packages.keys())
        if (!retained.has(cid)) packages.delete(cid);
    } finally {
      resume.resolve();
    }
    expect(await pending).toMatchObject({
      kind: "applied",
      installation: { active: second },
    });
    expect(packages.get(second.cid)).toBe("package:second");
  }
});

test("cleanup keeps a CID whose publication finishes during the installation read", async () => {
  const publishing = Promise.withResolvers<void>();
  const finishPublish = Promise.withResolvers<void>();
  const reading = Promise.withResolvers<void>();
  const finishRead = Promise.withResolvers<void>();
  let collecting = false;
  const { lifecycle } = fixture(
    content,
    async (cid) => {
      if (cid !== second.cid) return;
      publishing.resolve();
      await finishPublish.promise;
    },
    async () => {
      if (!collecting) return;
      reading.resolve();
      await finishRead.promise;
    },
  );
  await lifecycle.install({ productId, release: first });
  const pending = lifecycle.update({
    productId,
    expectedRevision: 1,
    release: second,
  });
  await publishing.promise;
  collecting = true;
  const retained = lifecycle.retainedDotAppCids(productId, []);
  await reading.promise;
  finishPublish.resolve();
  try {
    expect(await pending).toMatchObject({ kind: "applied" });
  } finally {
    finishRead.resolve();
  }
  expect(await retained).toEqual(new Set(["first", "second"]));
});

test("install reports an existing different release without silently updating", async () => {
  const { lifecycle } = fixture(content);
  await lifecycle.install({ productId, release: first });
  expect(await lifecycle.install({ productId, release: second })).toEqual({
    kind: "alreadyInstalled",
    installation: { revision: 1, active: first, previous: null },
  });
});

test("an update that loses the installation CAS cannot overwrite the winner", async () => {
  const fetching = Promise.withResolvers<void>();
  const resume = Promise.withResolvers<void>();
  const { lifecycle, installations } = fixture(async (cid) => {
    if (cid === second.cid) {
      fetching.resolve();
      await resume.promise;
    }
    return content(cid);
  });
  await lifecycle.install({ productId, release: first });
  const stalled = lifecycle.update({
    productId,
    expectedRevision: 1,
    release: second,
  });
  await fetching.promise;
  try {
    await lifecycle.update({ productId, expectedRevision: 1, release: third });
  } finally {
    resume.resolve();
  }
  expect(await stalled).toEqual({ kind: "stale" });
  expect(installations.get(productId)).toEqual({
    revision: 2,
    active: third,
    previous: first,
  });
});

test("failed verification does not activate the candidate or clear the old pin", async () => {
  const { lifecycle, installations, documents } = fixture(async (cid) => {
    if (cid === second.cid) throw new Error("content mismatch");
    return content(cid);
  });
  await lifecycle.install({ productId, release: first });
  documents.set("document", null);
  await lifecycle.pin({ productId, documentId: "document" });
  await expect(
    lifecycle.update({ productId, expectedRevision: 1, release: second }),
  ).rejects.toThrow("content mismatch");
  expect(installations.get(productId)).toEqual({
    revision: 1,
    active: first,
    previous: null,
  });
  expect(
    await lifecycle.readPinned({ productId, documentId: "document" }),
  ).toEqual({
    release: first,
    packageValue: "package:first",
  });
});
