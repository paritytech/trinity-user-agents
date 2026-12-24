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
    /// Return a handle to the current file, or None if it is missing.
    async fn read(&self, path: String) -> Result<Option<FileBody>, HostRejection>;

    /// Create parent directories and atomically replace one file.
    async fn write(&self, path: String, file: FileBody) -> Result<(), HostRejection>;

    /// Remove a file or directory tree. A missing path is already removed.
    async fn remove(&self, path: String) -> Result<(), HostRejection>;
}

/// A file with a known length and stable contents.
#[derive(uniffi::Record)]
pub struct FileBody {
    /// Length in bytes, including zero for an empty file.
    pub size_bytes: u64,
    /// Read ranges without loading the entire file.
    pub source: Arc<dyn ByteSource>,
}
```

### 2. Replace a file safely

The host writes chunks to a temporary file. It replaces the destination only when the source ends at the
declared length. A length mismatch, I/O error or cancellation discards the temporary file. Existing readers
keep their original bytes.

A successful write guarantees atomic replacement. A power loss can still discard recent writes. During
[product loading](product-code-loading-in-rust.md), Rust writes the archive index last. If the index or a file
it lists is missing, Rust rebuilds the archive from the same CID.

### 3. Read large bodies in parts

The host exposes a byte source for file reads and [HTTP responses](http-api.md). Rust supplies one for file
writes. In either direction, `read_at` transfers at most 64 KiB per call. A file can span many calls.

```rust
/// Random access to downloaded bytes or a stored product file.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait ByteSource: Send + Sync {
    /// Read up to `max_bytes` at the given offset. Accept 1 through 65,536 bytes.
    /// Return an empty buffer only at or beyond EOF. Reject invalid sizes and I/O failures.
    async fn read_at(
        &self,
        offset: u64,
        max_bytes: u32,
    ) -> Result<Vec<u8>, HostRejection>;
}
```

Each read has its own offset. Sequential readers advance by the number of bytes returned, even after a short
read. The producer keeps the bytes available until the last handle is released.

## Trade-offs

- Atomic replacement can temporarily require space for both copies of a file.
- Smaller reads bound memory use and increase the number of calls across UniFFI.
