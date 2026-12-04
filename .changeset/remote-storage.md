---
"@parity/truapi": major
"@parity/truapi-host": major
---

Products can keep a persistent filesystem through `truapi.remoteStorage`: `store`, `read`, `describe`, `list`,
`remove`, `move`, `getPlan`, `quotePlan`, `setPlan` and `storeChunk`. `store` pulls the bytes, emitting `NeedChunk`
items that the product answers with `storeChunk`, reports path and quota errors before the first chunk, and ends with
`Stored { version }` once the provider has signed a commitment covering the new tree. `storeFile(truapi.remoteStorage,
path, source)` answers those requests from a `Blob` or `File`, a `ReadableStream` with a given length, or a
`Uint8Array`, and resolves with the version. `list` pages through a directory, optionally recursively; `describe`
reports a file's size, content type and version or a directory's entry count; `move` moves a file or directory without
copying content and never overwrites. Directories exist only while they have entries. A directory holds at most 1024
entries, a path segment is 1 to 256 bytes, and a path is at most 4096 bytes. Timestamps are seconds since the Unix
epoch.

The tree is web3-storage's `storage-formats` layout, and every file and directory is encrypted with a key every device of
the user derives for the product, so no backend sees names or contents. Two backends keep it, and products never learn
which. A product starts on Levity: each blob is a Bulletin `store` signed by the product's Bulletin allowance, the
quota `Preimage.submit` also uses, and the root is kept on the device that wrote it, since Bulletin has no place for it
yet. A product with a Capacity bucket stays on Capacity, where the root is the bucket's last leaf and every device of
the user finds the same files.

`setPlan` takes the total bytes, the date to stay funded until and `maxPrice`. A target free storage meets is a free
plan on Levity, at most one retention period long: the user approves it, the authorization is extended, and the tree's
blobs are renewed until the plan ends. Otherwise, when `maxPrice` allows a price and the product has no files on Levity,
it opens, extends or tops up a Capacity agreement after the user approves the price. Any other target fails with
`NotAvailable { latestFundedUntil }`, never shortened. `quotePlan` returns what `setPlan` would charge for the same
target, when it starts and until when the price holds, without prompting or paying. `getPlan` returns `None` without a
plan.

`store`, `move` and `remove` need the new `RemotePermission::RemoteStorageWrite`. A host that maps every
`RemotePermission` handles it; the iOS and Android hosts never receive it, since they install no remote storage host.

A host serves the API by installing a `RemoteStorageHost` with `HostRuntime::set_remote_storage_host`. Without one, every
method answers `Unsupported`; on a stack that names no `Web3Storage` chain and `storage-provider` service, products stay
on Levity.
`truapi-host` installs one on both roles. Payment is not wired up yet: the bucket's account pays from its own balance.
Renewal prompts, smaller plans, moving files from Levity to Capacity, finding a Levity tree from a second device, files
over 16 GiB and reclaiming space are not implemented yet.
