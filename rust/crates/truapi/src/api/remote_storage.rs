//! Unified [`RemoteStorage`] trait.

use crate::{
	CallContext, CallError, Subscription,
	versioned::remote_storage::{
		RemoteStorageDescribeError, RemoteStorageDescribeRequest, RemoteStorageDescribeResponse,
		RemoteStorageGetPlanError, RemoteStorageGetPlanRequest, RemoteStorageGetPlanResponse,
		RemoteStorageListError, RemoteStorageListRequest, RemoteStorageListResponse,
		RemoteStorageMoveError, RemoteStorageMoveRequest, RemoteStorageMoveResponse,
		RemoteStorageQuotePlanError, RemoteStorageQuotePlanRequest, RemoteStorageQuotePlanResponse,
		RemoteStorageReadError, RemoteStorageReadItem, RemoteStorageReadRequest,
		RemoteStorageRemoveError, RemoteStorageRemoveRequest, RemoteStorageRemoveResponse,
		RemoteStorageSetPlanError, RemoteStorageSetPlanRequest, RemoteStorageSetPlanResponse,
		RemoteStorageStoreChunkError, RemoteStorageStoreChunkRequest,
		RemoteStorageStoreChunkResponse, RemoteStorageStoreError, RemoteStorageStoreItem,
		RemoteStorageStoreRequest,
	},
	wire, wire_trait,
};

/// A persistent, private filesystem the host keeps for the product.
///
/// To a product, remote storage is a filesystem: it stores a file at a path,
/// reads a file by path, lists and describes files and directories, moves
/// them, and removes them. The host keeps the filesystem and finds the same
/// files from every device of the user. Products never learn which backend
/// holds their files, nor deal with providers, agreements or proofs.
///
/// Limits, the same on every backend: a directory holds at most 1024 entries,
/// a path segment is 1 to 256 bytes of UTF-8 with no `/` and is not `.` or
/// `..`, and a path is at most 4096 bytes. A path names a file or a
/// directory, never both. A directory exists only while it has entries.
///
/// `store`, `move` and `remove` need the `RemoteStorageWrite` permission and
/// never ask for payment. Only `set_plan` asks the user to pay. Timestamps are
/// seconds since the Unix epoch, and prices are in the payment asset's
/// smallest unit.
#[wire_trait(id = 27)]
#[async_trait::async_trait]
pub trait RemoteStorage: Send + Sync {
	/// Store a file at a path, replacing any file already there.
	///
	/// The host pulls the bytes: it emits `NeedChunk` items, and the product
	/// answers each with [`store_chunk`](Self::store_chunk). The host uploads
	/// every chunk as it arrives and reports `Progress`. The subscription ends
	/// with `Stored` once the backend has taken responsibility for the file.
	/// Unsubscribing before `Stored` leaves the filesystem unchanged. Missing
	/// parent directories are created. Path and quota errors are reported
	/// before any chunk is asked for. `storeFile` in `@parity/truapi` answers
	/// the chunks from a `Blob`, a `ReadableStream` or bytes.
	///
	/// ```ts
	/// const bytes = new TextEncoder().encode("hello");
	/// const request = { path: "/notes/hello.txt", length: BigInt(bytes.length), contentType: "text/plain" };
	/// const stored = await new Promise<boolean>((resolve, reject) => {
	///   truapi.remoteStorage.store({ request }).subscribe({
	///     next: (item) => {
	///       if (item.tag === "NeedChunk") {
	///         const start = Number(item.value.offset);
	///         const chunk = bytes.slice(start, start + Number(item.value.length));
	///         void truapi.remoteStorage.storeChunk({
	///           uploadId: item.value.uploadId,
	///           offset: item.value.offset,
	///           bytes: `0x${chunk.toHex()}`,
	///         });
	///       } else if (item.tag === "Stored") {
	///         resolve(true);
	///       }
	///     },
	///     error: reject,
	///     complete: () => resolve(false),
	///   });
	/// });
	/// console.log("stored /notes/hello.txt:", stored);
	/// ```
	#[wire(id = 0)]
	async fn store(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageStoreRequest,
	) -> Subscription<RemoteStorageStoreItem, CallError<RemoteStorageStoreError>> {
		Subscription::interrupted(CallError::unavailable())
	}

	/// Stream the bytes of a file, or of a range of it, one verified chunk of
	/// at most 256 KiB per item. The stream ends after the last chunk of the
	/// range.
	///
	/// ```ts
	/// truapi.remoteStorage.read({ request: { path: "/notes/hello.txt", offset: 0n } }).subscribe({
	///   next: (chunk) => console.log("read bytes at", chunk.offset, chunk.bytes),
	///   error: (error) => console.log("read failed:", error),
	/// });
	/// ```
	#[wire(id = 1)]
	async fn read(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageReadRequest,
	) -> Subscription<RemoteStorageReadItem, CallError<RemoteStorageReadError>> {
		Subscription::interrupted(CallError::unavailable())
	}

	/// Describe one file or directory without reading it. A directory reports
	/// how many entries it holds.
	///
	/// ```ts
	/// const entry = await truapi.remoteStorage.describe({ path: "/" });
	/// console.log("describe /:", entry);
	/// ```
	#[wire(id = 2)]
	async fn describe(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageDescribeRequest,
	) -> Result<RemoteStorageDescribeResponse, CallError<RemoteStorageDescribeError>> {
		Err(CallError::unavailable())
	}

