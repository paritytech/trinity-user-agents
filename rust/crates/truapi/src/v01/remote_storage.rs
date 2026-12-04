use parity_scale_codec::{Decode, Encode};

/// Request to store a file at a path, replacing any file already there.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageStoreRequest {
	/// `/`-separated path inside the product's filesystem, such as `/albums/2026/beach.jpg`.
	pub path: String,
	/// Total length of the file in bytes.
	pub length: u64,
	/// MIME type of the file. `None` stores `application/octet-stream`.
	pub content_type: Option<String>,
}

/// One event of a [`store`](crate::api::RemoteStorage::store) subscription.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageStoreItem {
	/// The host wants the bytes `offset..offset + length` of the file. The product answers with
	/// [`store_chunk`](crate::api::RemoteStorage::store_chunk), quoting `upload_id`.
	NeedChunk {
		/// Identifies this upload in `store_chunk`.
		upload_id: u64,
		/// Offset of the first requested byte.
		offset: u64,
		/// Number of bytes requested. The last chunk of a file may be shorter than earlier ones.
		length: u64,
	},
	/// Bytes uploaded so far.
	Progress {
		/// Total bytes of the file sent to the backend.
		bytes_sent: u64,
	},
	/// The file is kept: from now on it stays readable on every device for as long as the plan
	/// is funded. The subscription ends after this item.
	Stored {
		/// The stored file's version.
		version: Vec<u8>,
	},
}

/// Why [`store`](crate::api::RemoteStorage::store) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageStoreError {
	/// The plan has no room for the file, or the product has no plan. A bigger plan helps.
	QuotaExhausted,
	/// The backend has no room for anyone. A bigger plan does not help.
	StorageFull,
	/// The path breaks the path rules: a segment is empty, longer than 256 bytes, `.` or `..`,
	/// or the path is longer than 4096 bytes.
	InvalidPath,
	/// The user has not granted the `RemoteStorageWrite` permission.
	PermissionDenied,
	/// The directory the file goes in already holds 1024 entries.
	DirectoryFull,
	/// A parent on the path is a file.
	ParentIsFile,
	/// The path is a directory.
	PathIsDirectory,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// A chunk of a file the host asked for with [`RemoteStorageStoreItem::NeedChunk`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageStoreChunkRequest {
	/// The `upload_id` of the request being answered.
	pub upload_id: u64,
	/// The `offset` of the request being answered.
	pub offset: u64,
	/// The requested bytes.
	pub bytes: Vec<u8>,
}

/// Why [`store_chunk`](crate::api::RemoteStorage::store_chunk) was refused.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageStoreChunkError {
	/// No upload with this id is waiting for a chunk. It finished, failed, or was cancelled.
	UnknownUpload,
	/// The chunk does not match the offset and length the host asked for.
	UnexpectedChunk,
}

/// Request to stream the bytes of a file, or of a range of it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageReadRequest {
	/// Path of the file.
	pub path: String,
	/// Offset of the first byte to read.
	pub offset: u64,
	/// Number of bytes to read. `None` reads to the end of the file.
	pub length: Option<u64>,
}

/// One verified chunk of a file, at most 256 KiB. The last one may be short.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageReadItem {
	/// Offset of `bytes` within the file.
	pub offset: u64,
	/// The chunk's bytes.
	pub bytes: Vec<u8>,
}

/// Why [`read`](crate::api::RemoteStorage::read) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageReadError {
	/// Nothing at the path.
	NotFound,
	/// The path is a directory.
	PathIsDirectory,
	/// The plan ended without renewal, so the backend no longer keeps the files.
	Lapsed,
	/// The file is in the filesystem but its content could not be retrieved.
	Lost,
	/// The backend served bytes whose proof did not verify.
	VerificationFailed,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// Request to describe one file or directory.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageDescribeRequest {
	/// Path of the file or directory. `/` is the root directory.
	pub path: String,
}

