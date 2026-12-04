//! [`ProductStorage`]: one product's remote storage, on whichever backend
//! holds it, and what a product does with it.
//!
//! A product is on Capacity once its account owns a bucket there, and on
//! Levity otherwise. Filesystem calls run the same [`Tree`] over either
//! backend. Plan calls go to the backend's own plan logic, and for a product
//! on Levity, [`route_plan`] decides whether a target stays free or needs
//! Capacity.

mod capacity;
mod levity;

use std::sync::Arc;

use futures::{SinkExt, channel::mpsc};
use truapi::{CallContext, CallError, latest};

use self::{capacity::CapacityStorage, levity::LevityStorage};
use super::{
	RemoteStorageService,
	backend::{BackendError, BlobBackend},
	chain::ChainError,
	cipher::BlobCipher,
	format::CHUNK_SIZE,
	key::RemoteStorageKey,
	levity::{Bulletin, LevityBackend},
	plan::PlanTarget,
	routing::{LevityContents, PlanRoute, RouteError, route_plan},
	tree::{ContentUpload, Depth, Found, Listed, Tree, TreeError, content_version, parse_path},
};
use crate::{
	platform::{ProductContext, ProductId, RemoteStorageHost},
	runtime::{BulletinAllowanceKey, ProductConnection},
	unix_time::current_unix_secs,
};

/// Chunks a read asks the backend for at once.
const READ_BATCH_CHUNKS: u64 = 4;

/// Most entries one page of a listing holds.
const MAX_LIST_ENTRIES: u32 = 1000;

/// How a product's Levity storage gets the product's Bulletin allowance key,
/// which only the account holder hands out.
#[async_trait::async_trait]
pub trait BulletinAllowances: Send + Sync {
	/// The product's allowance key, once its authorization can hold `size`
	/// more bytes, claiming more when it cannot. Fails with a reason when the
	/// account holder will not hand one out.
	async fn allowance_for(&self, size: u64) -> Result<BulletinAllowanceKey, String>;
}

/// The backend a product is on.
enum Backend {
	/// The product has the bucket `bucket_id` on Capacity.
	Capacity { storage: CapacityStorage, bucket_id: u64 },
	/// The product is on Levity. `capacity` is the product's way to Capacity,
	/// when the host and stack offer it, for a target only paid storage meets.
	Levity { storage: Box<LevityStorage>, capacity: Option<CapacityStorage> },
}

/// One product's remote storage.
pub struct ProductStorage {
	uploads: Arc<RemoteStorageService>,
	product_id: ProductId,
	host: Arc<dyn RemoteStorageHost>,
	backend: Backend,
}

impl ProductStorage {
	/// The storage of `connection`'s product, encrypted with `key`'s
	/// encryption key, for the call `cx`. On Capacity it is the bucket `key`'s
	/// account owns. On Levity, writes sign with the allowance key
	/// `allowances` hands out.
	///
	/// Fails with `Unsupported` when the host installed no
	/// [`RemoteStorageHost`], which is how a host opts into remote storage, and
	/// with `HostFailure` when a chain cannot be read.
	pub async fn open<E>(
		connection: &ProductConnection,
		key: RemoteStorageKey,
		cx: CallContext,
		allowances: Box<dyn BulletinAllowances>,
	) -> Result<Self, CallError<E>> {
		let services = connection.services.clone();
		let host = services.remote_storage.host().ok_or(CallError::Unsupported)?;
		let product: &ProductContext = &connection.product;
		let cipher = BlobCipher::new(*key.encryption_key());
		let capacity = CapacityStorage::open(&services, product, host.clone(), key)
			.await
			.map_err(host_failure)?;
		let backend = match capacity {
			Some(storage) if let Some(bucket_id) = storage.bucket_id() => {
				Backend::Capacity { storage, bucket_id }
			},
			capacity => {
				let bulletin =
					Bulletin::connect(services.clone(), cx).await.map_err(backend_failure)?;
				let backend =
					LevityBackend::open(services.clone(), product.product_id.clone(), bulletin)
						.await
						.map_err(backend_failure)?;
				let storage =
					Box::new(LevityStorage::new(product.clone(), backend, cipher, allowances));
				Backend::Levity { storage, capacity }
			},
		};
		Ok(Self {
			uploads: services.remote_storage.clone(),
			product_id: product.product_id.clone(),
			host,
			backend,
		})
	}

