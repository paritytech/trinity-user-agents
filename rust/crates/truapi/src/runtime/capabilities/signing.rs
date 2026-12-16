//! Product-facing signing capability adapters.

#[cfg(not(target_arch = "wasm32"))]
mod durable_product_calls;
#[cfg(target_arch = "wasm32")]
mod unsupported_durable_product_calls;

use tracing::{debug, instrument};
use truapi::{
	CallContext, CallError, Subscription,
	api::Signing,
	latest,
	versioned::signing::{
		HostCreateAndSubmitTransactionError, HostCreateAndSubmitTransactionRequest,
		HostCreateAndSubmitTransactionResponse, HostCreateTransactionError,
		HostCreateTransactionResponse, HostCreateTransactionWithLegacyAccountError,
		HostCreateTransactionWithLegacyAccountResponse, HostDurableGroupError,
		HostDurableGroupItem, HostDurableGroupRequest, HostDurableGroupResponse,
		HostDurableListError, HostListDurableGroupsRequest, HostListDurableGroupsResponse,
		HostSignPayloadError, HostSignPayloadRequest, HostSignPayloadResponse,
		HostSignPayloadWithLegacyAccountError, HostSignPayloadWithLegacyAccountRequest,
		HostSignPayloadWithLegacyAccountResponse, HostSignRawError, HostSignRawRequest,
		HostSignRawResponse, HostSignRawWithLegacyAccountError,
		HostSignRawWithLegacyAccountRequest, HostSignRawWithLegacyAccountResponse,
		HostSubmitTransactionError, HostSubmitTransactionRequest, HostSubmitTransactionResponse,
		LegacyAccountTxPayload, ProductAccountTxPayload,
	},
};

use crate::runtime::{
	AccountHolder, LEGACY_ACCOUNT_UNAVAILABLE_REASON, LEGACY_PRODUCT_ACCOUNT_MISMATCH_REASON,
	LegacySigner, ProductRuntimeHost,
	authority::{
		AuthorityError, CreateTransactionAuthorityRequest, SignPayloadAuthorityRequest,
		SignRawAuthorityRequest,
	},
	legacy_transaction_call_error, signing_call_error, transaction_call_error, until_cancelled,
	versioning::version,
};

