//! Incoming SSO account requests and wallet grant responses.

use std::sync::Arc;

use futures::StreamExt;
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
			CreateTransactionWithLegacyAccountRequest, GetAccountAliasResponse,
			ListRingVrfKeysResponse, PaymentTopUpError, PaymentTopUpRequest, PaymentTopUpResponse,
			MediaEndpointCertificationError, MediaEndpointCertificationRequest,
			MediaEndpointCertificationResponse,
			ProductDeviceChatRequest, ProductDeviceChatResponse, ProductRequest, ProductSubtreeRequest,
			ProductSubtreeResponse, RegisterRingVrfKeyResponse, RemoteMessage, ResourceAllocationRequest,
			ResourceAllocationResponse, RingVrfSignResponse, SignRawWithLegacyAccountRequest,
			SignRawWithLegacyAccountResponse, SignRequest, SignResponse, SignVrfResponse,
			SsoAllocatedResource, SsoAllocationOutcome, SsoProductDeviceChatOperation,
			StatementStoreProductSignRequest, StatementStoreProductSignResponse,
		},
		sso_wire::ResponseOutcome,
	},
	host_logic::{
		product_account::product_public_key_to_address,
		statement_store::validate_unsigned_statement_signing_payload,
	},
	platform::{
		ExecutableKind, PermissionAuthorizationRequest, PermissionAuthorizationStatus, Platform,
		ProductContext, ProductId, ResourceAllocationReview, SignVrfReview,
		StatementStoreProductSignReview, UserConfirmationReview,
	},
	runtime::{
		authority::{
			AccountHolder, AuthorityError, AuthoritySession, CreateTransactionAuthorityRequest,
			PaymentTopUpAuthorityError, ProductDeviceChatAuthorityRequest,
			SignPayloadAuthorityRequest, SignRawAuthorityRequest, WalletTopUpError,
			chat_requires_preimage_submit,
		},
		sso_service::{Dispatch, SsoReply, SsoRequestContext, SsoWithdrawals},
	},
};

/// Incoming requests for one authenticated wallet activation and peer.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Object))]
pub struct SsoAccountHolderService {
	wallet: Arc<WalletAccountHolder>,
	consent: Arc<ProductConsent>,
	platform: Arc<dyn Platform>,
	session: AuthoritySession,
	withdrawals: SsoWithdrawals,
}

impl SsoAccountHolderService {
	/// Bind one peer to the activation that authenticated its transport, confirming
	/// each of its requests through `consent` with prompts on `platform`.
	pub fn new(
		wallet: Arc<WalletAccountHolder>,
		consent: Arc<ProductConsent>,
		platform: Arc<dyn Platform>,
		session: AuthoritySession,
	) -> Self {
		Self { wallet, consent, platform, session, withdrawals: SsoWithdrawals::default() }
	}

