//! Product-facing preimage capability adapters.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use futures::StreamExt;
use tracing::{info, instrument, warn};
use truapi::{
	CallContext, CallError, Subscription,
	api::Preimage,
	latest,
	versioned::preimage::{
		PreimageSubmitError, RemotePreimageListError, RemotePreimageListRequest,
		RemotePreimageListResponse, RemotePreimageLookupSubscribeError,
		RemotePreimageLookupSubscribeItem, RemotePreimageLookupSubscribeRequest,
		RemotePreimageSetAutoRenewError, RemotePreimageSetAutoRenewRequest,
		RemotePreimageSetAutoRenewResponse, RemotePreimageStatusError, RemotePreimageStatusRequest,
		RemotePreimageStatusResponse, RemotePreimageSubmitRequest, RemotePreimageSubmitResponse,
	},
};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use crate::{
	host_internal::{
		bulletin::{allowance_signer, preimage_key},
		sso_messages::AutoRenewChange,
	},
	runtime::{
		AccountHolder, AuthoritySession, BulletinAllowanceKey, PERMISSION_DENIED_REASON,
		PREIMAGE_BULLETIN_AUTHORIZATION_WAIT, PREIMAGE_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
		PREIMAGE_SUBMIT_TIMEOUT, ProductRuntimeHost, bulletin_allowance_error_reason,
		bulletin_rpc::BulletinSubmitError,
		preimage_submit_error, remote_authority_call, remote_authority_context,
		remote_authority_context_until,
		statement_allowance::{
			StoredData, fetch_bulletin_allowance, rpc::RpcClient, wait_bulletin_authorization,
		},
		versioning::version,
	},
};
use subxt::tx::Signer;

