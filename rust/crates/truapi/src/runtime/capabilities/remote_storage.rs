//! Product-facing remote storage capability adapter.

use core::future::{self, Future};

use futures::{FutureExt, SinkExt, StreamExt, channel::mpsc, stream};
use tracing::instrument;
use truapi::{
	CallContext, CallError, Subscription,
	api::RemoteStorage,
	latest,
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
};

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::sync::Arc;

#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use crate::runtime::{
	AccountHolder, AuthoritySession, BulletinAllowanceKey, PREIMAGE_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
	PREIMAGE_SUBMIT_TIMEOUT, ProductConnection, ProductRuntimeHost, bulletin_allowance_error_reason,
	product_accounts::ProductAccounts,
	remote_authority_call, remote_authority_context_until,
	remote_storage::{BulletinAllowances, ProductStorage, RemoteStorageKey},
	versioning::version,
};

impl<H: AccountHolder> ProductRuntimeHost<H> {
	/// What opening this product's storage for the call `cx` needs, taken
	/// from the current session.
	fn storage_access<E>(&self, cx: &CallContext) -> Result<StorageAccess, CallError<E>> {
		let session = self
			.accounts
			.current_session()
			.ok_or_else(|| CallError::HostFailure { reason: "No active session".to_string() })?;
		let key = self
			.accounts
			.remote_storage_key(&session)
			.map_err(|error| CallError::HostFailure { reason: error.to_string() })?;
		let allowances =
			ProductBulletinAllowances { accounts: self.accounts.clone(), session, cx: cx.clone() };
		Ok(StorageAccess {
			connection: self.connection.clone(),
			key,
			cx: cx.clone(),
			allowances: Box::new(allowances),
		})
	}
}

/// What opening a product's storage needs, owned so a subscription can carry
/// it.
struct StorageAccess {
	connection: Arc<ProductConnection>,
	key: RemoteStorageKey,
	cx: CallContext,
	allowances: Box<dyn BulletinAllowances>,
}

impl StorageAccess {
	async fn open<E>(self) -> Result<ProductStorage, CallError<E>> {
		ProductStorage::open(&self.connection, self.key, self.cx, self.allowances).await
	}
}

/// The product's Bulletin allowance, as the account holder hands it out.
struct ProductBulletinAllowances<H: AccountHolder> {
	accounts: ProductAccounts<H>,
	session: AuthoritySession,
	cx: CallContext,
}