/// A file or directory, as [`describe`](crate::api::RemoteStorage::describe) reports it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageEntry {
	/// Path of the entry.
	pub path: String,
	/// When the entry last changed, in seconds since the Unix epoch.
	pub modified: u64,
	/// What the entry is.
	pub kind: RemoteStorageEntryKind,
}

/// Whether a [`RemoteStorageEntry`] is a file or a directory, with what describes each.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageEntryKind {
	/// A file.
	File {
		/// Size of the file in bytes.
		size: u64,
		/// MIME type of the file.
		content_type: String,
		/// Opaque, at most 64 bytes. Changes whenever the file's content changes, and may also
		/// change when the host moves the product's storage. Nothing can be fetched with it.
		version: Vec<u8>,
	},
	/// A directory.
	Directory {
		/// Number of entries the directory holds, at most 1024.
		entries: u32,
	},
}

/// Why [`describe`](crate::api::RemoteStorage::describe) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageDescribeError {
	/// Nothing at the path.
	NotFound,
	/// The plan ended without renewal, so the backend no longer keeps the files.
	Lapsed,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// Request to list the entries of a directory, one page at a time.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageListRequest {
	/// The directory to list. `None` lists `/`.
	pub directory: Option<String>,
	/// Also list the entries of every directory below it.
	pub recursive: bool,
	/// Only paths after this one. Pass the previous page's `next_start_after`.
	pub start_after: Option<String>,
	/// Most entries to return, 1 to 1000. `None` returns up to 1000.
	pub max_entries: Option<u32>,
}

/// One page of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageListResponse {
	/// The entries, sorted by path.
	pub entries: Vec<RemoteStorageListEntry>,
	/// The path to pass as `start_after` for the next page. `Some` when more entries match.
	pub next_start_after: Option<String>,
}

/// One entry of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageListEntry {
	/// Path of the entry.
	pub path: String,
	/// When the entry last changed, in seconds since the Unix epoch.
	pub modified: u64,
	/// What the entry is.
	pub kind: RemoteStorageListEntryKind,
}

/// Whether a [`RemoteStorageListEntry`] is a file or a directory.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageListEntryKind {
	/// A file.
	File {
		/// Size of the file in bytes.
		size: u64,
	},
	/// A directory.
	Directory,
}

/// Why [`list`](crate::api::RemoteStorage::list) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageListError {
	/// No directory at the path.
	NotFound,
	/// The path is a file.
	PathIsFile,
	/// The plan ended without renewal, so the backend no longer keeps the files.
	Lapsed,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// Request to remove a file.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageRemoveRequest {
	/// Path of the file.
	pub path: String,
}

/// Why [`remove`](crate::api::RemoteStorage::remove) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageRemoveError {
	/// Nothing at the path.
	NotFound,
	/// The path is a directory.
	PathIsDirectory,
	/// The user has not granted the `RemoteStorageWrite` permission.
	PermissionDenied,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// Request to move or rename a file, or a whole directory.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageMoveRequest {
	/// Path of the file or directory to move.
	pub from: String,
	/// Its new path. Nothing may be there yet.
	pub to: String,
}

/// Why [`move`](crate::api::RemoteStorage::move) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageMoveError {
	/// Nothing at `from`.
	NotFound,
	/// Something at `to`. Remove it first to replace it.
	AlreadyExists,
	/// `from` or `to` is `/`, breaks the path rules, or `to` is inside `from`.
	InvalidPath,
	/// A parent on the path of `to` is a file.
	ParentIsFile,
	/// The directory `to` goes in already holds 1024 entries.
	DirectoryFull,
	/// The plan has no room for the directories the move rewrites.
	QuotaExhausted,
	/// The user has not granted the `RemoteStorageWrite` permission.
	PermissionDenied,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// The product's storage subscription.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStoragePlan {
	/// The most the product may store, in bytes.
	pub bytes: u64,
	/// What counts against `bytes`: files, plus the filesystem's own data and space not yet
	/// reclaimed.
	pub used_bytes: u64,
	/// The sum of the product's file sizes.
	pub file_bytes: u64,
	/// What each renewal costs at today's terms, in the payment asset's smallest unit. 0 for a
	/// free plan.
	pub price: u128,
	/// The end of the current period, in seconds since the Unix epoch.
	pub funded_until: u64,
	/// Whether the host will offer to renew the plan.
	pub renews: bool,
	/// Whether the plan is funded, due for renewal, or lapsed.
	pub state: RemoteStoragePlanState,
	/// A smaller plan that takes effect at the next renewal.
	pub next: Option<RemoteStorageNextPlan>,
}