impl<H: AccountHolder> ProductRuntimeHost<H> {
	/// Extend the product's Bulletin authorization before signing a payload it
	/// cannot hold, so the chain never rejects a submission the host could see coming.
	async fn bulletin_allowance_for(
		&self,
		cx: &CallContext,
		deadline: Instant,
		session: &AuthoritySession,
		allowance: BulletinAllowanceKey,
		size: u64,
	) -> Result<BulletinAllowanceKey, String> {
		let rpc = RpcClient::new(
			self.connection
				.services
				.bulletin
				.client("Bulletin authorization")
				.await
				.map_err(|error| error.to_string())?,
		);
		let target = allowance_signer(&allowance)?.account_id().0;
		let current = fetch_bulletin_allowance(&rpc, &target)
			.await
			.map_err(|error| error.to_string())?;
		if current.is_some_and(|info| info.can_store(size)) {
			info!(
				product = %self.connection.product_id(),
				size,
				"Bulletin authorization sufficient for the preimage"
			);
			return Ok(allowance);
		}
		info!(
			product = %self.connection.product_id(),
			size,
			?current,
			"extending Bulletin authorization before submitting the preimage"
		);
		let authority_cx = remote_authority_context_until(
			cx,
			PREIMAGE_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
			deadline,
		);
		let allowance = remote_authority_call(
			&authority_cx,
			self.accounts.refresh_bulletin_allowance_key(&authority_cx, session),
		)
		.await
		.map_err(bulletin_allowance_error_reason)?;
		let replacement = allowance_signer(&allowance)?.account_id().0;
		let baseline = (replacement == target).then_some(current).flatten();
		let timeout = PREIMAGE_BULLETIN_AUTHORIZATION_WAIT
			.min(deadline.saturating_duration_since(Instant::now()));
		wait_bulletin_authorization(&rpc, &replacement, baseline, size, timeout)
			.await
			.map_err(|error| error.to_string())?;
		Ok(allowance)
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Preimage for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "preimage.lookup_subscribe"))]
	async fn lookup_subscribe(
		&self,
		_cx: &CallContext,
		request: RemotePreimageLookupSubscribeRequest,
	) -> Subscription<
		RemotePreimageLookupSubscribeItem,
		CallError<RemotePreimageLookupSubscribeError>,
	> {
		version(request)
			.exec(|latest::RemotePreimageLookupSubscribeRequest { key }| async move {
				// Emit an answer that cannot change, then keep the subscription
				// open until the caller unsubscribes, since there is nothing left
				// to report.
				let final_answer = |value| {
					let item = latest::RemotePreimageLookupSubscribeItem { value };
					let stream = futures::stream::once(async move { Ok(item) })
						.chain(futures::stream::pending());
					Subscription::new(stream)
				};

				// A preimage key is a blake2b-256 digest, so no value can answer a
				// key of any other length.
				let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) else {
					return final_answer(None);
				};

				// A cache hit is final: preimages are content-addressed and immutable.
				if let Some(value) = self.connection.services.cached_preimage(&key) {
					return final_answer(Some(value));
				}

				// Otherwise delegate to the host content backend, verifying that any
				// returned value hashes to the requested key so a compromised backend
				// cannot feed products forged content. A mismatch is reported as a
				// miss, so the product still gets its initial current-value/miss
				// emission.
				let stream = self.connection.platform.lookup_preimage(key).map(move |item| {
					let value = match item {
						Ok(value) => value,
						Err(error) => {
							warn!(
								reason = %error.reason,
								"preimage lookup platform stream failed"
							);
							return Err(CallError::HostFailure { reason: error.reason });
						},
					};
					let value = value.filter(|value| {
						let matches = preimage_key(value) == key;
						if !matches {
							warn!(
								"preimage lookup returned a value whose hash does not match the \
		                         requested key; downgrading to a miss"
							);
						}
						matches
					});
					Ok(latest::RemotePreimageLookupSubscribeItem { value })
				});
				Subscription::new(stream)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "preimage.submit"))]
	async fn submit(
		&self,
		cx: &CallContext,
		request: RemotePreimageSubmitRequest,
	) -> Result<RemotePreimageSubmitResponse, CallError<PreimageSubmitError>> {
		version(request)
			.exec(|value| async move {
				let Some(session) = self.accounts.current_session() else {
					return Err(preimage_submit_error("No active session".to_string()));
				};
				let bulletin = &self.connection.services.bulletin;
				self.connection
					.require_remote_permission(
						latest::RemotePermission::PreimageSubmit,
						latest::PreimageSubmitError::Unknown {
							reason: PERMISSION_DENIED_REASON.to_string(),
						},
					)
					.await?;
				let submission_deadline = Instant::now() + PREIMAGE_SUBMIT_TIMEOUT;
				let authority_cx = remote_authority_context_until(
					cx,
					PREIMAGE_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
					submission_deadline,
				);
				let allowance = remote_authority_call(
					&authority_cx,
					self.accounts.bulletin_allowance_key(&authority_cx, &session),
				)
				.await
				.map_err(|err| preimage_submit_error(bulletin_allowance_error_reason(err)))?;

				#[cfg(feature = "test-host")]
				if self.accounts.submits_preimages_locally() {
					let key = preimage_key(&value);
					self.connection.services.keep_local_preimage(key, value);
					return Ok(key.to_vec());
				}

				let allowance = self
					.bulletin_allowance_for(
						cx,
						submission_deadline,
						&session,
						allowance,
						value.len() as u64,
					)
					.await
					.map_err(preimage_submit_error)?;
				let key = match bulletin
					.submit_preimage(cx, submission_deadline, &allowance, &value)
					.await
				{
					Ok(key) => key,
					Err(BulletinSubmitError::AllowanceRejected { phase }) => {
						warn!(
							product = %self.connection.product_id(),
							%phase,
							"Bulletin rejected the preimage allowance; extending it and resubmitting once"
						);
						let authority_cx = remote_authority_context_until(
							cx,
							PREIMAGE_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
							submission_deadline,
						);
						let allowance = remote_authority_call(
							&authority_cx,
							self.accounts.refresh_bulletin_allowance_key(&authority_cx, &session),
						)
						.await
						.map_err(|err| {
							preimage_submit_error(bulletin_allowance_error_reason(err))
						})?;
						bulletin
							.submit_preimage(cx, submission_deadline, &allowance, &value)
							.await
							.map_err(|err| preimage_submit_error(err.to_string()))?
					},
					Err(err) => return Err(preimage_submit_error(err.to_string())),
				};
				// Move the owned body into the lookup cache (no extra copy) so an
				// immediate product lookup hits before the content backend has it.
				self.prime_preimage_cache(&key, value);
				Ok(key)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "preimage.set_auto_renew"))]
	async fn set_auto_renew(
		&self,
		cx: &CallContext,
		request: RemotePreimageSetAutoRenewRequest,
	) -> Result<RemotePreimageSetAutoRenewResponse, CallError<RemotePreimageSetAutoRenewError>> {
		version(request)
			.exec(|latest::RemotePreimageSetAutoRenewRequest { keys, enabled }| async move {
				use latest::RemotePreimageSetAutoRenewError as Error;

				let unknown = |reason: String| CallError::Domain(Error::Unknown { reason });
				if keys.len() > latest::RENEWAL_LIST_MAX_ITEMS {
					return Err(CallError::Domain(Error::TooManyKeys));
				}
				if keys.is_empty() {
					return Ok(());
				}
				let session = self
					.accounts
					.current_session()
					.ok_or_else(|| unknown("No active session".to_string()))?;
				self.connection
					.require_remote_permission(
						latest::RemotePermission::PreimageSubmit,
						Error::Unknown { reason: PERMISSION_DENIED_REASON.to_string() },
					)
					.await?;
				let change = if enabled {
					let sizes = self.stored_sizes(&keys).await.map_err(unknown)?;
					let mut items = Vec::new();
					let mut missing = Vec::new();
					for (key, size) in keys.into_iter().zip(sizes) {
						match size {
							Some(size) => items.push(latest::AutoRenewItem { key, size }),
							None => missing.push(key),
						}
					}
					if !missing.is_empty() {
						return Err(CallError::Domain(Error::NotFound { keys: missing }));
					}
					AutoRenewChange::On { items }
				} else {
					AutoRenewChange::Off { keys }
				};
				let cx = remote_authority_context(cx);
				remote_authority_call(&cx, self.accounts.set_auto_renew(&cx, &session, change))
					.await
					.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "preimage.status"))]
	async fn status(
		&self,
		_cx: &CallContext,
		request: RemotePreimageStatusRequest,
	) -> Result<RemotePreimageStatusResponse, CallError<RemotePreimageStatusError>> {
		version(request)
			.exec(|latest::RemotePreimageStatusRequest { key }| async move {
				use latest::RemotePreimageStatusError as Error;

				let stored = self
					.stored_data(&key)
					.await
					.map_err(|reason| CallError::Domain(Error::Unknown { reason }))?;
				let StoredData { size, stored_until, prepaid_renewal } =
					stored.ok_or(CallError::Domain(Error::NotFound))?;
				Ok(latest::RemotePreimageStatusResponse { size, stored_until, prepaid_renewal })
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "preimage.list"))]
	async fn list(
		&self,
		cx: &CallContext,
		request: RemotePreimageListRequest,
	) -> Result<RemotePreimageListResponse, CallError<RemotePreimageListError>> {
		version(request)
			.exec(|()| async move {
				let unknown = |reason: String| CallError::Domain(latest::GenericError { reason });
				let session = self
					.accounts
					.current_session()
					.ok_or_else(|| unknown("No active session".to_string()))?;
				let cx = remote_authority_context(cx);
				let items = remote_authority_call(&cx, self.accounts.renewal_list(&cx, &session))
					.await
					.map_err(|error| unknown(error.to_string()))?;
				Ok(latest::RemotePreimageListResponse { items })
			})
			.await
	}
}