	/// Store a file at `request.path`, pulling its bytes from the product
	/// chunk by chunk through `items`, then ending with `Stored`. Path and
	/// quota errors come before the first chunk is asked for.
	pub async fn store(
		self,
		request: latest::RemoteStorageStoreRequest,
		mut items: mpsc::Sender<
			Result<latest::RemoteStorageStoreItem, CallError<latest::RemoteStorageStoreError>>,
		>,
	) -> Result<(), CallError<latest::RemoteStorageStoreError>> {
		use latest::{RemoteStorageStoreError as Error, RemoteStorageStoreItem as Item};

		match parse_path(&request.path) {
			Ok(names) if names.is_empty() => return Err(CallError::Domain(Error::PathIsDirectory)),
			Ok(_) => {},
			Err(_) => return Err(CallError::Domain(Error::InvalidPath)),
		}
		let upload = Upload { uploads: &self.uploads, product_id: &self.product_id };
		let version = match self.backend {
			Backend::Capacity { storage: capacity, bucket_id } => {
				let backend = capacity.backend(bucket_id);
				let tree = Tree::new(&backend, capacity.cipher());
				tree.check_write(&request.path).await.map_err(store_error)?;
				let used_bytes = tree.load_root().await.map_err(store_error)?.head.used_bytes;
				if !capacity
					.has_room(bucket_id, used_bytes, request.length)
					.await
					.map_err(host_failure)?
				{
					return Err(CallError::Domain(Error::QuotaExhausted));
				}
				let version = upload.run(&tree, &request, &mut items).await?;
				let commitment = backend.take_commitment();
				capacity.after_write(bucket_id, commitment).await;
				version
			},
			Backend::Levity { mut storage, .. } => {
				let record = storage.record().await.map_err(|error| store_error(error.into()))?;
				if !storage.has_room(&record, request.length) {
					return Err(CallError::Domain(Error::QuotaExhausted));
				}
				Tree::new(storage.backend(), storage.cipher())
					.check_write(&request.path)
					.await
					.map_err(store_error)?;
				storage
					.prepare_write(request.length)
					.await
					.map_err(|reason| CallError::Domain(Error::Unknown { reason }))?;
				let tree = Tree::new(storage.backend(), storage.cipher());
				upload.run(&tree, &request, &mut items).await?
			},
		};
		let _ = items.send(Ok(Item::Stored { version })).await;
		Ok(())
	}

	/// Stream the bytes `offset..offset + length` of the file at `path` through
	/// `items`, one verified chunk at a time.
	pub async fn read(
		self,
		request: latest::RemoteStorageReadRequest,
		mut items: mpsc::Sender<
			Result<latest::RemoteStorageReadItem, CallError<latest::RemoteStorageReadError>>,
		>,
	) -> Result<(), CallError<latest::RemoteStorageReadError>> {
		use latest::RemoteStorageReadError as Error;

		match &self.backend {
			&Backend::Capacity { storage: ref capacity, bucket_id } => {
				if capacity.lapsed(bucket_id).await.map_err(host_failure)? {
					return Err(CallError::Domain(Error::Lapsed));
				}
				let backend = capacity.backend(bucket_id);
				read_file(&Tree::new(&backend, capacity.cipher()), &request, &mut items).await
			},
			Backend::Levity { storage, .. } => {
				let record = storage.record().await.map_err(|error| read_error(error.into()))?;
				if record.lapsed(current_unix_secs()) {
					return Err(CallError::Domain(Error::Lapsed));
				}
				let tree = Tree::new(storage.backend(), storage.cipher());
				read_file(&tree, &request, &mut items).await
			},
		}
	}

