//! Incoming SSO account requests and wallet grant responses.

use std::sync::Arc;

use futures::{StreamExt, future::BoxFuture};
use tracing::warn;
use truapi::latest as api;

use super::{
	authority::{AccountGrant, AccountGrantOutcome, AccountInvocation, Allowance},
	product_consent::ProductConsent,
	signing_host::WalletAccountHolder,
	validate_vrf_transcript,
};
use crate::{
	host_internal::{
		permissions::{ChatAuthorityConsent, PermissionsService},
		sso_messages::{
			CreateAccountProofResponse, CreateTransactionLegacyPayload, CreateTransactionPayload,
			CreateTransactionRequest, CreateTransactionResponse,
			CreateTransactionWithLegacyAccountRequest, GetAccountAliasResponse, HonourOperation,
			HonourResponse, HonourStatusQuery, HonourStatusResponse, ListRingVrfKeysResponse,
			MediaEndpointCertificationError, MediaEndpointCertificationRequest,
			MediaEndpointCertificationResponse, PaymentTopUpError, PaymentTopUpRequest,
			PaymentTopUpResponse, ProductDeviceChatResponse, ProductRequest, ProductSubtreeRequest,
			ProductSubtreeResponse, RegisterRingVrfKeyResponse, RemoteMessage,
			ResourceAllocationRequest, ResourceAllocationResponse, RingVrfSignResponse,
			RotateSessionError, RotateSessionRequest, RotateSessionResponse,
			SignRawWithLegacyAccountRequest, SignRawWithLegacyAccountResponse, SignRequest,
			SignResponse, SignVrfResponse, SsoAllocatedResource, SsoAllocationOutcome,
			SsoProductDeviceChatOperation, StatementStoreProductSignRequest,
			StatementStoreProductSignResponse,
		},
		sso_wire::ResponseOutcome,
	},
	host_logic::{
		product_account::product_public_key_to_address,
		statement_store::validate_unsigned_statement_signing_payload,
	},
	platform::{
		ExecutableKind, PermissionAuthorizationRequest, PermissionAuthorizationStatus,
		ProductContext, ProductId, ResourceAllocationReview, SignVrfReview,
		StatementStoreProductSignReview, UserConfirmationReview,
	},
	runtime::{
		authority::{
			AccountHolder, AuthorityError, AuthoritySession, CreateTransactionAuthorityRequest,
			ProductDeviceChatAuthorityRequest, SignPayloadAuthorityRequest,
			SignRawAuthorityRequest, chat_requires_preimage_submit,
		},
		services::RuntimeServices,
		sso_service::{Dispatch, SsoReply, SsoRequestContext, SsoWithdrawals},
	},
};

/// Incoming requests for one authenticated wallet activation and peer.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Object))]
pub struct SsoAccountHolderService {
	wallet: Arc<WalletAccountHolder>,
	/// The wallet's host accounts, which serve Chat and top-up for the peer.
	accounts: Arc<super::HostAccounts<WalletAccountHolder>>,
	consent: Arc<ProductConsent>,
	services: Arc<RuntimeServices>,
	session: AuthoritySession,
	withdrawals: SsoWithdrawals,
}

impl SsoAccountHolderService {
	/// Bind one peer to the activation that authenticated its transport, confirming
	/// each of its requests through `consent` with prompts on this runtime's platform.
	pub fn new(
		wallet: Arc<WalletAccountHolder>,
		accounts: Arc<super::HostAccounts<WalletAccountHolder>>,
		consent: Arc<ProductConsent>,
		services: Arc<RuntimeServices>,
		session: AuthoritySession,
	) -> Self {
		Self {
			wallet,
			accounts,
			consent,
			services,
			session,
			withdrawals: SsoWithdrawals::default(),
		}
	}

	/// Run the wallet's `operation` only once the user confirms the paired host's request.
	///
	/// A request whose review names a product the stack does not serve is
	/// refused before the user is asked, because the wallet would refuse it
	/// anyway. Each handler serves the relayed caller and the products its
	/// payload names before the wallet sees them.
	async fn confirmed<'a, T, F>(
		&self,
		invocation: AccountInvocation<'a>,
		review: UserConfirmationReview,
		operation: impl FnOnce(AccountInvocation<'a>) -> F,
	) -> Result<T, AuthorityError>
	where
		F: Future<Output = Result<T, AuthorityError>>,
	{
		self.review(&invocation, review).await?;
		operation(invocation).await
	}