	/// List the entries of a directory, files and directories, in path order,
	/// one page at a time. With `recursive`, also list the entries of every
	/// directory below it.
	///
	/// ```ts
	/// const page = await truapi.remoteStorage.list({ recursive: true });
	/// assert(page.isOk(), "list failed:", page);
	/// console.log("entries:", page.value.entries);
	/// ```
	#[wire(id = 3)]
	async fn list(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageListRequest,
	) -> Result<RemoteStorageListResponse, CallError<RemoteStorageListError>> {
		Err(CallError::unavailable())
	}

	/// Remove a file. Directories the removal leaves empty are removed too.
	///
	/// ```ts
	/// const removed = await truapi.remoteStorage.remove({ path: "/notes/hello.txt" });
	/// console.log("removed:", removed);
	/// ```
	#[wire(id = 4)]
	async fn remove(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageRemoveRequest,
	) -> Result<RemoteStorageRemoveResponse, CallError<RemoteStorageRemoveError>> {
		Err(CallError::unavailable())
	}

	/// The product's current plan, or `None` if it has none.
	///
	/// ```ts
	/// const plan = await truapi.remoteStorage.getPlan();
	/// assert(plan.isOk(), "getPlan failed:", plan);
	/// console.log("plan:", plan.value);
	/// ```
	#[wire(id = 5)]
	async fn get_plan(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageGetPlanRequest,
	) -> Result<RemoteStorageGetPlanResponse, CallError<RemoteStorageGetPlanError>> {
		Err(CallError::unavailable())
	}

	/// The price of a plan, without prompting the user or paying.
	///
	/// Takes the same target as [`set_plan`](Self::set_plan) and works out its
	/// price the same way. A product shows the price and passes it to
	/// `set_plan` as `max_price`, so the user is never charged more than it
	/// showed. Until `valid_until`, `set_plan` for the same target charges
	/// this price. A smaller target takes effect at the next renewal, which
	/// `starts_at` reports.
	///
	/// ```ts
	/// const day = 24n * 60n * 60n;
	/// const quote = await truapi.remoteStorage.quotePlan({
	///   bytes: 64n << 20n,
	///   fundedUntil: BigInt(Math.floor(Date.now() / 1000)) + day,
	///   maxPrice: 10n ** 12n,
	/// });
	/// console.log("quotePlan:", quote);
	/// ```
	#[wire(id = 6)]
	async fn quote_plan(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageQuotePlanRequest,
	) -> Result<RemoteStorageQuotePlanResponse, CallError<RemoteStorageQuotePlanError>> {
		Err(CallError::unavailable())
	}

	/// Ask for a plan, approved by the user. Returns the resulting plan and
	/// the price paid.
	///
	/// `bytes` and `funded_until` are a target, not amounts to add: a product
	/// that wants 1 GiB more asks for its current `bytes` plus 1 GiB. A target
	/// no backend offers within `max_price` fails with `NotAvailable` and is
	/// never shortened, so a successful plan holds exactly `bytes` until
	/// exactly `funded_until`. A price above `max_price` fails with
	/// `PriceExceeded` without asking the user. Otherwise the user approves
	/// the bytes, date and price in one prompt.
	///
	/// ```ts
	/// const year = 365n * 24n * 60n * 60n;
	/// const result = await truapi.remoteStorage.setPlan({
	///   bytes: 1n << 30n,
	///   fundedUntil: BigInt(Math.floor(Date.now() / 1000)) + year,
	///   maxPrice: 10n ** 12n,
	/// });
	/// console.log("setPlan:", result);
	/// ```
	#[wire(id = 7)]
	async fn set_plan(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageSetPlanRequest,
	) -> Result<RemoteStorageSetPlanResponse, CallError<RemoteStorageSetPlanError>> {
		Err(CallError::unavailable())
	}

	/// Move or rename a file, or a whole directory, without copying content.
	///
	/// A moved file keeps its `version`, size, content type and `modified`
	/// time. Missing directories on the path to `to` are created, and
	/// directories `from` leaves empty are removed. It never overwrites: if
	/// `to` exists it fails with `AlreadyExists`. Products call it as `move`.
	///
	/// ```ts
	/// const moved = await truapi.remoteStorage.move({ from: "/notes/hello.txt", to: "/archive/hello.txt" });
	/// console.log("moved:", moved);
	/// ```
	#[wire(id = 8)]
	async fn r#move(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageMoveRequest,
	) -> Result<RemoteStorageMoveResponse, CallError<RemoteStorageMoveError>> {
		Err(CallError::unavailable())
	}

	/// Hand over the chunk a `store` subscription asked for with `NeedChunk`.
	///
	/// Fails with `UnknownUpload` once the upload has finished, failed or been
	/// cancelled, and with `UnexpectedChunk` when the offset or length differs
	/// from what was asked for.
	///
	/// ```ts
	/// // Answering a request no upload made is refused.
	/// const result = await truapi.remoteStorage.storeChunk({ uploadId: 0n, offset: 0n, bytes: "0x" });
	/// console.log("storeChunk:", result);
	/// ```
	#[wire(id = 9)]
	async fn store_chunk(
		&self,
		_cx: &CallContext,
		_request: RemoteStorageStoreChunkRequest,
	) -> Result<RemoteStorageStoreChunkResponse, CallError<RemoteStorageStoreChunkError>> {
		Err(CallError::unavailable())
	}
}