impl<H: AccountHolder> ProductRuntimeHost<H> {
	/// What Bulletin stores under `key`, or `None` when it stores nothing.
	///
	/// A preimage key is a blake2b-256 digest, so nothing is stored under a
	/// key of any other length.
	async fn stored_data(&self, key: &[u8]) -> Result<Option<StoredData>, String> {
		let Ok(key) = <[u8; 32]>::try_from(key) else {
			return Ok(None);
		};
		let client = self
			.connection
			.services
			.bulletin
			.client("Bulletin stored data")
			.await
			.map_err(|error| error.to_string())?;
		StoredData::fetch(&RpcClient::new(client), &key)
			.await
			.map_err(|error| error.to_string())
	}

	/// The sizes of the data Bulletin stores under `keys`, in their order,
	/// `None` where it stores nothing.
	async fn stored_sizes(&self, keys: &[Vec<u8>]) -> Result<Vec<Option<u64>>, String> {
		// As in `stored_data`, nothing is stored under a key that is no digest.
		let hashes: Vec<[u8; 32]> = keys
			.iter()
			.filter_map(|key| <[u8; 32]>::try_from(key.as_slice()).ok())
			.collect();
		let client = self
			.connection
			.services
			.bulletin
			.client("Bulletin stored sizes")
			.await
			.map_err(|error| error.to_string())?;
		let mut sizes = StoredData::fetch_sizes(&RpcClient::new(client), &hashes)
			.await
			.map_err(|error| error.to_string())?
			.into_iter();
		Ok(keys
			.iter()
			.map(|key| if key.len() == 32 { sizes.next().flatten() } else { None })
			.collect())
	}
}
