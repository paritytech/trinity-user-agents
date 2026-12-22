---
title: "File storage API"
owner: "@pgherveou"
status: draft
---

# RFC — File storage API

## Summary

Rust reads, writes and removes files in a private directory through a host-provided `FileStorage` interface.

## Motivation

The host knows where the platform stores private files. Rust decides what to store, when a file is usable and when
to remove it. Every feature can use the same three operations.

## Vocabulary

- **Storage root.** The private directory the host assigns to the core.
- **Relative path.** A file or directory name resolved inside that root.
- **Byte source.** A handle that lets a reader request part of a file without copying the entire file across
  UniFFI.

## Approach

### 1. Access private files

The host implements this UniFFI trait. Rust supplies relative paths. The host rejects absolute paths and any
traversal or symlink that would escape the storage root.

```rust
/// Host file operations. All paths stay inside the private storage directory.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait FileStorage: Send + Sync {
    /// Return the file bytes, None for a missing file, or an I/O error.
    async fn read(&self, path: String) -> Result<Option<Vec<u8>>, HostRejection>;

    /// Create parent directories and atomically write one file.
    /// On failure, keep any previous contents.
    async fn write(&self, path: String, bytes: Vec<u8>) -> Result<(), HostRejection>;

    /// Remove a file or directory tree. A missing path is already removed.
    async fn remove(&self, path: String) -> Result<(), HostRejection>;
}
```

### 2. Replace a file safely

A reader sees either the previous complete file or the new one. If a write fails, the host discards any partial
data. A successful write replaces one file. Rust coordinates changes across multiple files.

For example, [product code loading](product-code-loading-in-rust.md) writes the archive index after the last file.
If the download stops halfway through, the loader can detect the incomplete archive.

### 3. Read large bodies in parts

For large transfers, the producer exposes a byte source. The host provides one for an [HTTP
response](http-api.md). Rust provides one to the host for an SPA resource.

```rust
/// Random access to downloaded bytes or a stored product file.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait ByteSource: Send + Sync {
    /// Read up to `max_bytes` starting at the byte offset.
    ///
    /// Return an empty buffer at end of file or an error on I/O failure.
    async fn read_at(
        &self,
        offset: u64,
        max_bytes: u32,
    ) -> Result<Vec<u8>, HostRejection>;
}
```

The producer keeps the bytes available until the last handle is released. Each read specifies its own offset, so
concurrent readers can request different ranges.

## Trade-offs

- Atomic replacement can temporarily require space for both copies of a file.
- Smaller reads bound memory use and increase the number of calls across UniFFI.

## Open questions

- What maximum read and write size should the bindings support?
- Should a successful write guarantee durability after a device loses power?
