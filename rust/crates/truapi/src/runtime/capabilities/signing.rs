//! Product-facing signing capability adapters.

use tracing::{debug, instrument, warn};
use truapi::{
	CallContext, CallError,
	api::Signing,
	latest,
	versioned::signing::{
		HostCreateAndSubmitTransactionError, HostCreateAndSubmitTransactionRequest,
		HostCreateAndSubmitTransactionResponse, HostCreateTransactionError,
		HostCreateTransactionResponse, HostCreateTransactionWithLegacyAccountError,
		HostCreateTransactionWithLegacyAccountResponse, HostSignPayloadError,
		HostSignPayloadRequest, HostSignPayloadResponse, HostSignPayloadWithLegacyAccountError,
		HostSignPayloadWithLegacyAccountRequest, HostSignPayloadWithLegacyAccountResponse,
		HostSignRawError, HostSignRawRequest, HostSignRawResponse,
		HostSignRawWithLegacyAccountError, HostSignRawWithLegacyAccountRequest,
		HostSignRawWithLegacyAccountResponse, LegacyAccountTxPayload, ProductAccountTxPayload,
	},
};

use crate::{
	chain::DecodedCall,
	host_internal::extrinsic::{LocalTransactionError, local_transaction_metadata},
	runtime::{
		AccountHolder, LEGACY_ACCOUNT_UNAVAILABLE_REASON, LEGACY_PRODUCT_ACCOUNT_MISMATCH_REASON,
		LegacySigner, ProductRuntimeHost,
		authority::{
			AuthorityError, CreateTransactionAuthorityRequest, GrantKeeping,
			SignPayloadAuthorityRequest, SignRawAuthorityRequest,
		},
		legacy_transaction_call_error,
		review_content::ProductCallDescription,
		signing_call_error, transaction_call_error,
		versioning::version,
	},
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
				self.connection
					.require_chain_submit(latest::HostSignPayloadError::PermissionDenied)
					.await?;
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
			warn!("create_transaction: ignoring the deprecated contacts the caller declared");
		}
		version(request)
			.exec(|inner| async move {
				debug!("create_transaction: requesting signing-host signature");
				let payload = self.connection.serve(inner)?;
				self.connection
					.require_chain_submit(latest::HostCreateTransactionError::PermissionDenied)
					.await?;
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
			.exec(|request| async move {
				if !Self::SERVES_PRODUCT_CALLS {
					return Err(CallError::Unsupported);
				}
				self.confirm_product_call(cx, request).await
			})
			.await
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
	/// Whether this host serves product calls. Only a signing host does, and
	/// not in the browser, where no durable engine runs.
	const SERVES_PRODUCT_CALLS: bool =
		!cfg!(target_arch = "wasm32") && matches!(H::GRANT_KEEPING, GrantKeeping::Wallet);

	/// Checks that the caller may use the call's origin, decodes the call and
	/// asks the user to confirm it. The call is not registered or broadcast.
	async fn confirm_product_call(
		&self,
		cx: &CallContext,
		request: latest::HostCreateAndSubmitTransactionRequest,
	) -> Result<(), CallError<latest::HostCreateAndSubmitTransactionError>> {
		let request = self.connection.serve(request)?;
		let session = self.accounts.current_session().ok_or(CallError::Domain(
			latest::HostCreateAndSubmitTransactionError::PermissionDenied,
		))?;
		let latest::TransactionOrigin::ProductAccount(origin) = &request.origin;
		self.require_origin_access(cx, origin).await?;
		let call = self.decode_product_call(request.genesis_hash, &request.call_data).await?;
		let description = ProductCallDescription::new(&call);
		self.accounts
			.confirm_product_call(&session, cx, origin, &description)
			.await
			.map_err(product_call_error)
	}

	async fn require_origin_access(
		&self,
		cx: &CallContext,
		origin: &latest::ProductAccountId,
	) -> Result<(), CallError<latest::HostCreateAndSubmitTransactionError>> {
		if self.may_use_product_account(&origin.dot_ns_identifier, cx).await {
			return Ok(());
		}
		Err(CallError::Domain(latest::HostCreateAndSubmitTransactionError::PermissionDenied))
	}

	/// `call_data` decoded against the current metadata of `genesis_hash`,
	/// which must name the stack's Asset Hub or People chain.
	async fn decode_product_call(
		&self,
		genesis_hash: [u8; 32],
		call_data: &[u8],
	) -> Result<DecodedCall, CallError<latest::HostCreateAndSubmitTransactionError>> {
		let metadata = self.product_call_metadata(genesis_hash).await?;
		DecodedCall::decode(&metadata, call_data).map_err(|error| {
			debug!(%error, "create_and_submit_transaction: the call does not decode");
			CallError::Domain(latest::HostCreateAndSubmitTransactionError::FailedToDecode)
		})
	}

	async fn product_call_metadata(
		&self,
		genesis_hash: [u8; 32],
	) -> Result<subxt::ArcMetadata, CallError<latest::HostCreateAndSubmitTransactionError>> {
		let chains = self.connection.services.stack().chains();
		if genesis_hash != chains.asset_hub && genesis_hash != chains.people {
			return Err(CallError::Domain(
				latest::HostCreateAndSubmitTransactionError::UnsupportedChain,
			));
		}
		local_transaction_metadata(&self.connection.services.chain, genesis_hash)
			.await
			.map_err(product_call_metadata_error)
	}

	async fn sign_raw_with_watermark(
		&self,
		cx: &CallContext,
		request: latest::HostSignRawRequest,
		watermarked: bool,
	) -> Result<latest::HostSignPayloadResponse, CallError<latest::HostSignPayloadError>> {
		debug!("sign_raw: requesting signing-host signature");
		let request = self.connection.serve(request)?;
		self.connection
			.require_chain_submit(latest::HostSignPayloadError::PermissionDenied)
			.await?;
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
		self.connection
			.require_chain_submit(latest::HostSignPayloadError::PermissionDenied)
			.await?;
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

fn product_call_metadata_error(
	error: LocalTransactionError,
) -> CallError<latest::HostCreateAndSubmitTransactionError> {
	let reason = error.to_string();
	CallError::Domain(match error {
		LocalTransactionError::NoChainConnection(_) |
		LocalTransactionError::ChainUnavailable(_) => {
			latest::HostCreateAndSubmitTransactionError::ChainUnavailable { reason }
		},
		LocalTransactionError::UnsupportedTxExtVersion { .. } |
		LocalTransactionError::UnsupportedExtensions(_) |
		LocalTransactionError::Other(_) => {
			latest::HostCreateAndSubmitTransactionError::Unknown { reason }
		},
	})
}

fn product_call_error(
	error: AuthorityError,
) -> CallError<latest::HostCreateAndSubmitTransactionError> {
	match error {
		AuthorityError::ConfirmationFailed(error) => CallError::HostFailure {
			reason: format!("product call confirmation failed: {error:?}"),
		},
		error => CallError::Domain(product_call_refusal(error)),
	}
}

fn product_call_refusal(error: AuthorityError) -> latest::HostCreateAndSubmitTransactionError {
	match error {
		AuthorityError::Rejected | AuthorityError::Disconnected => {
			latest::HostCreateAndSubmitTransactionError::Rejected
		},
		AuthorityError::ChainUnavailable { reason } => {
			latest::HostCreateAndSubmitTransactionError::ChainUnavailable { reason }
		},
		AuthorityError::ConfirmationFailed(error) => {
			latest::HostCreateAndSubmitTransactionError::Unknown { reason: format!("{error:?}") }
		},
		AuthorityError::Cancelled(error) => {
			latest::HostCreateAndSubmitTransactionError::Unknown { reason: error.to_string() }
		},
		AuthorityError::NotSupported { reason } |
		AuthorityError::Unavailable { reason } |
		AuthorityError::Unknown { reason } => {
			latest::HostCreateAndSubmitTransactionError::Unknown { reason }
		},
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
