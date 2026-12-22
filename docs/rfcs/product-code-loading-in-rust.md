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

The host asks Rust for an SPA or worker. Rust chooses the files. The host implements the [file storage
API](file-storage-api.md) and [HTTP API](http-api.md).

![Rust resolves the manifest and CID, reuses or downloads the archive, and applies approved updates to future launches.](assets/product-code-loading-in-rust/sequence.svg)

### 1. Load the manifest

Rust loads the product manifest for `shop.dot`. An SPA or worker needs two [dotNS records](product-manifest.md).

- **Root manifest.** The `manifest` record at `shop.dot` contains the schema version, display name, description,
  icon and optional trust grants. Its CID identifies the icon.
- **SPA or worker manifest.** Rust reads the `executable` record at `app.shop.dot` for the SPA or
  `worker.shop.dot` for the worker. The worker’s `entrypoint` names the first file to run inside the
  archive, such as `index.js`.

Here’s how Rust resolves the product manifest for the worker.

```rust
// Parse the product ID.
let product_id: ProductId = "shop.dot".parse()?;

// Derive the worker executable ID.
let worker_executable_id: ProductId = product_id.executable(ExecutableKind::Worker)?;

// Read the root and worker records, falling back to dotNS.
let manifest_path: String = product_id.manifest_path();
let product_manifest: ProductManifest =
    if let Ok(Some(records)) = file_storage.read(manifest_path.clone()).await
        && let Ok(manifest) = ProductManifest::parse(&records)
        && manifest.has_records_for(&worker_executable_id)
    {
        manifest
    } else {
        dotns
            .product_manifest(&product_id, &worker_executable_id, CachePolicy::UseCache)
            .await?
    };
```

The manifest cache survives restarts. The dotNS service reuses fresh records and fetches missing or stale ones
from Asset Hub. A failed lookup or invalid entrypoint stops loading.

Rust can use a configured worker URL or installed script only when dotNS confirms there is no published worker. A
development SPA can load its configured URL directly and keeps its product identity.

#### Read the saved CID

The **applied CID** in core storage identifies the archive Rust uses for new launches of an SPA or worker. The
**published CID** identifies the latest archive in the executable’s separate `contenthash` record on dotNS.
While an update awaits approval, new launches still use the previous archive.

```rust
// Select the archive for this worker.
let cid_key = CoreStorageKey::AppliedCid { executable_id: worker_executable_id.clone() };
let archive_cid: Vec<u8> = match callbacks.core_storage_read(cid_key.encode()).await? {
    Some(cid) => cid,
    // Read the contenthash record at worker.shop.dot.
    None => dotns.read_cid(&worker_executable_id).await?,
};
```

If the CID read fails, Rust stops the launch to avoid applying a pending update.

### 2. Load the archive

Rust reuses an archive if its CID has a valid file index. Concurrent launches share one download per CID.

#### Download and unpack a missing archive

Rust requests the archive by CID from the configured IPFS gateway. For a directory, it requests a
[CAR v1 archive](https://ipld.io/specs/transport/car/carv1/). Rust starts at the selected root CID, verifies
each block against its CID and follows [UnixFS](https://specs.ipfs.tech/unixfs/) links to reconstruct the files.

Rust rejects the archive if any file has an absolute path or a path that escapes the archive directory, such as
`../other-product/index.js`. It checks each path before writing the file and writes the index last so an
incomplete archive cannot count as a cache hit.

#### Save the first revision

If the SPA or worker has no applied CID, Rust saves the matching manifest and CID before launch. The archive must
be ready, whether Rust found it on disk or downloaded it.

```rust
// Save the manifest before applying the CID.
file_storage.write(manifest_path, product_manifest.to_bytes()?).await?;
callbacks.core_storage_write(cid_key.encode(), archive_cid.clone()).await?;
```

If either write fails, Rust stops the launch.

#### Read files from the selected CID

Rust pairs the executable manifest with its archive at launch. Every file request uses that archive until the SPA
or worker closes or reloads. A worker cannot start if its entry module is missing. If an SPA loads its checkout
script after an update, the script still comes from the archive that supplied the HTML.

The host intercepts the WebView request and calls `resolve` on the SPA’s archive handle. It passes the URL path
and whether the request is a main-frame navigation. For directory archives, a navigation to `/orders/42` can fall
back to `index.html`. A missing script returns HTTP 404.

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
    pub file: Arc<dyn ByteSource>,
}
```

### 3. Check for updates and refresh

#### Compare the published CID

After a cached launch, Rust refreshes the executable manifest and reads `contenthash` again. If the published CID
matches the applied CID, Rust reuses the archive.

If the CIDs differ, Rust prepares the published archive through step 2. While the update is pending, new launches
still use the applied CID. A failed refresh leaves that revision usable.

#### Apply the revision

After host approval, Rust saves the manifest and CID in the same order as on first launch. New launches use the
update once the CID write succeeds. Running SPAs and workers keep their archive handles. Rust removes the archive
once no applied or pending revision, open handle or unfinished read needs it.

## Trade-offs

- Keeping an old revision readable costs disk space. Reopening the latest archive on every request risks mixing
  versions.
- Returning content through the native bindings can add copies. Returning file paths would require each host to
  enforce path restrictions.

## Open questions

- If a legacy SPA and worker share an archive, must the worker wait for the last SPA instance to close before
  switching revisions?
- Can hosts stream large assets efficiently through the file handle?
- When a user has explicitly selected a development SPA, should a failed connection show an error or offer to
  reopen the published SPA?
- How should Rust recover if the host stops between writing the manifest file and saving the CID in core storage?