	/// The file or directory at `path`.
	pub async fn describe(
		self,
		path: String,
	) -> Result<latest::RemoteStorageDescribeResponse, CallError<latest::RemoteStorageDescribeError>>
	{
		use latest::RemoteStorageDescribeError as Error;

		let unknown = |error: TreeError| CallError::Domain(Error::Unknown { reason: error.to_string() });
		let found = match &self.backend {
			&Backend::Capacity { storage: ref capacity, bucket_id } => {
				if capacity.lapsed(bucket_id).await.map_err(host_failure)? {
					return Err(CallError::Domain(Error::Lapsed));
				}
				let backend = capacity.backend(bucket_id);
				Tree::new(&backend, capacity.cipher()).find(&path).await
			},
			Backend::Levity { storage, .. } => {
				let record = storage.record().await.map_err(|error| unknown(error.into()))?;
				if record.lapsed(current_unix_secs()) {
					return Err(CallError::Domain(Error::Lapsed));
				}
				Tree::new(storage.backend(), storage.cipher()).find(&path).await
			},
		};
		let found = found.map_err(|error| match error {
			TreeError::NotFound | TreeError::InvalidPath | TreeError::ParentIsFile => {
				CallError::Domain(Error::NotFound)
			},
			error => unknown(error),
		})?;
		use latest::RemoteStorageEntryKind as Kind;
		let (modified, kind) = match found {
			Found::File { modified, manifest } => (modified, Kind::File {
				size: manifest.total_size,
				content_type: String::from_utf8_lossy(&manifest.mime_type).into_owned(),
				version: content_version(&manifest),
			}),
			Found::Directory { modified, entries } => (modified, Kind::Directory { entries }),
		};
		Ok(latest::RemoteStorageDescribeResponse { path, modified, kind })
	}

	/// One page of the entries below `request.directory`.
	pub async fn list(
		self,
		request: latest::RemoteStorageListRequest,
	) -> Result<latest::RemoteStorageListResponse, CallError<latest::RemoteStorageListError>> {
		use latest::{RemoteStorageListEntryKind as Kind, RemoteStorageListError as Error};

		let max_entries = match request.max_entries {
			None => MAX_LIST_ENTRIES,
			Some(max_entries @ 1..=MAX_LIST_ENTRIES) => max_entries,
			Some(max_entries) => {
				let reason = format!("max_entries is {max_entries}, not 1 to {MAX_LIST_ENTRIES}");
				return Err(CallError::Domain(Error::Unknown { reason }));
			},
		};
		let max_entries = usize::try_from(max_entries).expect("at most 1000 entries fit a usize");
		let directory = request.directory.unwrap_or_else(|| "/".to_string());
		let depth = if request.recursive { Depth::Recursive } else { Depth::Shallow };
		let start_after = request.start_after.as_deref();
		let unknown = |error: TreeError| CallError::Domain(Error::Unknown { reason: error.to_string() });
		let page = match &self.backend {
			&Backend::Capacity { storage: ref capacity, bucket_id } => {
				if capacity.lapsed(bucket_id).await.map_err(host_failure)? {
					return Err(CallError::Domain(Error::Lapsed));
				}
				let backend = capacity.backend(bucket_id);
				Tree::new(&backend, capacity.cipher())
					.list(&directory, depth, start_after, max_entries)
					.await
			},
			Backend::Levity { storage, .. } => {
				let record = storage.record().await.map_err(|error| unknown(error.into()))?;
				if record.lapsed(current_unix_secs()) {
					return Err(CallError::Domain(Error::Lapsed));
				}
				Tree::new(storage.backend(), storage.cipher())
					.list(&directory, depth, start_after, max_entries)
					.await
			},
		};
		let page = page.map_err(|error| match error {
			TreeError::NotFound | TreeError::InvalidPath | TreeError::ParentIsFile => {
				CallError::Domain(Error::NotFound)
			},
			TreeError::PathIsFile => CallError::Domain(Error::PathIsFile),
			error => unknown(error),
		})?;
		let next_start_after =
			page.more.then(|| page.entries.last().map(|listed| listed.path.clone())).flatten();
		let entries = page
			.entries
			.into_iter()
			.map(|Listed { path, entry }| latest::RemoteStorageListEntry {
				path,
				modified: entry.mtime,
				kind: if entry.is_directory() {
					Kind::Directory
				} else {
					Kind::File { size: entry.size }
				},
			})
			.collect();
		Ok(latest::RemoteStorageListResponse { entries, next_start_after })
	}

