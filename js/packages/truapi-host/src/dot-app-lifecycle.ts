/** A trusted release descriptor. `cid` is the canonical verified content identifier. */
export interface DotAppRelease {
  readonly cid: string;
}

/** A committed pointer and one rollback target. Revisions start at one. */
export interface DotAppInstallation<Release extends DotAppRelease> {
  readonly revision: number;
  readonly active: Release;
  readonly previous: Release | null;
}

/** Product and release bound to one live document. */
export interface DotAppBinding<Release extends DotAppRelease> {
  readonly productId: string;
  readonly release: Release;
}

export interface DotAppInstallations<Release extends DotAppRelease> {
  read(productId: string): Promise<DotAppInstallation<Release> | null>;
  /** Compare and publish atomically. A null revision matches no installation. */
  compareAndSwap(
    productId: string,
    expectedRevision: number | null,
    next: DotAppInstallation<Release>,
  ): Promise<boolean>;
}

export interface DotAppPackages<Package> {
  /** Return verified bytes for exactly this CID, or null if absent or corrupt. */
  readVerified(cid: string): Promise<Package | null>;
  /** Fetch and verify this exact CID. Reject if verification fails. */
  fetchVerified(cid: string): Promise<Package>;
  /** Atomically commit verified content; a commit for an existing CID is idempotent. */
  commitVerified(cid: string, value: Package): Promise<void>;
}

export interface DotAppBindings<Release extends DotAppRelease> {
  read(documentId: string): Promise<DotAppBinding<Release> | null>;
  /** Bind only a live, unbound document. A document ID must never be reused. */
  bindIfUnbound(
    documentId: string,
    binding: DotAppBinding<Release>,
  ): Promise<boolean>;
}

export interface DotAppLifecycleOptions<
  Release extends DotAppRelease,
  Package,
> {
  readonly installations: DotAppInstallations<Release>;
  readonly packages: DotAppPackages<Package>;
  readonly bindings: DotAppBindings<Release>;
}

export type DotAppChange<Release extends DotAppRelease> =
  | {
      readonly kind: "applied" | "unchanged" | "alreadyInstalled";
      readonly installation: DotAppInstallation<Release>;
    }
  | { readonly kind: "stale" | "notInstalled" | "noRollback" };

export interface PinnedDotApp<Release extends DotAppRelease, Package> {
  readonly release: Release;
  readonly packageValue: Package;
}

/** Changes release pointers without changing the package of a live document. */
export class DotAppLifecycle<Release extends DotAppRelease, Package> {
  private readonly inFlight = new Map<string, number>();

  constructor(
    private readonly options: DotAppLifecycleOptions<Release, Package>,
  ) {}

  /** Include the active, rollback, and document CIDs plus packages being published. */
  async retainedDotAppCids(
    productId: string,
    bindings: Iterable<DotAppBinding<Release>>,
  ): Promise<ReadonlySet<string>> {
    const cids = new Set(this.inFlight.keys());
    // A publication that leaves inFlight while the read is pending may not be
    // visible in the returned installation yet.
    const installation = await this.options.installations.read(productId);
    if (installation) {
      cids.add(installation.active.cid);
      if (installation.previous) cids.add(installation.previous.cid);
    }
    for (const binding of bindings) cids.add(binding.release.cid);
    return cids;
  }

  /** Install once. Reopening an installed product recovers its active CID. */
  async install({
    productId,
    release,
  }: {
    productId: string;
    release: Release;
  }): Promise<DotAppChange<Release>> {
    const { installations } = this.options;
    const current = await installations.read(productId);
    if (current !== null) {
      if (current.active.cid !== release.cid) {
        return { kind: "alreadyInstalled", installation: current };
      }
      await this.packageFor(current.active);
      return { kind: "unchanged", installation: current };
    }
    return this.publish(productId, null, {
      revision: 1,
      active: release,
      previous: null,
    });
  }

  /** Change the active release only if the caller's installation revision still holds. */
  update({
    productId,
    expectedRevision,
    release,
  }: {
    productId: string;
    expectedRevision: number;
    release: Release;
  }): Promise<DotAppChange<Release>> {
    return this.change(productId, expectedRevision, () => release);
  }

  /** Restore the single retained release without resolving the mutable name. */
  rollback({
    productId,
    expectedRevision,
  }: {
    productId: string;
    expectedRevision: number;
  }): Promise<DotAppChange<Release>> {
    return this.change(productId, expectedRevision, ({ previous }) => previous);
  }

  /** Pin the active release to a new document, or read its existing pin. */
  async pin({
    productId,
    documentId,
  }: {
    productId: string;
    documentId: string;
  }): Promise<PinnedDotApp<Release, Package> | null> {
    const { bindings, installations } = this.options;
    const current = await bindings.read(documentId);
    if (current) return this.openBinding(current, productId);
    const install = await installations.read(productId);
    if (!install) return null;
    const release = install.active;
    return this.retain(release.cid, async () => {
      const packageValue = await this.packageFor(release);
      if (await bindings.bindIfUnbound(documentId, { productId, release })) {
        return { release, packageValue };
      }
      return this.readPinned({ productId, documentId });
    });
  }

  /** Read the package of a live document without consulting the active release. */
  async readPinned({
    productId,
    documentId,
  }: {
    productId: string;
    documentId: string;
  }): Promise<PinnedDotApp<Release, Package> | null> {
    const binding = await this.options.bindings.read(documentId);
    return binding ? this.openBinding(binding, productId) : null;
  }

  private async openBinding(
    { productId: boundProduct, release }: DotAppBinding<Release>,
    productId: string,
  ): Promise<PinnedDotApp<Release, Package> | null> {
    return boundProduct === productId
      ? { release, packageValue: await this.packageFor(release) }
      : null;
  }

  private async change(
    productId: string,
    expectedRevision: number,
    select: (current: DotAppInstallation<Release>) => Release | null,
  ): Promise<DotAppChange<Release>> {
    const { installations } = this.options;
    const current = await installations.read(productId);
    if (!current) return { kind: "notInstalled" };
    if (current.revision !== expectedRevision) return { kind: "stale" };
    const release = select(current);
    if (!release) return { kind: "noRollback" };
    if (release.cid === current.active.cid) {
      return { kind: "unchanged", installation: current };
    }
    return this.publish(productId, expectedRevision, {
      revision: current.revision + 1,
      active: release,
      previous: current.active,
    });
  }

  private publish(
    productId: string,
    expectedRevision: number | null,
    next: DotAppInstallation<Release>,
  ): Promise<DotAppChange<Release>> {
    return this.retain(next.active.cid, async () => {
      await this.packageFor(next.active);
      return (await this.options.installations.compareAndSwap(
        productId,
        expectedRevision,
        next,
      ))
        ? { kind: "applied", installation: next }
        : { kind: "stale" };
    });
  }

  private async retain<T>(cid: string, publish: () => Promise<T>): Promise<T> {
    this.inFlight.set(cid, (this.inFlight.get(cid) ?? 0) + 1);
    try {
      return await publish();
    } finally {
      const count = this.inFlight.get(cid);
      if (count === 1) this.inFlight.delete(cid);
      else if (count !== undefined) this.inFlight.set(cid, count - 1);
    }
  }

  private async packageFor({ cid }: Release): Promise<Package> {
    const { packages } = this.options;
    const cached = await packages.readVerified(cid);
    if (cached !== null) return cached;
    const verified = await packages.fetchVerified(cid);
    await packages.commitVerified(cid, verified);
    return verified;
  }
}