#[async_trait::async_trait]
impl<H: AccountHolder> Signing for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "signing.sign_payload"))]
	async fn sign_payload(
		&self,
		cx: &CallContext,
		request: HostSignPayloadRequest,
	) -> Result<HostSignPayloadResponse, CallError<HostSignPayloadError>> {
		version(request)
			.exec(|inner| async move {
				debug!("sign_payload: requesting signing-host signature");
				let request = self.connection.serve(inner)?;
				until_cancelled(
					cx,
					self.connection
						.require_chain_submit(latest::HostSignPayloadError::PermissionDenied),
				)
				.await
				.map_err(signing_call_error)??;
				let session = self
					.accounts
					.current_session()
					.ok_or(CallError::Domain(latest::HostSignPayloadError::Rejected))?;
				if !self.may_use_product_account(&request.account.dot_ns_identifier, cx).await {
					return Err(CallError::Domain(latest::HostSignPayloadError::PermissionDenied));
				}
				self.accounts
					.sign_payload(&session, cx, SignPayloadAuthorityRequest::Product(request))
					.await
					.map_err(signing_call_error)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.sign_raw"))]
	async fn sign_raw(
		&self,
		cx: &CallContext,
		request: HostSignRawRequest,
	) -> Result<HostSignRawResponse, CallError<HostSignRawError>> {
		version(request)
			.exec(|request| async move { self.sign_raw_with_watermark(cx, request, true).await })
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.sign_raw_unwatermarked_deprecated"))]
	async fn sign_raw_unwatermarked_deprecated(
		&self,
		cx: &CallContext,
		request: HostSignRawRequest,
	) -> Result<HostSignRawResponse, CallError<HostSignRawError>> {
		version(request)
			.exec(|request| async move {
				tracing::info!(
					"Temporary unwatermarked signing API is deprecated and will be removed: https://github.com/paritytech/trinity-user-agents/issues/612"
				);
				self.sign_raw_with_watermark(cx, request, false).await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.create_transaction"))]
	async fn create_transaction(
		&self,
		cx: &CallContext,
		request: ProductAccountTxPayload,
	) -> Result<HostCreateTransactionResponse, CallError<HostCreateTransactionError>> {
		if request.declares_contacts() {
			// Epoca callers previously relied on host substitution. Never send funds to a handle.
			return Err(CallError::Denied);
		}
		version(request)
			.exec(|inner| async move {
				debug!("create_transaction: requesting signing-host signature");
				let payload = self.connection.serve(inner)?;
				until_cancelled(
					cx,
					self.connection
						.require_chain_submit(latest::HostCreateTransactionError::PermissionDenied),
				)
				.await
				.map_err(transaction_call_error)??;
				let session = self
					.accounts
					.current_session()
					.ok_or(CallError::Domain(latest::HostCreateTransactionError::Rejected))?;
				if !self.may_use_product_account(&payload.signer.dot_ns_identifier, cx).await {
					return Err(CallError::Domain(
						latest::HostCreateTransactionError::PermissionDenied,
					));
				}
				let request = CreateTransactionAuthorityRequest::Product(payload);
				self.accounts
					.create_transaction(&session, cx, request)
					.await
					.map_err(transaction_call_error)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.create_and_submit_transaction"))]
	async fn create_and_submit_transaction(
		&self,
		cx: &CallContext,
		request: HostCreateAndSubmitTransactionRequest,
	) -> Result<
		HostCreateAndSubmitTransactionResponse,
		CallError<HostCreateAndSubmitTransactionError>,
	> {
		version(request)
			.exec(|request| self.confirm_and_register_call(cx, request))
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.submit_transaction"))]
	async fn submit_transaction(
		&self,
		_cx: &CallContext,
		request: HostSubmitTransactionRequest,
	) -> Result<HostSubmitTransactionResponse, CallError<HostSubmitTransactionError>> {
		version(request).exec(|request| self.register_signed_transaction(request)).await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.query_group"))]
	async fn query_group(
		&self,
		_cx: &CallContext,
		request: HostDurableGroupRequest,
	) -> Result<HostDurableGroupResponse, CallError<HostDurableGroupError>> {
		version(request).exec(|request| self.read_group(request)).await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.observe_group"))]
	async fn observe_group(
		&self,
		_cx: &CallContext,
		request: HostDurableGroupRequest,
	) -> Subscription<HostDurableGroupItem, CallError<HostDurableGroupError>> {
		version(request).exec(|request| async move { self.follow_group(request) }).await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.list_groups"))]
	async fn list_groups(
		&self,
		_cx: &CallContext,
		request: HostListDurableGroupsRequest,
	) -> Result<HostListDurableGroupsResponse, CallError<HostDurableListError>> {
		version(request).exec(|_request| self.list_product_groups()).await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.sign_payload_with_legacy_account"))]
	async fn sign_payload_with_legacy_account(
		&self,
		cx: &CallContext,
		request: HostSignPayloadWithLegacyAccountRequest,
	) -> Result<
		HostSignPayloadWithLegacyAccountResponse,
		CallError<HostSignPayloadWithLegacyAccountError>,
	> {
		version(request)
			.exec(|inner| async move {
				let session = self
					.accounts
					.current_session()
					.ok_or(CallError::Domain(latest::HostSignPayloadError::Rejected))?;
				let signer = self
					.classify_legacy_address_signer(cx, &session, &inner.signer)
					.await
					.map_err(|err| {
						CallError::Domain(
							err.into_host_error(LEGACY_PRODUCT_ACCOUNT_MISMATCH_REASON),
						)
					})?;
				let LegacySigner::Product(product_account) = signer else {
					return Err(CallError::Domain(latest::HostSignPayloadError::Unknown {
						reason: LEGACY_PRODUCT_ACCOUNT_MISMATCH_REASON.to_string(),
					}));
				};
				self.connection
					.require_chain_submit(latest::HostSignPayloadError::PermissionDenied)
					.await?;
				let request =
					SignPayloadAuthorityRequest::LegacyAccount { product_account, request: inner };
				self.accounts
					.sign_payload(&session, cx, request)
					.await
					.map_err(signing_call_error)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.sign_raw_with_legacy_account"))]
	async fn sign_raw_with_legacy_account(
		&self,
		cx: &CallContext,
		request: HostSignRawWithLegacyAccountRequest,
	) -> Result<HostSignRawWithLegacyAccountResponse, CallError<HostSignRawWithLegacyAccountError>>
	{
		version(request)
			.exec(|request| async move {
				self.sign_raw_with_legacy_account_with_watermark(cx, request, true).await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.sign_raw_unwatermarked_deprecated_with_legacy_account"))]
	async fn sign_raw_unwatermarked_deprecated_with_legacy_account(
		&self,
		cx: &CallContext,
		request: HostSignRawWithLegacyAccountRequest,
	) -> Result<HostSignRawWithLegacyAccountResponse, CallError<HostSignRawWithLegacyAccountError>>
	{
		version(request)
			.exec(|request| async move {
				tracing::info!(
					"Temporary unwatermarked signing API is deprecated and will be removed: https://github.com/paritytech/trinity-user-agents/issues/612"
				);
				self.sign_raw_with_legacy_account_with_watermark(cx, request, false).await
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "signing.create_transaction_with_legacy_account"))]
	async fn create_transaction_with_legacy_account(
		&self,
		cx: &CallContext,
		request: LegacyAccountTxPayload,
	) -> Result<
		HostCreateTransactionWithLegacyAccountResponse,
		CallError<HostCreateTransactionWithLegacyAccountError>,
	> {
		version(request)
			.exec(|inner| async move {
				let session = self.accounts.current_session().ok_or(CallError::Domain(
					latest::HostCreateTransactionWithLegacyAccountError::Rejected,
				))?;
				let signer = self
					.classify_legacy_signer(cx, &session, inner.signer)
					.await
					.map_err(|err| {
						CallError::Domain(
							latest::HostCreateTransactionWithLegacyAccountError::Unknown {
								reason: err.into_reason(LEGACY_PRODUCT_ACCOUNT_MISMATCH_REASON),
							},
						)
					})?;
				self.connection
					.require_chain_submit(
						latest::HostCreateTransactionWithLegacyAccountError::PermissionDenied,
					)
					.await?;
				let authority_request = match signer {
					LegacySigner::Product(product_account) => {
						CreateTransactionAuthorityRequest::LegacyAccount {
							product_account,
							request: inner,
						}
					},
					LegacySigner::Identity(_) => {
						CreateTransactionAuthorityRequest::IdentityAccount(inner)
					},
				};
				self.accounts
					.create_transaction(&session, cx, authority_request)
					.await
					.map(|response| latest::HostCreateTransactionWithLegacyAccountResponse {
						transaction: response.transaction,
					})
					.map_err(legacy_transaction_call_error)
			})
			.await
	}
}

impl<H: AccountHolder> ProductRuntimeHost<H> {
	async fn sign_raw_with_watermark(
		&self,
		cx: &CallContext,
		request: latest::HostSignRawRequest,
		watermarked: bool,
	) -> Result<latest::HostSignPayloadResponse, CallError<latest::HostSignPayloadError>> {
		debug!("sign_raw: requesting signing-host signature");
		let request = self.connection.serve(request)?;
		until_cancelled(
			cx,
			self.connection
				.require_chain_submit(latest::HostSignPayloadError::PermissionDenied),
		)
		.await
		.map_err(signing_call_error)??;
		let session = self
			.accounts
			.current_session()
			.ok_or(CallError::Domain(latest::HostSignPayloadError::Rejected))?;
		if !self.may_use_product_account(&request.account.dot_ns_identifier, cx).await {
			return Err(CallError::Domain(latest::HostSignPayloadError::PermissionDenied));
		}
		self.accounts
			.sign_raw(&session, cx, SignRawAuthorityRequest::Product(request), watermarked)
			.await
			.map_err(raw_signing_call_error)
	}

	async fn sign_raw_with_legacy_account_with_watermark(
		&self,
		cx: &CallContext,
		request: latest::HostSignRawWithLegacyAccountRequest,
		watermarked: bool,
	) -> Result<latest::HostSignPayloadResponse, CallError<latest::HostSignPayloadError>> {
		let inner = request;
		let session = self
			.accounts
			.current_session()
			.ok_or(CallError::Domain(latest::HostSignPayloadError::Rejected))?;
		let signer =
			self.classify_legacy_address_signer(cx, &session, &inner.signer).await.map_err(
				|err| CallError::Domain(err.into_host_error(LEGACY_ACCOUNT_UNAVAILABLE_REASON)),
			)?;
		until_cancelled(
			cx,
			self.connection
				.require_chain_submit(latest::HostSignPayloadError::PermissionDenied),
		)
		.await
		.map_err(signing_call_error)??;
		let authority_request = match signer {
			LegacySigner::Product(product_account) => {
				SignRawAuthorityRequest::LegacyAccount { product_account, request: inner }
			},
			LegacySigner::Identity(account) => {
				SignRawAuthorityRequest::IdentityAccount { account, request: inner }
			},
		};
		self.accounts
			.sign_raw(&session, cx, authority_request, watermarked)
			.await
			.map_err(raw_signing_call_error)
	}
}

fn raw_signing_call_error(error: AuthorityError) -> CallError<latest::HostSignPayloadError> {
	match error {
		AuthorityError::ConfirmationFailed(error) => {
			CallError::HostFailure { reason: format!("sign raw confirmation failed: {error:?}") }
		},
		error => signing_call_error(error),
	}
}