	/// Remove the file at `path`, and the directories it leaves empty.
	pub async fn remove(
		self,
		path: &str,
	) -> Result<(), CallError<latest::RemoteStorageRemoveError>> {
		use latest::RemoteStorageRemoveError as Error;

		self.write(Write::Remove { path }).await.map_err(|error| {
			CallError::Domain(match error {
				TreeError::NotFound | TreeError::InvalidPath | TreeError::ParentIsFile => {
					Error::NotFound
				},
				TreeError::PathIsDirectory => Error::PathIsDirectory,
				error => Error::Unknown { reason: error.to_string() },
			})
		})
	}

	/// Move the file or directory at `from` to `to`.
	pub async fn r#move(
		self,
		from: &str,
		to: &str,
	) -> Result<(), CallError<latest::RemoteStorageMoveError>> {
		use latest::RemoteStorageMoveError as Error;

		self.write(Write::Move { from, to }).await.map_err(|error| {
			CallError::Domain(match error {
				TreeError::NotFound => Error::NotFound,
				TreeError::AlreadyExists => Error::AlreadyExists,
				TreeError::InvalidPath => Error::InvalidPath,
				TreeError::ParentIsFile => Error::ParentIsFile,
				TreeError::DirectoryFull => Error::DirectoryFull,
				TreeError::QuotaExhausted => Error::QuotaExhausted,
				error => Error::Unknown { reason: error.to_string() },
			})
		})
	}

	/// The product's current plan, or `None` when it has none.
	pub async fn plan(
		&self,
	) -> Result<Option<latest::RemoteStoragePlan>, CallError<latest::GenericError>> {
		match &self.backend {
			Backend::Capacity { storage: capacity, .. } => capacity.plan().await,
			Backend::Levity { storage, .. } => storage.plan().await.map_err(|error| {
				CallError::Domain(latest::GenericError { reason: error.to_string() })
			}),
		}
	}

	/// The price of the plan `request` asks for, without prompting or paying.
	pub async fn quote_plan(
		self,
		request: latest::RemoteStorageQuotePlanRequest,
	) -> Result<latest::RemoteStorageQuote, CallError<latest::RemoteStorageQuotePlanError>> {
		use latest::RemoteStorageQuotePlanError as Error;

		let (storage, capacity) = match self.backend {
			Backend::Capacity { storage: capacity, .. } => return capacity.quote_plan(request).await,
			Backend::Levity { storage, capacity } => (storage, capacity),
		};
		let target = PlanTarget { bytes: request.bytes, funded_until: request.funded_until };
		let route = levity_route(&storage, &target, request.max_price).await.map_err(
			|failure| match failure {
				RouteFailure::Route(RouteError::BelowUsage) => CallError::Domain(Error::BelowUsage),
				RouteFailure::Route(RouteError::NotAvailable { latest_funded_until }) => {
					CallError::Domain(Error::NotAvailable { latest_funded_until })
				},
				RouteFailure::Backend(error) => backend_failure(error),
			},
		)?;
		match (route, capacity) {
			(PlanRoute::Free { .. }, _) => Ok(LevityStorage::quote()),
			(PlanRoute::Paid, Some(capacity)) => capacity.quote_plan(request).await,
			(PlanRoute::Paid, None) => {
				Err(CallError::Domain(Error::NotAvailable { latest_funded_until: None }))
			},
		}
	}

	/// Reach the plan `request` asks for, once the user approves it.
	pub async fn set_plan(
		self,
		request: latest::RemoteStorageSetPlanRequest,
	) -> Result<latest::RemoteStorageSetPlanResponse, CallError<latest::RemoteStorageSetPlanError>>
	{
		use latest::RemoteStorageSetPlanError as Error;

		let (storage, capacity) = match self.backend {
			Backend::Capacity { storage: capacity, .. } => return capacity.set_plan(request).await,
			Backend::Levity { storage, capacity } => (storage, capacity),
		};
		let target = PlanTarget { bytes: request.bytes, funded_until: request.funded_until };
		let route = levity_route(&storage, &target, request.max_price).await.map_err(
			|failure| match failure {
				RouteFailure::Route(RouteError::BelowUsage) => CallError::Domain(Error::BelowUsage),
				RouteFailure::Route(RouteError::NotAvailable { latest_funded_until }) => {
					CallError::Domain(Error::NotAvailable { latest_funded_until })
				},
				RouteFailure::Backend(error) => backend_failure(error),
			},
		)?;
		match (route, capacity) {
			(PlanRoute::Free { until_block }, _) => {
				let plan = storage.set_plan(self.host.as_ref(), &request, until_block).await?;
				Ok(latest::RemoteStorageSetPlanResponse { plan, price: 0 })
			},
			(PlanRoute::Paid, Some(capacity)) => capacity.set_plan(request).await,
			(PlanRoute::Paid, None) => {
				Err(CallError::Domain(Error::NotAvailable { latest_funded_until: None }))
			},
		}
	}

	/// Apply `write` to the tree and commit it, on whichever backend the
	/// product is on.
	async fn write(self, write: Write<'_>) -> Result<(), TreeError> {
		match self.backend {
			Backend::Capacity { storage: capacity, bucket_id } => {
				let backend = capacity.backend(bucket_id);
				write.apply(&Tree::new(&backend, capacity.cipher())).await?;
				let commitment = backend.take_commitment();
				capacity.after_write(bucket_id, commitment).await;
				Ok(())
			},
			Backend::Levity { mut storage, .. } => {
				storage
					.prepare_write(0)
					.await
					.map_err(|reason| TreeError::Backend { reason })?;
				write.apply(&Tree::new(storage.backend(), storage.cipher())).await
			},
		}
	}
}

