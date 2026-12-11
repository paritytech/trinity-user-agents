//! Canonical account operations translated to the existing paired SSO protocol.

mod subtree_requests;

use super::{
	HostSession,
	allowances::AllowanceResource,
	authority::{
		AccountGrant, AccountGrantOutcome, AccountHolder, AccountInvocation, Allowance,
		AuthorityError, AuthoritySession, AutoSigningKey, BulletinAllowanceKey,
		CreateTransactionAuthorityRequest, GrantKeeping, ReviewPrompt, SignPayloadAuthorityRequest,
		SignRawAuthorityRequest, StatementStoreAllowanceKey, SubtreeResolution, TargetReview,
		honour_caller, require_current_session,
	},
	renewal_list_copies::RenewalListCopies,
	ring_vrf_registry::{RingVrfRegistryStore, apply_ring_vrf_disclosure, validate_owner_listing},
	served::Served,
	sso_remote::{SsoRemoteResponseError, SsoSessionKey},
	sso_request_service::SsoRequestService,
};
use crate::{
	Spawner,
	host_internal::{
		sso_messages::{
			AutoRenewChange, CreateTransactionLegacyPayload, CreateTransactionPayload,
			CreateTransactionRequest, CreateTransactionWithLegacyAccountRequest, HonourError,
			HonourOperation, HonourStatusQuery, HonourStatusResponse, OnExistingAllowancePolicy,
			ProductRequest, ProductSubtreeRequest, ResourceAllocationRequest, RingVrfError,
			SignRawWithLegacyAccountRequest, SignRequest, SsoAllocatableResource,
			SsoAllocatedResource, SsoAllocationOutcome, SsoProductTxPayload,
		},
		sso_wire::SsoRequest,
	},
	host_logic::{
		entropy::derive_product_entropy_from_source,
		session::{SessionInfo, SessionState},
	},
	platform::ProductId,
};
use futures::{
	FutureExt, StreamExt,
	stream::{self, BoxStream},
};
use std::{
	collections::HashMap,
	sync::{Arc, Mutex},
};
use subtree_requests::{InFlightProductSubtree, ProductSubtreeCaller};
use truapi::{CallContext, CancellationToken, latest};

/// Account-holder requests over one runtime's selected SSO channel.
pub struct RemoteAccountHolder {
	service: Arc<SsoRequestService>,
	registry: Arc<RingVrfRegistryStore>,
	renewal_lists: Arc<RenewalListCopies>,
	spawner: Spawner,
	/// `ProductSubtreeRequest`s in flight, which concurrent callers join.
	product_subtree_requests:
		Mutex<HashMap<(SsoSessionKey, ProductId), Arc<InFlightProductSubtree>>>,
	/// Locked by an Honour vote or clear until the phone answers, and by each
	/// status read. The channel carries only the newest request, and only that
	/// one can send its `Cancel`, so a status read sent during a vote would
	/// stop a cancelled vote from closing its sheet on the phone.
	honour_request_lock: futures::lock::Mutex<()>,
}

impl RemoteAccountHolder {
	/// Keep grants across sessions for this pairing.
	pub const GRANT_KEEPING: GrantKeeping = GrantKeeping::Paired;

	/// Use the runtime's existing session and outbound transport, and keep
	/// `registry` as this host's copy of the phone's ring-VRF registrations
	/// and `renewal_lists` as its copies of the phone's renewal lists.
	pub fn new(
		service: Arc<SsoRequestService>,
		registry: Arc<RingVrfRegistryStore>,
		renewal_lists: Arc<RenewalListCopies>,
		spawner: Spawner,
	) -> Self {
		Self {
			service,
			registry,
			renewal_lists,
			spawner,
			product_subtree_requests: Mutex::new(HashMap::new()),
			honour_request_lock: futures::lock::Mutex::new(()),
		}
	}

	/// Read `product_id`'s renewal list from the phone in the background and
	/// replace this host's copy with it. One read runs per list. Its request
	/// is named after the call `cx` that started it.
	fn refresh_renewal_list(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product_id: ProductId,
	) {
		let Some(refresh) = self.renewal_lists.begin_refresh(session.public_key, &product_id)
		else {
			return;
		};
		let service = Arc::downgrade(&self.service);
		let session = session.clone();
		let cx = CallContext::with_request_id(format!("renewal-list-refresh:{}", cx.request_id()));
		self.spawner.spawn(async move {
			let Some(service) = service.upgrade() else {
				return;
			};
			let request = ProductRequest { calling_product_id: product_id, payload: () };
			let answer = forward(&service, &cx, &session, request)
				.await
				.and_then(|answer| answer.map_err(remote_authority_error));
			match answer {
				Ok(items) => {
					if let Err(error) = refresh.store(items).await {
						tracing::warn!(reason = %error.reason, "renewal list copy was not stored");
					}
				},
				Err(error) => tracing::debug!(%error, "renewal list refresh was not answered"),
			}
		});
	}

