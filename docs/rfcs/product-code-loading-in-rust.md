---
title: "Product code loading in Rust"
owner: "@pgherveou"
status: draft
---

# RFC — Product code loading in Rust

## Summary

The Rust core loads code for workers and single-page applications (SPAs). Each worker or SPA reads the same
revision until it closes or reloads.

## Motivation

Hosts duplicate the logic for loading product code. Moving it into Rust gives every host the same rules for
caching manifests, selecting archives and applying updates. Workers running in Rust can then load their own assets
directly.

## Vocabulary

- **Executable.** The SPA or worker a product publishes.
- **Product manifest** (`ProductManifest`). The product’s root record and its executable records, collected from
  dotNS.
- **Archive.** Product files published together on Bulletin.
- **Content identifier (CID).** A value that identifies an archive by its contents.
- **Revision.** An executable manifest paired with the CID of its archive.

## Approach

The host asks Rust for an SPA or worker. Rust stores manifests and archive CIDs in its SQLite database.
It uses the host’s [file storage API](file-storage-api.md) for unpacked files and their index, and the
[HTTP API](http-api.md) to download archives.

![Rust loads the revision from SQLite or dotNS, prepares the archive and commits approved updates for future launches.](assets/product-code-loading-in-rust/sequence.svg)

### 1. Load the manifest

Rust loads the product manifest for `shop.dot`. An SPA or worker needs two [manifest records](product-manifest.md)
from dotNS.

- **Root manifest.** The `manifest` record at `shop.dot` contains the schema version, display name, description,
  icon and optional trust grants. Its CID identifies the icon.
- **SPA or worker manifest.** Rust reads the `executable` record at `app.shop.dot` for the SPA or
  `worker.shop.dot` for the worker. The worker’s `entrypoint` names the first file to run inside the
  archive, such as `index.js`.

The executable’s separate `contenthash` record identifies the published archive. Rust reads the executable
manifest and `contenthash` at the same Asset Hub block so an update between reads cannot mix versions.

#### Cache the root manifest and applied revision

The SPA and worker share a root manifest. Each has its own **applied revision**, the executable manifest and
archive CID selected for new launches. Rust stores the manifest as JSON and the CID as bytes in the same row.

```sql
CREATE TABLE product_manifest (
    product_id    TEXT PRIMARY KEY NOT NULL,
    root_manifest TEXT NOT NULL
);

CREATE TABLE applied_revision (
    executable_id       TEXT PRIMARY KEY NOT NULL,
    executable_manifest TEXT NOT NULL,
    archive_cid         BLOB NOT NULL
);
```

Rust records the network and its generation once for the cache. Before using it after a network switch or
chain reset, Rust clears both tables and updates that record in one transaction.

#### Select the worker revision

```rust
// Identify the product and its worker.
let product_id: ProductId = "shop.dot".parse()?;
let worker_executable_id: ProductId = product_id.executable(ExecutableKind::Worker)?;

// Share the root manifest across executables.
let root: RootManifest = match cache.root_manifest(&product_id).await? {
    Some(root) => root,
    None => dotns.root_manifest(&product_id).await?,
};

// Resolve the worker manifest and archive CID together.
let revision: Revision = match cache.applied_revision(&worker_executable_id).await? {
    Some(revision) => revision,
    None => dotns.revision(&worker_executable_id).await?,
};
```

If only the root record is missing, Rust caches it without changing the applied revision. A failed database
read or invalid worker entrypoint stops the launch.

Rust can use a configured worker URL or installed script only when dotNS confirms there is no published worker.
When the user selects a development SPA, Rust loads its URL under the same product ID. If the connection fails,
the host shows the error and offers a retry. Switching to the published SPA requires an explicit user choice.

### 2. Load the archive

Rust reuses an archive if its CID has a valid file index. Concurrent launches share one download per CID.

#### Download and unpack a missing archive

Rust builds the request for the configured IPFS gateway from the archive CID and sends it through the
host’s [HTTP API](http-api.md#2-execute-one-request). For a directory, Rust requests a
[CAR v1 archive](https://ipld.io/specs/transport/car/carv1/). Starting at the selected root CID, Rust verifies
each block against its CID and follows [UnixFS](https://specs.ipfs.tech/unixfs/) links to reconstruct the files.

Rust rejects the archive if any file has an absolute path or a path that escapes the archive directory, such as
`../other-product/index.js`. It checks each path before writing the file and writes the index last so an
incomplete archive cannot count as a cache hit.

#### Save the first revision

On first launch, Rust waits until the archive is ready, then saves the root manifest and applied revision in
one SQLite transaction. If the commit fails, the launch stops.

```rust
// Keep the first revision if two launches race.
let applied: Revision = cache
    .apply_first(&product_id, &root, &worker_executable_id, &revision)
    .await?;
```

#### Read files from the selected CID

Rust pairs the executable manifest with its archive at launch. Every file request uses that archive until the SPA
or worker closes or reloads. A worker cannot start if its entry module is missing. If an SPA loads its checkout
script after an update, the script still comes from the archive that supplied the HTML.

The host intercepts the WebView request and calls `resolve` on the SPA’s archive handle. It passes the URL path
and whether the request is a main-frame navigation. For directory archives, a navigation to `/orders/42` can fall
back to `index.html`. A missing script returns HTTP 404.

For each request, Rust returns the original [byte source](file-storage-api.md#3-read-large-bodies-in-parts)
from the host. This lets the host stream directly to the WebView without passing each chunk through Rust.
The host releases the handle when the request finishes or is cancelled.

```rust
/// Rust binds this handle to one archive until close or reload.
#[uniffi::export]
#[async_trait::async_trait]
pub trait ProductResources: Send + Sync {
    /// Resolve a request within the selected archive.
    ///
    /// Only main-frame navigations may use the SPA fallback.
    /// The host maps `None` to HTTP 404. Storage errors fail the request.
    async fn resolve(
        &self,
        path: String,
        is_main_frame: bool,
    ) -> Result<Option<ProductResource>, HostRejection>;
}

/// A file the host can stream into a WebView response.
#[derive(uniffi::Record)]
pub struct ProductResource {
    /// Media type Rust selected for the resolved file.
    pub mime: String,
    /// The file stays readable while the host holds this handle.
    pub file: FileBody,
}
```

### 3. Check for updates and refresh

#### Compare the published CID

After a cached launch, Rust checks dotNS for a new revision in the background. If the published CID matches
the applied revision’s CID, Rust reuses the archive. Otherwise it prepares the new archive as in step 2.
A failed refresh leaves the applied revision intact.

#### Apply the revision

After host approval, Rust replaces the executable manifest and CID in one SQLite transaction. Until it commits,
new launches use the previous pair. Running SPAs and workers keep their archive handles.

When a legacy SPA and worker share one archive under the product’s base name, one approval covers both.
The worker can [reload](core-owned-worker-management.md#replacement-and-recovery) with the approved revision
while the SPA keeps its previous handle.

Rust removes an archive once no applied or pending revision, open handle or unfinished read needs it.

## Trade-offs

- Keeping an old revision readable costs disk space. Reopening the latest archive on every request risks mixing
  versions.
- A file handle keeps the selected file open for the duration of a request. The host must release it even
  when the WebView cancels the request.