	/// Show `review` to the user, once the stack serves every product in it.
	/// Fails when the user does not confirm it.
	async fn review(
		&self,
		invocation: &AccountInvocation<'_>,
		review: UserConfirmationReview,
	) -> Result<(), AuthorityError> {
		let review = self.wallet.serve(review)?.into_inner();
		self.consent
			.review(
				invocation.call,
				invocation.caller.clone(),
				self.services.platform.as_ref(),
				review,
			)
			.await
	}

	/// Require the activation that authenticated this peer.
	pub fn require_current_session(&self) -> Result<(), AuthorityError> {
		self.wallet.require_current_session(&self.session).map(drop)
	}

	/// Apply a withdrawal without waiting behind the request it cancels.
	pub fn handle_control(&self, message: &RemoteMessage) -> Option<Dispatch> {
		let target = message.withdrawn_request_id()?;
		self.withdrawals.withdraw(target);
		Some(Dispatch::Withdraw(target.to_string()))
	}

	/// Answer a request without releasing stale or withdrawn wallet results.
	pub async fn answer(&self, message: RemoteMessage) -> Result<Dispatch, AuthorityError> {
		if let Some(control) = self.handle_control(&message) {
			return Ok(control);
		}
		let Some(request) = self.withdrawals.begin(&message.message_id) else {
			return Ok(Dispatch::Withdrawn);
		};
		if self.require_current_session().is_err() {
			return Ok(self.dispatch(None, message).await);
		}
		let cx = SsoRequestContext::new(
			&message.message_id,
			self.session.clone(),
			request.cancel.clone(),
		);
		let dispatch = self.dispatch(Some(cx), message.clone()).await;
		if matches!(dispatch, Dispatch::Response(_)) {
			if request.cancel.is_cancelled() {
				return Ok(Dispatch::Withdrawn);
			}
			if self.require_current_session().is_err() {
				return Ok(self.dispatch(None, message).await);
			}
		}
		Ok(dispatch)
	}

	async fn serve_sign(
		&self,
		cx: &SsoRequestContext,
		request: SignRequest,
	) -> Result<api::HostSignPayloadResponse, String> {
		let watermarked = matches!(request, SignRequest::Raw(_));
		async {
			match request {
				SignRequest::Payload(request) => {
					// A relayed request carries no caller identity, and this role
					// confirms every one of them anyway.
					let invocation = cx.account_invocation(None);
					let request =
						SignPayloadAuthorityRequest::Product(self.wallet.serve(*request)?);
					let review = request.review(&invocation.caller);
					self.confirmed(invocation, review, |invocation| {
						self.wallet.sign_payload(invocation, request)
					})
					.await
				},
				SignRequest::Raw(raw) | SignRequest::RawUnwatermarkedDeprecated(raw) => {
					let request = SignRawAuthorityRequest::Product(self.wallet.serve(raw)?);
					self.serve_sign_raw(cx, request, watermarked).await
				},
				SignRequest::RawWithLegacyAccountUnwatermarkedDeprecated(request) => {
					self.serve_sign_raw_with_legacy_account(cx, request, false).await
				},
			}
		}
		.await
		.map_err(|error| error.to_string())
	}

	async fn serve_sign_raw(
		&self,
		cx: &SsoRequestContext,
		request: SignRawAuthorityRequest,
		watermarked: bool,
	) -> Result<api::HostSignPayloadResponse, AuthorityError> {
		let invocation = cx.account_invocation(None);
		let review = request.review(&invocation.caller, watermarked);
		self.confirmed(invocation, review, |invocation| {
			self.wallet.sign_raw(invocation, request, watermarked)
		})
		.await
	}

	async fn serve_sign_raw_with_legacy_account(
		&self,
		cx: &SsoRequestContext,
		request: SignRawWithLegacyAccountRequest,
		watermarked: bool,
	) -> Result<api::HostSignPayloadResponse, AuthorityError> {
		self.wallet.require_identity_account(&cx.session, request.account)?;
		let public_request = api::HostSignRawWithLegacyAccountRequest {
			signer: product_public_key_to_address(request.account),
			payload: request.data,
		};
		self.serve_sign_raw(
			cx,
			SignRawAuthorityRequest::IdentityAccount {
				account: request.account,
				request: public_request,
			},
			watermarked,
		)
		.await
	}

	async fn serve_create_transaction(
		&self,
		cx: &SsoRequestContext,
		request: CreateTransactionAuthorityRequest,
	) -> CreateTransactionResponse {
		let invocation = cx.account_invocation(None);
		let review = request.review(&invocation.caller);
		self.confirmed(invocation, review, |invocation| {
			self.wallet.create_transaction(invocation, request)
		})
		.await
		.map(|response| response.transaction)
		.map_err(AuthorityError::into_sso_reason)
	}
}