	/// Join the `ProductSubtreeRequest` in flight for `product_id` in `session`,
	/// or start one.
	///
	/// Concurrent callers share one request and each takes its answer. A
	/// settled request is never joined, so a failure is not remembered.
	fn join_product_subtree_request(
		&self,
		cx: &CallContext,
		session: SessionInfo,
		sso_session: SsoSessionKey,
		product_id: &ProductId,
	) -> ProductSubtreeCaller {
		let request_key = (sso_session, product_id.clone());
		let mut requests = self
			.product_subtree_requests
			.lock()
			.expect("product subtree request mutex poisoned");
		if let Some(caller) = requests.get(&request_key).and_then(InFlightProductSubtree::join) {
			return caller;
		}
		let service = self.service.clone();
		// Others may join, so this caller's cancel must not reach the request.
		let cancel = CancellationToken::default();
		let request_cx = CallContext::with_parts(cx.request_id().to_string(), cancel.clone());
		let request = ProductSubtreeRequest { product_id: product_id.clone() };
		let fetch = async move {
			service
				.call(&request_cx, &session, request)
				.await?
				.map_err(remote_authority_error)
		}
		.boxed();
		let (in_flight, caller) = InFlightProductSubtree::start(fetch, cancel);
		requests.retain(|_, in_flight| in_flight.has_callers());
		requests.insert(request_key, in_flight);
		caller
	}

	async fn remember_registration(
		&self,
		invocation: &AccountInvocation<'_>,
		request: latest::HostAccountRegisterRingVrfKeyRequest,
		public_key: [u8; 32],
	) -> Result<(), RingVrfError> {
		let owner = invocation.caller.product_id().ok_or(RingVrfError::NotAllowlisted)?;
		let handle = latest::ProductAccountId {
			dot_ns_identifier: owner.clone(),
			derivation_index: request.index,
		};
		let mut update = self.registry.prepare_update(invocation.session.public_key).await?;
		self.require_current_session(invocation.session)?;
		update.register(handle, request.ring, public_key)?;
		update.persist().await
	}

	/// Register on the phone in the background; the host already answered from its kept key.
	fn forward_registration(
		&self,
		invocation: &AccountInvocation<'_>,
		request: latest::HostAccountRegisterRingVrfKeyRequest,
	) -> Result<(), RingVrfError> {
		let calling_product_id =
			invocation.caller.product_id().ok_or(RingVrfError::NotAllowlisted)?.clone();
		let service = Arc::downgrade(&self.service);
		let session = invocation.session.clone();
		self.spawner.spawn(async move {
			let Some(service) = service.upgrade() else {
				return;
			};
			let cx = super::remote_authority_context(&CallContext::with_request_id(format!(
				"ring-vrf-registration-mirror:{}",
				super::sso_remote::sso_message_id()
			)));
			let request = ProductRequest { calling_product_id, payload: request };
			let result = forward(&service, &cx, &session, request)
				.await
				.map_err(RingVrfError::from).flatten();
			if let Err(error) = result {
				tracing::warn!(?error, "ring-VRF registration mirror failed");
			}
		});
		Ok(())
	}

	async fn call_product<R: Send, T>(
		&self,
		invocation: &AccountInvocation<'_>,
		payload: R,
	) -> Result<T, RingVrfError>
	where
		ProductRequest<R>: SsoRequest<Response = Result<T, RingVrfError>>,
	{
		self.call(
			invocation,
			ProductRequest {
				calling_product_id: invocation
					.caller
					.product_id()
					.ok_or(RingVrfError::NotAllowlisted)?
					.clone(),
				payload,
			},
		)
		.await?
	}

	async fn call<R: SsoRequest>(
		&self,
		invocation: &AccountInvocation<'_>,
		request: R,
	) -> Result<R::Response, AuthorityError> {
		let cx = super::remote_authority_context(invocation.call);
		forward(&self.service, &cx, invocation.session, request).await
	}
}