/// A change to the tree that uploads no content.
enum Write<'path> {
	/// Remove the file at `path`.
	Remove { path: &'path str },
	/// Move the file or directory at `from` to `to`.
	Move { from: &'path str, to: &'path str },
}

impl Write<'_> {
	async fn apply<B: BlobBackend>(&self, tree: &Tree<'_, B>) -> Result<(), TreeError> {
		match self {
			Self::Remove { path } => tree.remove_file(path).await,
			Self::Move { from, to } => tree.rename(from, to).await,
		}
	}
}

/// Why a target for a product on Levity could not be routed.
enum RouteFailure {
	/// No backend serves it.
	Route(RouteError),
	/// The product's record could not be read.
	Backend(BackendError),
}

/// Where `target` goes, for at most `max_price`, for the product on Levity
/// whose storage is `storage`.
async fn levity_route(
	storage: &LevityStorage,
	target: &PlanTarget,
	max_price: u128,
) -> Result<PlanRoute, RouteFailure> {
	let record = storage.record().await.map_err(RouteFailure::Backend)?;
	let terms = storage.terms();
	let used_bytes = record.used_bytes(terms.now_block);
	let free = terms.check(used_bytes, target.bytes, target.funded_until);
	let contents = if record.root.is_some() { LevityContents::Written } else { LevityContents::Empty };
	route_plan(free, max_price, contents).map_err(RouteFailure::Route)
}

/// Pulls a file's bytes from the product and uploads them into a tree.
struct Upload<'service> {
	uploads: &'service Arc<RemoteStorageService>,
	product_id: &'service ProductId,
}