fn allocation_reply(
	payload: Result<Vec<SsoAllocationOutcome>, String>,
	failures: Vec<String>,
) -> SsoReply<ResourceAllocationResponse> {
	let mut outcome = resource_allocation_outcome(&payload);
	if !failures.is_empty() {
		let details = failures.join("; ").replace(['\r', '\n'], " ");
		outcome.reason = Some(match outcome.reason {
			Some(summary) => format!("{summary}: {details}"),
			None => details,
		});
	}
	SsoReply::from(payload).with_outcome(outcome)
}

/// Transcript outcome for an allocation batch: `ok` only when every requested
/// resource was allocated; otherwise `rejected`, `partial`, or `not_available`
/// with a count summary.
fn resource_allocation_outcome(
	payload: &Result<Vec<SsoAllocationOutcome>, String>,
) -> ResponseOutcome {
	let outcomes = match payload {
		Ok(outcomes) => outcomes,
		Err(reason) => {
			return ResponseOutcome { outcome: "error", reason: Some(reason.clone()) };
		},
	};
	let total = outcomes.len();
	let count = |wanted: fn(&SsoAllocationOutcome) -> bool| {
		outcomes.iter().filter(|outcome| wanted(outcome)).count()
	};
	let allocated = count(|outcome| matches!(outcome, SsoAllocationOutcome::Allocated(_)));
	let rejected = count(|outcome| matches!(outcome, SsoAllocationOutcome::Rejected));
	let unavailable = count(|outcome| matches!(outcome, SsoAllocationOutcome::NotAvailable));
	if allocated == total {
		return ResponseOutcome { outcome: "ok", reason: None };
	}
	if allocated > 0 {
		let mut reason = format!("{allocated} of {total} requested resources allocated");
		if rejected > 0 {
			reason.push_str(&format!("; {rejected} rejected"));
		}
		if unavailable > 0 {
			reason.push_str(&format!("; {unavailable} unavailable"));
		}
		return ResponseOutcome { outcome: "partial", reason: Some(reason) };
	}
	if rejected > 0 {
		let reason = if rejected == total {
			if total == 1 {
				"Requested resource was rejected".to_string()
			} else {
				format!("All {total} requested resources were rejected")
			}
		} else {
			format!("No resources allocated; {rejected} rejected; {unavailable} unavailable")
		};
		return ResponseOutcome { outcome: "rejected", reason: Some(reason) };
	}
	ResponseOutcome {
		outcome: "not_available",
		reason: Some(if total == 1 {
			"Requested resource is not available".to_string()
		} else {
			format!("None of the {total} requested resources are available")
		}),
	}
}

#[truapi_macros::sso_service]
impl SsoAccountHolderService {
	/// Incoming funding uses only supplied secrets, not any outgoing-spend grant.
	async fn payment_top_up(
		&self,
		cx: &SsoRequestContext,
		mut request: PaymentTopUpRequest,
	) -> PaymentTopUpResponse {
		async {
			request.calling_product_id =
				self.wallet.serve(request.calling_product_id.clone())?.into_inner();
			self.accounts.payment_top_up(&cx.call, &cx.session, request).await
		}
		.await
		.map_err(|error| PaymentTopUpError(error.into()))
	}

	/// Sign a payload or raw bytes with a product account.
	async fn sign(&self, cx: &SsoRequestContext, request: SignRequest) -> SignResponse {
		let payload = self.serve_sign(cx, request).await;
		if let Err(reason) = &payload {
			warn!(%reason, "sign request failed");
		}
		payload
	}

	/// Derive a contextual alias for a registered ring-VRF key.
	async fn get_account_alias(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountGetAliasRequest>,
	) -> GetAccountAliasResponse {
		let caller = self.wallet.serve(request.calling_product_id)?;
		let payload = self.wallet.serve(request.payload)?;
		self.wallet.account_alias(cx.account_invocation(Some(&caller)), payload).await
	}