/// Send `request` over `service`'s channel while `session` stays selected,
/// until `cx` is cancelled or its timeout passes.
async fn forward<R: SsoRequest>(
	service: &SsoRequestService,
	cx: &CallContext,
	session: &AuthoritySession,
	request: R,
) -> Result<R::Response, AuthorityError> {
	let session = require_current_session(&service.session_state(), session)?;
	super::remote_authority_call(cx, async { Ok(service.call(cx, &session, request).await?) })
		.await
}

#[async_trait::async_trait]
impl AccountHolder for RemoteAccountHolder {
	fn current_session(&self) -> Option<AuthoritySession> {
		self.service.current_session()
	}

	fn session_state(&self) -> Arc<SessionState> {
		self.service.session_state()
	}

	fn require_current_session(
		&self,
		session: &AuthoritySession,
	) -> Result<SessionInfo, AuthorityError> {
		require_current_session(&self.service.session_state(), session)
	}

	async fn device_encryption_secret(&self) -> Result<Option<[u8; 32]>, AuthorityError> {
		Ok(self.service.device_encryption_secret())
	}

	async fn product_subtree_public_key<'a>(
		&'a self,
		invocation: AccountInvocation<'a>,
		product_id: &'a ProductId,
	) -> Result<SubtreeResolution<'a>, AuthorityError> {
		let session = require_current_session(&self.service.session_state(), invocation.session)?;
		let sso_session =
			SsoSessionKey::from_session(session.sso.as_ref().ok_or(AuthorityError::Disconnected)?);
		Ok(SubtreeResolution::Ask(Box::pin(async move {
			self.join_product_subtree_request(invocation.call, session, sso_session, product_id)
				.answer(invocation.call)
				.await
		})))
	}

	async fn sign_vrf(
		&self,
		invocation: AccountInvocation<'_>,
		request: latest::HostAccountSignVrfRequest,
	) -> Result<latest::VrfSignature, AuthorityError> {
		self.call(
			&invocation,
			ProductRequest {
				calling_product_id: invocation
					.caller
					.product_id()
					.ok_or(AuthorityError::Rejected)?
					.clone(),
				payload: request,
			},
		)
		.await?
		.map_err(|error| match error {
			latest::HostAccountSignVrfError::NotConnected => AuthorityError::Disconnected,
			latest::HostAccountSignVrfError::Rejected => AuthorityError::Rejected,
			latest::HostAccountSignVrfError::Unknown { reason } => {
				AuthorityError::Unknown { reason }
			},
		})
	}

	async fn sign_payload(
		&self,
		invocation: AccountInvocation<'_>,
		request: SignPayloadAuthorityRequest,
	) -> Result<latest::HostSignPayloadResponse, AuthorityError> {
		let request = match request {
			SignPayloadAuthorityRequest::Product(request) => request.into_inner(),
			SignPayloadAuthorityRequest::LegacyAccount { product_account, request } => {
				latest::HostSignPayloadRequest {
					account: product_account.into_inner(),
					payload: request.payload,
				}
			},
		};
		self.call(&invocation, SignRequest::Payload(Box::new(request)))
			.await?
			.map_err(remote_authority_error)
	}

	async fn sign_raw(
		&self,
		invocation: AccountInvocation<'_>,
		request: SignRawAuthorityRequest,
		watermarked: bool,
	) -> Result<latest::HostSignPayloadResponse, AuthorityError> {
		let request = match request {
			SignRawAuthorityRequest::Product(request) => request.into_inner(),
			SignRawAuthorityRequest::LegacyAccount { product_account, request } => {
				latest::HostSignRawRequest {
					account: product_account.into_inner(),
					payload: request.payload,
				}
			},
			SignRawAuthorityRequest::IdentityAccount { account, request } => {
				let request = SignRawWithLegacyAccountRequest { account, data: request.payload };
				if !watermarked {
					return self
						.call(
							&invocation,
							SignRequest::RawWithLegacyAccountUnwatermarkedDeprecated(request),
						)
						.await?
						.map_err(remote_authority_error);
				}
				let signature =
					self.call(&invocation, request).await?.map_err(remote_authority_error)?;
				return Ok(latest::HostSignPayloadResponse { signature, signed_transaction: None });
			},
		};
		self.call(
			&invocation,
			if watermarked {
				SignRequest::Raw(request)
			} else {
				SignRequest::RawUnwatermarkedDeprecated(request)
			},
		)
		.await?
		.map_err(remote_authority_error)
	}

	async fn create_transaction(
		&self,
		invocation: AccountInvocation<'_>,
		request: CreateTransactionAuthorityRequest,
	) -> Result<latest::HostCreateTransactionResponse, AuthorityError> {
		let signed = match request {
			CreateTransactionAuthorityRequest::Product(payload) => {
				self.call(
					&invocation,
					CreateTransactionRequest {
						payload: CreateTransactionPayload::V1(SsoProductTxPayload::from_product_payload(
							payload.into_inner(),
						)),
					},
				)
				.await
			},
			CreateTransactionAuthorityRequest::LegacyAccount { product_account, request } => {
				self.call(
					&invocation,
					CreateTransactionRequest {
						payload: CreateTransactionPayload::V1(SsoProductTxPayload {
							signer: product_account.into_inner(),
							genesis_hash: request.genesis_hash,
							call_data: request.call_data,
							extensions: request.extensions,
							tx_ext_version: request.tx_ext_version,
						}),
					},
				)
				.await
			},
			CreateTransactionAuthorityRequest::IdentityAccount(payload) => {
				self.call(
					&invocation,
					CreateTransactionWithLegacyAccountRequest {
						payload: CreateTransactionLegacyPayload::V1(payload),
					},
				)
				.await
			},
		};
		signed?
			.map(|transaction| latest::HostCreateTransactionResponse { transaction })
			.map_err(remote_authority_error)
	}

	async fn account_alias(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<latest::HostAccountGetAliasRequest>,
	) -> Result<latest::HostAccountGetAliasResponse, RingVrfError> {
		self.call_product(&invocation, request.into_inner()).await
	}

	async fn create_proof(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<latest::HostAccountCreateProofRequest>,
	) -> Result<latest::HostAccountCreateProofResponse, RingVrfError> {
		self.call_product(&invocation, request.into_inner()).await
	}

	async fn register_ring_vrf_key(
		&self,
		invocation: AccountInvocation<'_>,
		request: latest::HostAccountRegisterRingVrfKeyRequest,
	) -> Result<latest::HostAccountRegisterRingVrfKeyResponse, RingVrfError> {
		let public_key = self.call_product(&invocation, request.clone()).await?;
		self.remember_registration(&invocation, request, public_key).await?;
		Ok(public_key)
	}

	async fn record_ring_vrf_key(
		&self,
		invocation: AccountInvocation<'_>,
		request: latest::HostAccountRegisterRingVrfKeyRequest,
		public_key: [u8; 32],
	) -> Result<(), RingVrfError> {
		self.remember_registration(&invocation, request.clone(), public_key).await?;
		self.forward_registration(&invocation, request)
	}

	async fn list_ring_vrf_keys(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<latest::HostAccountListRingVrfKeysRequest>,
	) -> Result<latest::HostAccountListRingVrfKeysResponse, RingVrfError> {
		let mut request = request.into_inner();
		let owner = request.owner.clone();
		let disclosure = request.disclosure;
		if invocation.caller.product_id() == Some(&owner) {
			request.disclosure = latest::RingVrfKeyDisclosure::PublicKey;
		}
		let mut entries: Vec<latest::RegisteredRingVrfKey> =
			self.call_product(&invocation, request).await?;
		validate_owner_listing(&owner, &entries)?;
		if entries.iter().all(|entry| entry.public_key.is_some()) {
			let mut update = self.registry.prepare_update(invocation.session.public_key).await?;
			self.require_current_session(invocation.session)?;
			entries = update.reconcile_owner(&owner, entries)?;
			update.persist().await?;
		}
		self.require_current_session(invocation.session)?;
		apply_ring_vrf_disclosure(&mut entries, disclosure);
		Ok(entries)
	}

	async fn ring_vrf_sign(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<latest::HostAccountRingVrfSignRequest>,
	) -> Result<latest::HostAccountRingVrfSignResponse, RingVrfError> {
		self.call_product(&invocation, request.into_inner()).await
	}

	async fn honour(
		&self,
		invocation: AccountInvocation<'_>,
		operation: HonourOperation,
		_prompt: &ReviewPrompt<'_>,
	) -> Result<(), HonourError> {
		let calling_product_id = honour_caller(&invocation)?;
		let _lock = self.honour_request_lock.lock().await;
		let request = ProductRequest { calling_product_id, payload: operation };
		forward(&self.service, invocation.call, invocation.session, request).await?
	}

	async fn honour_status(
		&self,
		invocation: AccountInvocation<'_>,
		query: HonourStatusQuery,
	) -> HonourStatusResponse {
		let calling_product_id = honour_caller(&invocation)?;
		let _lock = self.honour_request_lock.lock().await;
		self.call(&invocation, ProductRequest { calling_product_id, payload: query })
			.await?
	}

	async fn sign_statement_store_product_payload(
		&self,
		invocation: AccountInvocation<'_>,
		_account: latest::ProductAccountId,
		_payload: Vec<u8>,
	) -> Result<[u8; 64], AuthorityError> {
		self.require_current_session(invocation.session)?;
		Err(AuthorityError::Unavailable { reason: "pairing host: exact statement proof signing needs an AutoSigning capability; the current SSO raw-signing protocol cannot carry it".to_string() })
	}

	fn derive_entropy(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		context: &[u8],
	) -> Result<[u8; 32], AuthorityError> {
		let session = require_current_session(&self.service.session_state(), session)?;
		if session.sso.is_none() {
			return Err(AuthorityError::Disconnected);
		}
		let source = session.root_entropy_source.ok_or_else(|| AuthorityError::Unavailable {
			reason: "Session secret missing".to_string(),
		})?;
		derive_product_entropy_from_source(&source, product_id, context)
			.map_err(|error| AuthorityError::Unknown { reason: error.to_string() })
	}

	fn contact_handle_key(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<crate::runtime::contacts::ContactHandleKey, AuthorityError> {
		let session = require_current_session(&self.service.session_state(), session)?;
		let source = session.root_entropy_source.ok_or_else(|| AuthorityError::Unavailable {
			reason: "Session secret missing".to_string(),
		})?;
		Ok(crate::runtime::contacts::ContactHandleKey::from_root_entropy_source(
			&source, product_id,
		))
	}

	async fn allocate_grants<'a>(
		&'a self,
		invocation: AccountInvocation<'a>,
		request: latest::HostRequestResourceAllocationRequest,
		policy: OnExistingAllowancePolicy,
	) -> Result<BoxStream<'a, Result<AccountGrantOutcome, AuthorityError>>, AuthorityError> {
		let session = require_current_session(&self.service.session_state(), invocation.session)?;
		let request = ResourceAllocationRequest {
			calling_product_id: invocation
				.caller
				.product_id()
				.ok_or(AuthorityError::Rejected)?
				.clone(),
			resources: request.resources.into_iter().map(SsoAllocatableResource::from).collect(),
			on_existing: policy,
		};
		let outcomes = self
			.service
			.call(invocation.call, &session, request)
			.await?
			.map_err(remote_authority_error)?;
		Ok(stream::iter(outcomes.into_iter().map(|outcome| match outcome {
			SsoAllocationOutcome::Allocated(resource) => {
				decode_grant(resource).map(AccountGrantOutcome::Allocated)
			},
			SsoAllocationOutcome::Rejected => Ok(AccountGrantOutcome::Rejected),
			SsoAllocationOutcome::NotAvailable => {
				Ok(AccountGrantOutcome::NotAvailable { reason: None })
			},
		}))
		.boxed())
	}

	async fn ensure_allowance(
		&self,
		invocation: AccountInvocation<'_>,
		resource: AllowanceResource,
		policy: OnExistingAllowancePolicy,
	) -> Result<AccountGrant, AuthorityError> {
		let expected = resource;
		let (resource, name) = match resource {
			AllowanceResource::StatementStore => {
				(SsoAllocatableResource::StatementStoreAllowance, "statement-store allowance")
			},
			AllowanceResource::Bulletin => {
				(SsoAllocatableResource::BulletinAllowance, "bulletin allowance")
			},
		};
		let outcomes = self
			.call(
				&invocation,
				ResourceAllocationRequest {
					calling_product_id: invocation
						.caller
						.product_id()
						.ok_or(AuthorityError::Rejected)?
						.clone(),
					resources: vec![resource],
					on_existing: policy,
				},
			)
			.await?
			.map_err(remote_authority_error)?;
		match outcomes.into_iter().next() {
			Some(SsoAllocationOutcome::Allocated(resource)) => {
				if !matches!(
					(expected, &resource),
					(
						AllowanceResource::StatementStore,
						SsoAllocatedResource::StatementStoreAllowance { .. }
					) | (
						AllowanceResource::Bulletin,
						SsoAllocatedResource::BulletinAllowance { .. }
					)
				) {
					return Err(unexpected_resource(name, &resource));
				}
				decode_grant(resource)
			},
			Some(SsoAllocationOutcome::Rejected) => Err(AuthorityError::Rejected),
			Some(SsoAllocationOutcome::NotAvailable) => {
				Err(AuthorityError::Unavailable { reason: format!("{name} is not available") })
			},
			None => Err(AuthorityError::Unknown { reason: format!("Empty {name} response") }),
		}
	}

	async fn bulletin_allowance_account(
		&self,
		_invocation: AccountInvocation<'_>,
	) -> Result<Option<[u8; 32]>, AuthorityError> {
		Ok(None)
	}

	/// The paired Account Holder reviews a target with the user when the
	/// allocation request reaches it.
	async fn bulletin_target_review(
		&self,
		_invocation: AccountInvocation<'_>,
		_target: &latest::BulletinAmount,
	) -> Result<TargetReview, AuthorityError> {
		Ok(TargetReview::Approved)
	}

	async fn set_auto_renew(
		&self,
		invocation: AccountInvocation<'_>,
		change: AutoRenewChange,
	) -> Result<(), latest::RemotePreimageSetAutoRenewError> {
		let product_id = invocation.caller.product_id().ok_or(AuthorityError::Rejected)?.clone();
		let request =
			ProductRequest { calling_product_id: product_id.clone(), payload: change.clone() };
		self.call(&invocation, request).await??;
		let root_public_key = invocation.session.public_key;
		if let Err(error) = self.renewal_lists.apply(root_public_key, &product_id, &change).await {
			tracing::warn!(%product_id, reason = %error.reason, "renewal list copy was not updated");
		}
		Ok(())
	}

	/// Answers from this host's copy of the list when it has one, and reads
	/// the list from the phone again for the next call. Without a copy the
	/// phone answers.
	async fn renewal_list(
		&self,
		invocation: AccountInvocation<'_>,
	) -> Result<Vec<latest::AutoRenewItem>, AuthorityError> {
		let product_id = invocation.caller.product_id().ok_or(AuthorityError::Rejected)?.clone();
		let root_public_key = invocation.session.public_key;
		let copy =
			self.renewal_lists
				.list(root_public_key, &product_id)
				.await
				.unwrap_or_else(|error| {
					tracing::warn!(%product_id, reason = %error.reason, "renewal list copy was not read");
					None
				});
		if let Some(items) = copy {
			self.refresh_renewal_list(invocation.call, invocation.session, product_id);
			return Ok(items);
		}
		let read = self.renewal_lists.begin_read(root_public_key, &product_id);
		let request = ProductRequest { calling_product_id: product_id.clone(), payload: () };
		let items = self.call(&invocation, request).await?.map_err(remote_authority_error)?;
		if let Err(error) = self.renewal_lists.store(&read, items.clone()).await {
			tracing::warn!(%product_id, reason = %error.reason, "renewal list copy was not stored");
		}
		Ok(items)
	}
}