	/// Run the wallet's `operation` only once the user confirms the paired host's request.
	async fn confirmed<'a, T, F>(
		&self,
		invocation: AccountInvocation<'a>,
		review: UserConfirmationReview,
		operation: impl FnOnce(AccountInvocation<'a>) -> F,
	) -> Result<T, AuthorityError>
	where
		F: Future<Output = Result<T, AuthorityError>>,
	{
		let product = invocation.caller.product_id();
		if let Some(product) = product {
			self.wallet.require_product_session(invocation.session, product)?;
		}
		self.consent
			.review(invocation.call, invocation.caller.clone(), self.platform.as_ref(), review)
			.await?;
		if let Some(product) = product {
			self.wallet.require_product_session(invocation.session, product)?;
		}
		operation(invocation).await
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
		// Capture product revocations per request, not when the peer paired.
		let Some(session) = self.wallet.current_session().filter(|session| {
			session.validation_id == self.session.validation_id
		}) else {
			return Ok(self.dispatch(None, message).await);
		};
		let cx = SsoRequestContext::new(&message.message_id, session, request.cancel.clone());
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
		match request {
			SignRequest::Payload(request) => {
				// A relayed request carries no caller identity, and this role
				// confirms every one of them anyway.
				let invocation = cx.account_invocation(None);
				let request = SignPayloadAuthorityRequest::Product(*request);
				let review = request.review(&invocation.caller);
				self.confirmed(invocation, review, |invocation| {
					self.wallet.sign_payload(invocation, request)
				})
				.await
			},
			SignRequest::Raw(raw) | SignRequest::RawUnwatermarkedDeprecated(raw) => {
				self.serve_sign_raw(cx, SignRawAuthorityRequest::Product(raw), watermarked)
					.await
			},
			SignRequest::RawWithLegacyAccountUnwatermarkedDeprecated(request) => {
				self.serve_sign_raw_with_legacy_account(cx, request, false).await
			},
		}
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
		self.wallet
			.account_alias(
				cx.account_invocation(Some(&request.calling_product_id)),
				request.payload,
			)
			.await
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
			let invocation = cx.account_invocation(Some(&request.calling_product_id));
			let review = UserConfirmationReview::ResourceAllocation(ResourceAllocationReview {
				calling_product_id: request.calling_product_id.clone(),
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
							AccountGrant::ProductStatementStoreAllowance => {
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
			self.wallet.require_product_session(&cx.session, &request.calling_product_id)
				.map_err(|error| error.to_string())?;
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
		let payload = payload.into_product_payload();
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
		self.wallet
			.create_proof(cx.account_invocation(Some(&request.calling_product_id)), request.payload)
			.await
	}

	/// Sign an RFC-0023 VRF transcript.
	async fn sign_vrf(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountSignVrfRequest>,
	) -> SignVrfResponse {
		let invocation = cx.account_invocation(Some(&request.calling_product_id));
		async {
			validate_vrf_transcript(&request.payload)
				.map_err(|reason| AuthorityError::Unknown { reason })?;
			let review = UserConfirmationReview::SignVrf(SignVrfReview {
				calling_product_id: request.calling_product_id.clone(),
				request: request.payload.clone(),
			});
			self.confirmed(invocation, review, |invocation| {
				self.wallet.sign_vrf(invocation, request.payload)
			})
			.await
		}
		.await
		.map_err(api::HostAccountSignVrfError::from)
	}

	/// Consent-free product hard-subtree public key.
	async fn product_subtree(
		&self,
		cx: &SsoRequestContext,
		request: ProductSubtreeRequest,
	) -> ProductSubtreeResponse {
		self.wallet
			.product_subtree_public_key(cx.account_invocation(None), &request.product_id)
			.await
			.map_err(|err| err.to_string())?
			.resolve()
			.await
			.map_err(|err| err.to_string())
	}

	/// Register a ring-VRF key owned by the calling product.
	async fn register_ring_vrf_key(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountRegisterRingVrfKeyRequest>,
	) -> RegisterRingVrfKeyResponse {
		self.wallet
			.register_ring_vrf_key(
				cx.account_invocation(Some(&request.calling_product_id)),
				request.payload,
			)
			.await
	}

	/// List registered ring-VRF keys.
	async fn list_ring_vrf_keys(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountListRingVrfKeysRequest>,
	) -> ListRingVrfKeysResponse {
		self.wallet
			.list_ring_vrf_keys(
				cx.account_invocation(Some(&request.calling_product_id)),
				request.payload,
			)
			.await
	}

	/// Sign bytes directly with a registered ring-VRF key.
	async fn ring_vrf_sign(
		&self,
		cx: &SsoRequestContext,
		request: ProductRequest<api::HostAccountRingVrfSignRequest>,
	) -> RingVrfSignResponse {
		self.wallet
			.ring_vrf_sign(
				cx.account_invocation(Some(&request.calling_product_id)),
				request.payload,
			)
			.await
	}

	/// Sign only canonical unsigned Statement Store data for the attested product.
	async fn statement_store_product_sign(
		&self,
		cx: &SsoRequestContext,
		request: StatementStoreProductSignRequest,
	) -> StatementStoreProductSignResponse {
		let caller: ProductId = request
			.calling_product_id
			.parse()
			.map_err(|_| "invalid calling product identifier".to_string())?;
		if !caller.matches_network(self.wallet.services().stack().tld()) {
			return Err("calling product is not served by this wallet".to_string());
		}
		let account_product_id: ProductId = request
			.account_product_id
			.parse()
			.map_err(|_| "invalid product account identifier".to_string())?;
		if account_product_id != caller {
			return Err("product account does not belong to the calling product".to_string());
		}
		validate_unsigned_statement_signing_payload(&request.payload)
			.map_err(|error| error.to_string())?;
		let account = api::ProductAccountId {
			dot_ns_identifier: account_product_id,
			derivation_index: request.derivation_index,
		};
		let review =
			UserConfirmationReview::StatementStoreProductSign(StatementStoreProductSignReview {
				calling_product_id: Some(caller.clone()),
				account: account.clone(),
				payload: request.payload.clone(),
			});
		self.confirmed(cx.account_invocation(Some(&caller)), review, |invocation| {
			self.wallet.sign_statement_store_product_payload(invocation, account, request.payload)
		})
		.await
		.map_err(AuthorityError::into_sso_reason)
	}

	/// Certify a host-owned endpoint without exposing a generic signing operation.
	async fn media_endpoint_certification(
		&self,
		cx: &SsoRequestContext,
		request: MediaEndpointCertificationRequest,
	) -> MediaEndpointCertificationResponse {
		self.wallet
			.certify_encoded_media_endpoint(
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

	/// The legacy wire replies after wallet custody has finished, not at acceptance.
	async fn payment_top_up(
		&self,
		cx: &SsoRequestContext,
		request: PaymentTopUpRequest,
	) -> PaymentTopUpResponse {
		let caller: ProductId =
			request.calling_product_id.parse().map_err(|_| PaymentTopUpError::InvalidSource)?;
		if !caller.matches_network(self.wallet.services().stack().tld()) {
			return Err(PaymentTopUpError::InvalidSource);
		}
		let id = blake2b_simd::Params::new()
			.hash_length(32)
			.key(b"legacy-sso-payment-top-up")
			.hash(cx.call.request_id().as_bytes());
		let request = request.into_latest(id.as_bytes().try_into().expect("32-byte hash"));
		self.wallet
			.payment_top_up(cx.account_invocation(Some(&caller)), request)
			.await
			.map_err(legacy_payment_error)
	}

	/// Execute only the narrow Chat authority operations, with consent on this wallet.
	async fn product_device_chat(
		&self,
		cx: &SsoRequestContext,
		request: ProductDeviceChatRequest,
	) -> ProductDeviceChatResponse {
		use api::HostProductDeviceChatError as Error;
		use truapi::versioned::account::{
			HostProductDeviceChatError as WireError, HostProductDeviceChatResponse as WireResponse,
		};
		let SsoProductDeviceChatOperation::V3(operation) = request.payload else {
			return Err(WireError::V1(Error::InvalidRequest));
		};
		let caller: ProductId =
			request.calling_product_id.parse().map_err(|_| WireError::V1(Error::InvalidRequest))?;
		let services = self.wallet.services();
		if !caller.matches_network(services.stack().tld()) {
			return Err(WireError::V1(Error::InvalidRequest));
		}
		let revision = self
			.wallet
			.product_revision(&cx.session, &caller)
			.map_err(|_| WireError::V1(Error::NotConnected))?;
		let product = ProductContext::new_with_execution(caller.clone(), ExecutableKind::Worker);
		let permissions = PermissionsService::new(
			self.platform.as_ref(),
			self.platform.as_ref(),
			&product,
		)
		.with_authority(services.permissions.clone());
		let consent = super::until_cancelled(&cx.call, async {
			if permissions.authorization_status(&PermissionAuthorizationRequest::ChatAuthority).await?
				== PermissionAuthorizationStatus::NotDetermined &&
				self.wallet.chat_session_granted(&cx.session, &caller)
			{
				Ok(ChatAuthorityConsent::Session)
			} else {
				permissions.check_or_prompt_chat_authority().await
			}
		})
		.await
		.map_err(|_| WireError::V1(Error::NotConnected))?
		.map_err(|_| WireError::V1(Error::StorageUnavailable))?;
		if consent == ChatAuthorityConsent::Refused {
			return Err(WireError::V1(Error::AccessNotGranted));
		}
		if chat_requires_preimage_submit(&operation) {
			let status = super::until_cancelled(
				&cx.call,
				permissions.check_or_prompt_remote(api::RemotePermissionRequest {
					permission: api::RemotePermission::PreimageSubmit,
				}),
			)
			.await
			.map_err(|_| WireError::V1(Error::NotConnected))?
			.map_err(|_| WireError::V1(Error::StorageUnavailable))?;
			if status != PermissionAuthorizationStatus::Authorized {
				return Err(WireError::V1(Error::AccessNotGranted));
			}
		}
		self.wallet
			.execute_chat_at_revision(
				cx.account_invocation(Some(&caller)),
				ProductDeviceChatAuthorityRequest {
					calling_product_id: caller.clone(),
					operation,
					session_consent: consent == ChatAuthorityConsent::Session,
				},
				revision,
			)
			.await
			.map(WireResponse::V2)
			.map_err(|error| WireError::V1(error.into()))
	}
}

fn legacy_payment_error(error: PaymentTopUpAuthorityError) -> PaymentTopUpError {
	match error {
		PaymentTopUpAuthorityError::Domain(WalletTopUpError::InsufficientFunds) => {
			PaymentTopUpError::InsufficientFunds
		},
		PaymentTopUpAuthorityError::Domain(WalletTopUpError::InvalidSource) => {
			PaymentTopUpError::InvalidSource
		},
		PaymentTopUpAuthorityError::Domain(WalletTopUpError::PartialPayment { credited }) => {
			PaymentTopUpError::PartialPayment { credited }
		},
		PaymentTopUpAuthorityError::Authority(AuthorityError::Disconnected) => {
			PaymentTopUpError::Unknown { reason: "Wallet session is not active".to_string() }
		},
		PaymentTopUpAuthorityError::Authority(AuthorityError::Cancelled(_)) => {
			PaymentTopUpError::Unknown { reason: "Payment top-up cancelled".to_string() }
		},
		// Backend failures may carry caller-supplied source keys.
		_ => PaymentTopUpError::Unknown { reason: "Payment top-up unavailable".to_string() },
	}
}

#[cfg(test)]
mod tests;