	/// Allocate SSO-backed resources for a product.
	async fn resource_allocation(
		&self,
		cx: &SsoRequestContext,
		request: ResourceAllocationRequest,
	) -> ResourceAllocationResponse {
		let mut failures = Vec::new();
		let payload = async {
			let count = request.resources.len();
			let caller = self
				.wallet
				.serve(request.calling_product_id)
				.map_err(|error| error.to_string())?;
			let invocation = cx.account_invocation(Some(&caller));
			let review = UserConfirmationReview::ResourceAllocation(ResourceAllocationReview {
				calling_product_id: ProductId::clone(&caller),
				resources: request.resources.clone(),
			});
			let allocation = |invocation| {
				self.wallet.allocate_grants(
					invocation,
					api::HostRequestResourceAllocationRequest { resources: request.resources },
					request.on_existing,
				)
			};
			let mut grants = match self.confirmed(invocation, review, allocation).await {
				Ok(grants) => grants,
				Err(AuthorityError::Rejected) => {
					return Ok(vec![SsoAllocationOutcome::Rejected; count]);
				},
				Err(error) => return Err(error.to_string()),
			};
			let mut outcomes = Vec::with_capacity(count);
			while let Some(grant) = grants.next().await {
				outcomes.push(match grant {
					Ok(AccountGrantOutcome::Allocated(grant)) => {
						SsoAllocationOutcome::Allocated(match grant {
							AccountGrant::Allowance(Allowance::StatementStore { key, .. }) => {
								SsoAllocatedResource::StatementStoreAllowance {
									slot_account_key: key.as_secret_bytes().to_vec(),
								}
							},
							AccountGrant::Allowance(Allowance::Bulletin(key)) => {
								SsoAllocatedResource::BulletinAllowance {
									slot_account_key: key.as_secret_bytes().to_vec(),
								}
							},
							AccountGrant::SmartContract => {
								SsoAllocatedResource::SmartContractAllowance
							},
							AccountGrant::ProductStatementStore => {
								SsoAllocatedResource::ProductStatementStoreAllowance
							},
							AccountGrant::AutoSigning(key) => SsoAllocatedResource::AutoSigning {
								product_root_private_key: *key.as_secret_bytes(),
								ring_vrf_domain_entropy: *key.ring_vrf_domain_entropy(),
							},
						})
					},
					Ok(AccountGrantOutcome::Rejected) => {
						failures.push(AuthorityError::Rejected.to_string());
						SsoAllocationOutcome::NotAvailable
					},
					Ok(AccountGrantOutcome::NotAvailable { reason }) => {
						if let Some(reason) = reason {
							warn!(%reason, "resource allocation item failed");
							failures.push(reason);
						}
						SsoAllocationOutcome::NotAvailable
					},
					Err(error) => return Err(error.to_string()),
				});
			}
			Ok(outcomes)
		}
		.await;
		if let Err(reason) = &payload {
			warn!(%reason, "resource allocation request failed");
		}
		allocation_reply(payload, failures)
	}

	/// Build a signed transaction for a product account.
	async fn create_transaction(
		&self,
		cx: &SsoRequestContext,
		request: CreateTransactionRequest,
	) -> CreateTransactionResponse {
		let CreateTransactionPayload::V1(payload) = request.payload;
		let payload = self
			.wallet
			.serve(payload.into_product_payload())
			.map_err(AuthorityError::into_sso_reason)?;
		self.serve_create_transaction(cx, CreateTransactionAuthorityRequest::Product(payload))
			.await
	}

	/// Build a signed transaction for the wallet's identity account.
	async fn create_transaction_with_legacy_account(
		&self,
		cx: &SsoRequestContext,
		request: CreateTransactionWithLegacyAccountRequest,
	) -> CreateTransactionResponse {
		let CreateTransactionLegacyPayload::V1(payload) = request.payload;
		self.wallet
			.require_identity_account(&cx.session, payload.signer)
			.map_err(AuthorityError::into_sso_reason)?;
		self.serve_create_transaction(
			cx,
			CreateTransactionAuthorityRequest::IdentityAccount(payload),
		)
		.await
	}

	/// Sign raw data with a legacy account.
	async fn sign_raw_with_legacy_account(
		&self,
		cx: &SsoRequestContext,
		request: SignRawWithLegacyAccountRequest,
	) -> SignRawWithLegacyAccountResponse {
		self.serve_sign_raw_with_legacy_account(cx, request, true)
			.await
			.map(|response| response.signature)
			.map_err(|error| error.to_string())
	}

	/// Create a ring-VRF proof bound to a context and message.
	async fn create_account_proof(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountCreateProofRequest>,
	) -> CreateAccountProofResponse {
		let caller = self.wallet.serve(request.calling_product_id)?;
		let payload = self.wallet.serve(request.payload)?;
		self.wallet.create_proof(cx.account_invocation(Some(&caller)), payload).await
	}