fn decode_grant(resource: SsoAllocatedResource) -> Result<AccountGrant, AuthorityError> {
	Ok(match resource {
		SsoAllocatedResource::StatementStoreAllowance { slot_account_key } => {
			AccountGrant::Allowance(Allowance::StatementStore {
				key: StatementStoreAllowanceKey::from_secret_bytes(slot_account_key)?,
				period: None,
			})
		},
		SsoAllocatedResource::BulletinAllowance { slot_account_key } |
		SsoAllocatedResource::BulletinAllowanceTarget { slot_account_key } => AccountGrant::Allowance(
			Allowance::Bulletin(BulletinAllowanceKey::from_secret_bytes(slot_account_key)?),
		),
		SsoAllocatedResource::SmartContractAllowance => AccountGrant::SmartContract,
		SsoAllocatedResource::AutoSigning { product_root_private_key, ring_vrf_domain_entropy } => {
			AccountGrant::AutoSigning(AutoSigningKey::from_parts(
				product_root_private_key,
				ring_vrf_domain_entropy,
			))
		},
	})
}

fn remote_authority_error(reason: String) -> AuthorityError {
	SsoRemoteResponseError::from(reason).into()
}

/// Reason for an allocation that came back as a different resource kind; names
/// only the kind so no key material reaches logs.
fn unexpected_resource(label: &str, resource: &SsoAllocatedResource) -> AuthorityError {
	AuthorityError::Unknown {
		reason: format!("Unexpected {label} response resource: {}", <&str>::from(resource)),
	}
}

#[cfg(test)]
mod tests;