#[async_trait::async_trait]
impl<H: AccountHolder> BulletinAllowances for ProductBulletinAllowances<H> {
	async fn allowance_for(&self, size: u64) -> Result<BulletinAllowanceKey, String> {
		let deadline = Instant::now() + PREIMAGE_SUBMIT_TIMEOUT;
		let authority_cx = remote_authority_context_until(
			&self.cx,
			PREIMAGE_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
			deadline,
		);
		let allowance = remote_authority_call(
			&authority_cx,
			self.accounts.bulletin_allowance_key(&authority_cx, &self.session),
		)
		.await
		.map_err(bulletin_allowance_error_reason)?;
		self.accounts.bulletin_allowance_for(&self.cx, deadline, &self.session, allowance, size).await
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> RemoteStorage for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "remote_storage.store"))]
	async fn store(
		&self,
		cx: &CallContext,
		request: RemoteStorageStoreRequest,
	) -> Subscription<RemoteStorageStoreItem, CallError<RemoteStorageStoreError>> {
		version(request)
			.exec(|request| async move {
				let access = self.storage_access(cx);
				let connection = self.connection.clone();
				work_subscription(move |items| async move {
					let storage = access?.open().await?;
					connection
						.require_remote_permission(
							latest::RemotePermission::RemoteStorageWrite,
							latest::RemoteStorageStoreError::PermissionDenied,
						)
						.await?;
					storage.store(request, items).await
				})
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.read"))]
	async fn read(
		&self,
		cx: &CallContext,
		request: RemoteStorageReadRequest,
	) -> Subscription<RemoteStorageReadItem, CallError<RemoteStorageReadError>> {
		version(request)
			.exec(|request| async move {
				let access = self.storage_access(cx);
				work_subscription(move |items| async move {
					access?.open().await?.read(request, items).await
				})
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.list"))]
	async fn list(
		&self,
		cx: &CallContext,
		request: RemoteStorageListRequest,
	) -> Result<RemoteStorageListResponse, CallError<RemoteStorageListError>> {
		version(request)
			.exec(|request| async move {
				self.storage_access(cx)?.open()
					.await?
					.list(request)
					.await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.describe"))]
	async fn describe(
		&self,
		cx: &CallContext,
		request: RemoteStorageDescribeRequest,
	) -> Result<RemoteStorageDescribeResponse, CallError<RemoteStorageDescribeError>> {
		version(request)
			.exec(|latest::RemoteStorageDescribeRequest { path }| async move {
				self.storage_access(cx)?.open()
					.await?
					.describe(path)
					.await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.remove"))]
	async fn remove(
		&self,
		cx: &CallContext,
		request: RemoteStorageRemoveRequest,
	) -> Result<RemoteStorageRemoveResponse, CallError<RemoteStorageRemoveError>> {
		version(request)
			.exec(|latest::RemoteStorageRemoveRequest { path }| async move {
				let storage =
					self.storage_access(cx)?.open().await?;
				self.connection
					.require_remote_permission(
						latest::RemotePermission::RemoteStorageWrite,
						latest::RemoteStorageRemoveError::PermissionDenied,
					)
					.await?;
				storage.remove(&path).await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.move"))]
	async fn r#move(
		&self,
		cx: &CallContext,
		request: RemoteStorageMoveRequest,
	) -> Result<RemoteStorageMoveResponse, CallError<RemoteStorageMoveError>> {
		version(request)
			.exec(|latest::RemoteStorageMoveRequest { from, to }| async move {
				let storage =
					self.storage_access(cx)?.open().await?;
				self.connection
					.require_remote_permission(
						latest::RemotePermission::RemoteStorageWrite,
						latest::RemoteStorageMoveError::PermissionDenied,
					)
					.await?;
				storage.r#move(&from, &to).await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.get_plan"))]
	async fn get_plan(
		&self,
		cx: &CallContext,
		request: RemoteStorageGetPlanRequest,
	) -> Result<RemoteStorageGetPlanResponse, CallError<RemoteStorageGetPlanError>> {
		version(request)
			.exec(|()| async move {
				self.storage_access(cx)?.open()
					.await?
					.plan()
					.await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.set_plan"))]
	async fn set_plan(
		&self,
		cx: &CallContext,
		request: RemoteStorageSetPlanRequest,
	) -> Result<RemoteStorageSetPlanResponse, CallError<RemoteStorageSetPlanError>> {
		version(request)
			.exec(|request| async move {
				self.storage_access(cx)?.open()
					.await?
					.set_plan(request)
					.await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.quote_plan"))]
	async fn quote_plan(
		&self,
		cx: &CallContext,
		request: RemoteStorageQuotePlanRequest,
	) -> Result<RemoteStorageQuotePlanResponse, CallError<RemoteStorageQuotePlanError>> {
		version(request)
			.exec(|request| async move {
				self.storage_access(cx)?.open()
					.await?
					.quote_plan(request)
					.await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "remote_storage.store_chunk"))]
	async fn store_chunk(
		&self,
		_cx: &CallContext,
		request: RemoteStorageStoreChunkRequest,
	) -> Result<RemoteStorageStoreChunkResponse, CallError<RemoteStorageStoreChunkError>> {
		version(request)
			.exec(
				|latest::RemoteStorageStoreChunkRequest { upload_id, offset, bytes }| async move {
					self.connection
						.services
						.remote_storage
						.deliver_chunk(
							&self.connection.product.product_id,
							upload_id,
							offset,
							bytes,
						)
						.map_err(CallError::Domain)
				},
			)
			.await
	}
}

/// A subscription whose items `work` sends while it runs, ending with the
/// error `work` returns, or normally once it succeeds. Dropping the
/// subscription drops `work`.
fn work_subscription<Item, Error, Work, Fut>(work: Work) -> Subscription<Item, CallError<Error>>
where
	Item: Send + 'static,
	Error: Send + 'static,
	Work: FnOnce(mpsc::Sender<Result<Item, CallError<Error>>>) -> Fut,
	Fut: Future<Output = Result<(), CallError<Error>>> + Send + 'static,
{
	let (items, receiver) = mpsc::channel(0);
	let mut outcome = items.clone();
	let running = work(items);
	let driver = async move {
		if let Err(error) = running.await {
			let _ = outcome.send(Err(error)).await;
		}
	};
	let driver = driver.into_stream().filter_map(|()| future::ready(None));
	Subscription::new(stream::select(receiver, driver))
}