	/// Submit the user's Honour vote or clear, with its sheet on this device.
	async fn honour(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<HonourOperation>,
	) -> HonourResponse {
		let caller = self.wallet.serve(request.calling_product_id)?;
		let prompt_invocation = cx.account_invocation(Some(&caller));
		let prompt = |review: UserConfirmationReview| -> BoxFuture<'_, Result<(), AuthorityError>> {
			Box::pin(self.review(&prompt_invocation, review))
		};
		self.wallet
			.honour(cx.account_invocation(Some(&caller)), request.payload, &prompt)
			.await
	}

	/// Report the status of the caller's latest Honour vote or clear on a
	/// subject.
	async fn honour_status(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<HonourStatusQuery>,
	) -> HonourStatusResponse {
		let caller = self.wallet.serve(request.calling_product_id)?;
		self.wallet
			.honour_status(cx.account_invocation(Some(&caller)), request.payload)
			.await
	}

	/// Sign an RFC-0023 VRF transcript.
	async fn sign_vrf(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountSignVrfRequest>,
	) -> SignVrfResponse {
		async {
			let caller = self.wallet.serve(request.calling_product_id)?;
			validate_vrf_transcript(&request.payload)
				.map_err(|reason| AuthorityError::Unknown { reason })?;
			let payload = self.wallet.serve(request.payload)?.into_inner();
			let review = UserConfirmationReview::SignVrf(SignVrfReview {
				calling_product_id: ProductId::clone(&caller),
				request: payload.clone(),
			});
			self.confirmed(cx.account_invocation(Some(&caller)), review, |invocation| {
				self.wallet.sign_vrf(invocation, payload)
			})
			.await
		}
		.await
		.map_err(api::HostAccountSignVrfError::from)
	}

	/// Refuse a change of the session's keys: this signing host keeps serving
	/// the keys it paired with.
	async fn rotate_session(
		&self,
		_cx: &SsoRequestContext,
		_request: RotateSessionRequest,
	) -> RotateSessionResponse {
		Err(RotateSessionError::Unsupported)
	}

	/// Consent-free product hard-subtree public key.
	async fn product_subtree(
		&self,
		cx: &SsoRequestContext,
		request: ProductSubtreeRequest,
	) -> ProductSubtreeResponse {
		let product_id = self.wallet.serve(request.product_id).map_err(|err| err.to_string())?;
		self.wallet
			.product_subtree_public_key(cx.account_invocation(None), &product_id)
			.await
			.map_err(|err| err.to_string())?
			.resolve()
			.await
			.map_err(|err| err.to_string())
	}

	/// Sign a calling endpoint's advertisement with the named product's
	/// account, without asking the user.
	async fn media_endpoint_certification(
		&self,
		cx: &SsoRequestContext,
		request: MediaEndpointCertificationRequest,
	) -> MediaEndpointCertificationResponse {
		self.wallet
			.sign_encoded_media_advertisement(
				&cx.session,
				&request.product_id,
				&request.unsigned_advertisement,
			)
			.map_err(|error| match error {
				AuthorityError::Disconnected => MediaEndpointCertificationError::Disconnected,
				AuthorityError::Rejected => MediaEndpointCertificationError::Rejected,
				_ => MediaEndpointCertificationError::Unavailable,
			})
	}

	/// Register a ring-VRF key owned by the calling product.
	async fn register_ring_vrf_key(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountRegisterRingVrfKeyRequest>,
	) -> RegisterRingVrfKeyResponse {
		let caller = self.wallet.serve(request.calling_product_id)?;
		self.wallet
			.register_ring_vrf_key(cx.account_invocation(Some(&caller)), request.payload)
			.await
	}

	/// List registered ring-VRF keys.
	async fn list_ring_vrf_keys(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountListRingVrfKeysRequest>,
	) -> ListRingVrfKeysResponse {
		let caller = self.wallet.serve(request.calling_product_id)?;
		let payload = self.wallet.serve(request.payload)?;
		self.wallet
			.list_ring_vrf_keys(cx.account_invocation(Some(&caller)), payload)
			.await
	}

	/// Sign bytes directly with a registered ring-VRF key.
	async fn ring_vrf_sign(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountRingVrfSignRequest>,
	) -> RingVrfSignResponse {
		let caller = self.wallet.serve(request.calling_product_id)?;
		let payload = self.wallet.serve(request.payload)?;
		self.wallet.ring_vrf_sign(cx.account_invocation(Some(&caller)), payload).await
	}
	/// Sign a canonical unsigned Statement Store payload with a product account.
	async fn statement_store_product_sign(
		&self,
		cx: &SsoRequestContext,
		request: StatementStoreProductSignRequest,
	) -> StatementStoreProductSignResponse {
		let caller = self
			.wallet
			.serve(request.calling_product_id)
			.map_err(|error| error.to_string())?;
		let account = self
			.wallet
			.serve(request.account)
			.map_err(|error| error.to_string())?
			.into_inner();
		if account.dot_ns_identifier != *caller {
			return Err("product account does not belong to the calling product".to_string());
		}
		validate_unsigned_statement_signing_payload(&request.payload)
			.map_err(|error| error.to_string())?;
		let review =
			UserConfirmationReview::StatementStoreProductSign(StatementStoreProductSignReview {
				calling_product_id: Some(ProductId::clone(&caller)),
				account: account.clone(),
				payload: request.payload.clone(),
			});
		self.confirmed(cx.account_invocation(Some(&caller)), review, |invocation| {
			self.wallet
				.sign_statement_store_product_payload(invocation, account, request.payload)
		})
		.await
		.map_err(|error| error.to_string())
	}

	/// Execute the same narrow Chat authority operations as local products.
	async fn product_device_chat(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<SsoProductDeviceChatOperation>,
	) -> ProductDeviceChatResponse {
		use truapi::versioned::account::{
			HostProductDeviceChatError as WireError, HostProductDeviceChatResponse as WireResponse,
		};

		let grant_revision = self.accounts.grant_revision();
		self.wallet
			.require_current_session(&cx.session)
			.map_err(|_| WireError::V1(api::HostProductDeviceChatError::NotConnected))?;
		let operation = match request.payload {
			SsoProductDeviceChatOperation::V3(operation) => operation,
			SsoProductDeviceChatOperation::V2(_) => {
				return Err(WireError::V1(api::HostProductDeviceChatError::InvalidRequest));
			},
		};
		let calling_product_id = self
			.wallet
			.serve(request.calling_product_id)
			.map_err(|_| WireError::V1(api::HostProductDeviceChatError::InvalidRequest))?
			.into_inner();
		// The SSO request carries only the product ID. Chat grants are scoped
		// to the worker execution kind on the signing host.
		let calling_product =
			ProductContext::new_with_execution(calling_product_id.clone(), ExecutableKind::Worker);
		let platform = self.services.platform.as_ref();
		let permissions =
			PermissionsService::new(platform, platform, &calling_product, self.services.stack())
				.with_authority(self.services.permissions.clone());
		let storage_unavailable =
			|_| WireError::V1(api::HostProductDeviceChatError::StorageUnavailable);
		// A session-only grant lives with the signing session, since each SSO
		// request builds its own permissions service.
		let consent = if permissions
			.authorization_status(&PermissionAuthorizationRequest::ChatAuthority)
			.await
			.map_err(storage_unavailable)? ==
			PermissionAuthorizationStatus::NotDetermined &&
			self.accounts.chat_session_granted(&cx.session, &calling_product_id)
		{
			ChatAuthorityConsent::Session
		} else {
			permissions
				.check_or_prompt_chat_authority()
				.await
				.map_err(storage_unavailable)?
		};
		if consent == ChatAuthorityConsent::Refused {
			return Err(WireError::V1(api::HostProductDeviceChatError::AccessNotGranted));
		}
		if chat_requires_preimage_submit(&operation) &&
			permissions
				.check_or_prompt_remote(api::RemotePermissionRequest {
					permission: api::RemotePermission::PreimageSubmit,
				})
				.await
				.map_err(|_| {
					WireError::V1(api::HostProductDeviceChatError::StorageUnavailable)
				})? != PermissionAuthorizationStatus::Authorized
		{
			return Err(WireError::V1(api::HostProductDeviceChatError::AccessNotGranted));
		}
		if !self.accounts.grant_is_current(&cx.session, grant_revision, &calling_product_id) {
			return Err(WireError::V1(api::HostProductDeviceChatError::NotConnected));
		}
		self.accounts
			.product_device_chat(
				&cx.call,
				&cx.session,
				ProductDeviceChatAuthorityRequest {
					calling_product_id,
					operation,
					session_consent: consent == ChatAuthorityConsent::Session,
				},
			)
			.await
			.map(WireResponse::V2)
			.map_err(|error| WireError::V1(error.into()))
	}
}

#[cfg(test)]
mod tests;