/// Where a [`RemoteStoragePlan`] is in its period.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStoragePlanState {
	/// Funded until `funded_until`, and not yet due for renewal.
	Funded,
	/// Renewal is due and the user has not approved it yet.
	AtRisk,
	/// `funded_until` passed without renewal. Files may be gone.
	Lapsed,
}

/// A smaller plan recorded to take effect at the next renewal.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageNextPlan {
	/// The most the product may store, in bytes.
	pub bytes: u64,
	/// When it takes effect, in seconds since the Unix epoch.
	pub starts_at: u64,
}

/// Request for the price of a plan, without prompting the user or paying.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageQuotePlanRequest {
	/// Total bytes the product wants to be able to store. Not an amount to add.
	pub bytes: u64,
	/// The end of the period, in seconds since the Unix epoch.
	pub funded_until: u64,
	/// The most the user may be charged, in the payment asset's smallest unit. 0 accepts free
	/// storage only.
	pub max_price: u128,
}

/// What [`set_plan`](crate::api::RemoteStorage::set_plan) with the same target would charge.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageQuote {
	/// The price, in the payment asset's smallest unit. 0 for free.
	pub price: u128,
	/// When the target takes effect, in seconds since the Unix epoch. `None`: now. `Some`: at
	/// the next renewal, for a smaller plan.
	pub starts_at: Option<u64>,
	/// After this, in seconds since the Unix epoch, `set_plan` may need a new quote and the
	/// price may change.
	pub valid_until: u64,
}

/// Why [`quote_plan`](crate::api::RemoteStorage::quote_plan) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageQuotePlanError {
	/// No backend offers the target within `max_price`.
	NotAvailable {
		/// The furthest end the plan could have for these bytes at that price, in seconds since
		/// the Unix epoch, or `None` if nothing fits.
		latest_funded_until: Option<u64>,
	},
	/// The requested `bytes` is less than what the product stores, even after reclaiming space.
	BelowUsage,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// Request for a plan, approved by the user.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageSetPlanRequest {
	/// Total bytes the product wants to be able to store. Not an amount to add.
	pub bytes: u64,
	/// The end of the period, in seconds since the Unix epoch.
	pub funded_until: u64,
	/// The most the user may be charged, in the payment asset's smallest unit. 0 accepts free
	/// storage only.
	pub max_price: u128,
}

/// The plan [`set_plan`](crate::api::RemoteStorage::set_plan) produced and what it cost.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteStorageSetPlanResponse {
	/// The plan after the change.
	pub plan: RemoteStoragePlan,
	/// What the user paid, in the payment asset's smallest unit.
	pub price: u128,
}

/// Why [`set_plan`](crate::api::RemoteStorage::set_plan) failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStorageSetPlanError {
	/// The price is above `max_price`. The user was not asked.
	PriceExceeded {
		/// The price the host worked out.
		quoted: u128,
	},
	/// The user rejected the plan.
	Declined,
	/// The user cannot pay the price.
	InsufficientFunds,
	/// No backend offers the target within `max_price`.
	NotAvailable {
		/// The furthest end the plan could have for these bytes at that price, in seconds since
		/// the Unix epoch, or `None` if nothing fits.
		latest_funded_until: Option<u64>,
	},
	/// The requested `bytes` is less than what the product stores, even after reclaiming space.
	BelowUsage,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}