impl Upload<'_> {
	/// Upload `request`'s file into `tree`, asking the product for each chunk
	/// through `items` and reporting progress, then put it at its path. Returns
	/// the stored content's version.
	async fn run<B: BlobBackend>(
		&self,
		tree: &Tree<'_, B>,
		request: &latest::RemoteStorageStoreRequest,
		items: &mut mpsc::Sender<
			Result<latest::RemoteStorageStoreItem, CallError<latest::RemoteStorageStoreError>>,
		>,
	) -> Result<Vec<u8>, CallError<latest::RemoteStorageStoreError>> {
		use latest::RemoteStorageStoreItem as Item;

		let upload_id = self.uploads.new_upload_id();
		let content_type = request.content_type.clone().unwrap_or_default();
		let mut upload =
			ContentUpload::new(tree, request.length, content_type).map_err(store_error)?;
		while let Some(range) = upload.next_chunk() {
			let length = range.end - range.start;
			let mut chunk_request =
				self.uploads.request_chunk(self.product_id, upload_id, range.start, length);
			let need = Item::NeedChunk { upload_id, offset: range.start, length };
			if items.send(Ok(need)).await.is_err() {
				return Err(CallError::Cancelled);
			}
			let chunk = chunk_request.chunk().await.ok_or(CallError::Cancelled)?;
			upload.push(tree, &chunk).await.map_err(store_error)?;
			if items.send(Ok(Item::Progress { bytes_sent: range.end })).await.is_err() {
				return Err(CallError::Cancelled);
			}
		}
		let content = upload.finish(tree).await.map_err(store_error)?;
		tree.write_file(&request.path, &content).await.map_err(store_error)?;
		Ok(content.version())
	}
}

/// Stream the bytes `offset..offset + length` of the file at `request.path`
/// in `tree` through `items`, one verified chunk at a time.
async fn read_file<B: BlobBackend>(
	tree: &Tree<'_, B>,
	request: &latest::RemoteStorageReadRequest,
	items: &mut mpsc::Sender<
		Result<latest::RemoteStorageReadItem, CallError<latest::RemoteStorageReadError>>,
	>,
) -> Result<(), CallError<latest::RemoteStorageReadError>> {
	let manifest = tree.manifest(&request.path).await.map_err(read_error)?;
	let end = request
		.length
		.map_or(manifest.total_size, |length| request.offset.saturating_add(length))
		.min(manifest.total_size);
	let chunk_size = CHUNK_SIZE as u64;
	let mut next_chunk = request.offset / chunk_size;
	let end_chunk = end.div_ceil(chunk_size);
	while next_chunk < end_chunk {
		let batch_end = end_chunk.min(next_chunk + READ_BATCH_CHUNKS);
		let chunks = tree.read_chunks(&manifest, next_chunk..batch_end).await.map_err(read_error)?;
		for (index, bytes) in (next_chunk..).zip(chunks) {
			let chunk_start = index * chunk_size;
			let within = |position: u64| {
				usize::try_from(position.saturating_sub(chunk_start)).map_or(bytes.len(), |at| at.min(bytes.len()))
			};
			let (from, to) = (within(request.offset), within(end));
			let item = latest::RemoteStorageReadItem {
				offset: chunk_start + from as u64,
				bytes: bytes[from..to].to_vec(),
			};
			if items.send(Ok(item)).await.is_err() {
				return Err(CallError::Cancelled);
			}
		}
		next_chunk = batch_end;
	}
	Ok(())
}

fn host_failure<E>(error: ChainError) -> CallError<E> {
	CallError::HostFailure { reason: error.to_string() }
}

fn backend_failure<E>(error: BackendError) -> CallError<E> {
	CallError::HostFailure { reason: error.to_string() }
}

fn store_error(error: TreeError) -> CallError<latest::RemoteStorageStoreError> {
	use latest::RemoteStorageStoreError as Error;
	CallError::Domain(match error {
		TreeError::InvalidPath => Error::InvalidPath,
		TreeError::PathIsDirectory => Error::PathIsDirectory,
		TreeError::ParentIsFile => Error::ParentIsFile,
		TreeError::DirectoryFull => Error::DirectoryFull,
		TreeError::QuotaExhausted => Error::QuotaExhausted,
		TreeError::StorageFull => Error::StorageFull,
		error => Error::Unknown { reason: error.to_string() },
	})
}

fn read_error(error: TreeError) -> CallError<latest::RemoteStorageReadError> {
	use latest::RemoteStorageReadError as Error;
	CallError::Domain(match error {
		TreeError::NotFound | TreeError::InvalidPath | TreeError::ParentIsFile => Error::NotFound,
		TreeError::PathIsDirectory => Error::PathIsDirectory,
		TreeError::Lost => Error::Lost,
		TreeError::VerificationFailed => Error::VerificationFailed,
		error => Error::Unknown { reason: error.to_string() },
	})
}
