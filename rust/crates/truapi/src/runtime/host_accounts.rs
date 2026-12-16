//! Product account policy and retained grants, independent of account-holder transport.

mod media;

pub use media::MediaAccounts;

use super::{
	ProductConnection,
	allowances::{AllowanceResource, current_unix_secs},
	authority::{
		AccountCaller, AccountGrant, AccountGrantOutcome, AccountHolder, AccountInvocation,
		Allowance, AuthorityError, AuthoritySession, AutoSigningKey, BulletinAllowanceKey,
		CreateTransactionAuthorityRequest, PaymentTopUpAuthorityError,
		ProductDeviceChatAuthorityError, ProductDeviceChatAuthorityRequest,
		SignPayloadAuthorityRequest, SignRawAuthorityRequest, StatementStoreAllowanceKey,
		SubtreeResolution, WalletServices,
	},
	host_grants::{HostGrantGuard, HostGrantStore},
	product_consent::ProductConsent,
	product_manifest::product_brand,
	review_content::{ProductCallDescription, content_review},
	ring_vrf_registry::{RingVrfRegistryStore, apply_ring_vrf_disclosure},
	served::Served,
	services::RuntimeServices,
	signing_host::ring_vrf::{MemberCandidate, RingResolver, context_bytes, create_proof},
	statement_allowance, vrf,
};
use crate::{
	host_internal::{
		extrinsic::{Sr25519Signer, build_signed_transaction, local_transaction_metadata},
		sso_messages::{
			HonourError, HonourOperation, HonourStatusQuery, HonourStatusResponse,
			OnExistingAllowancePolicy, RingVrfError,
		},
		transaction::sign_extrinsic_payload,
	},
	host_logic::{
		product_account::{
			SR25519_SIGNING_CONTEXT, derivation_index_bytes,
			derive_product_keypair_from_subtree_secret, derive_product_public_key,
			derive_ring_vrf_entropy_from_domain,
		},
		raw_signing::raw_payload_bytes,
		session::SessionInfo,
	},
	platform::{
		ConfirmationOrigin, ConfirmationRequester, CrossProductSignatureKind,
		PermissionAuthorizationStatus, ProductContext, ProductId, ProductSubtreeReview,
		ResourceAllocationReview, SignVrfReview, StatementStoreProductSignReview,
		UserConfirmationReview,
	},
};
use core::time::Duration;
use futures::{FutureExt, StreamExt, channel::oneshot, future::BoxFuture, pin_mut};
use std::sync::Arc;
use truapi::{CallContext, CancellationReason, CancellationToken, latest as api};
use zeroize::Zeroizing;

/// Receives, retains and uses product grants from one selected account holder.
///
/// A host role builds one and shares it with every product connection. Each
/// product call is bound to the calling product and to the session it started
/// under, and a signing, transaction, VRF or allocation request is confirmed
/// with the user before the account holder acts on it. Accounts, keys and
/// contexts a request names arrive [`Served`], so nothing is resolved for a
/// product the stack does not serve. Kept grants are read
/// under a revision that a product reset, a lock or a session change advances;
/// grant work that began before the change fails `Disconnected`. A kept
/// signing key is fenced on its own product instead, so resetting one product
/// does not fail another product's signature.
///
/// Signing, transaction, VRF, ring-VRF, subtree and allocation calls bound
/// their account-holder exchange by the call's deadline, or the default one,
/// and a confirmation waits only on the call being withdrawn. The allowance
/// key calls run under the `cx` they are given, which their caller bounds.
pub struct HostAccounts<H: AccountHolder> {
	services: Arc<RuntimeServices>,
	holder: Arc<H>,
	grants: Arc<HostGrantStore>,
	ring_resolver: Arc<dyn RingResolver>,
	ring_vrf_registry: Arc<RingVrfRegistryStore>,
	consent: Arc<ProductConsent>,
	/// The role's wallet operations, installed once after the role is built.
	/// Weak, because the role owns these accounts.
	wallet_services: std::sync::OnceLock<std::sync::Weak<dyn WalletServices>>,
	#[cfg(feature = "test-host")]
	resource_controls: Arc<super::test_resource_controls::TestResourceControls>,
}

impl<H: AccountHolder> HostAccounts<H> {
	/// Compose one host's policy with its account holder and grant store.
	///
	/// `grants` keeps grants for the session and retention policy of `holder`.
	/// Kept keys read their rings through `ring_resolver`. A holder that reads
	/// rings itself, as the wallet does, should read them through the same one.
	pub fn new(
		services: Arc<RuntimeServices>,
		holder: Arc<H>,
		grants: Arc<HostGrantStore>,
		ring_resolver: Arc<dyn RingResolver>,
		ring_vrf_registry: Arc<RingVrfRegistryStore>,
		consent: Arc<ProductConsent>,
		#[cfg(feature = "test-host")] resource_controls: Arc<
			super::test_resource_controls::TestResourceControls,
		>,
	) -> Self {
		Self {
			grants,
			services,
			holder,
			ring_resolver,
			ring_vrf_registry,
			consent,
			wallet_services: std::sync::OnceLock::new(),
			#[cfg(feature = "test-host")]
			resource_controls,
		}
	}

	/// Install the role's wallet operations. Set-once; returns whether this
	/// call installed them.
	pub fn install_wallet_services(&self, services: std::sync::Weak<dyn WalletServices>) -> bool {
		self.wallet_services.set(services).is_ok()
	}

	fn wallet_services(&self) -> Option<Arc<dyn WalletServices>> {
		self.wallet_services.get().and_then(std::sync::Weak::upgrade)
	}

	/// The store of this host's kept grants.
	pub(crate) fn grants(&self) -> &Arc<HostGrantStore> {
		&self.grants
	}

	/// The revision kept grants are read under. Work that began under an
	/// older revision fails once a product reset, lock or session change
	/// advanced it.
	pub fn grant_revision(&self) -> u64 {
		self.grants.lifecycle().revision()
	}

	/// Whether asynchronous work still belongs to the selected wallet session.
	pub fn session_is_current(&self, session: &AuthoritySession) -> bool {
		self.holder.require_current_session(session).is_ok()
	}

	/// Whether `product_id`'s pending operation survived wallet and product
	/// resets since `revision` was read.
	pub fn grant_is_current(
		&self,
		session: &AuthoritySession,
		revision: u64,
		product_id: &ProductId,
	) -> bool {
		self.hold_session(session).is_ok_and(|(lifecycle, _)| {
			lifecycle.require_product_revision(revision, product_id).is_ok()
		})
	}

	/// See [`WalletServices::chat_session_granted`].
	pub fn chat_session_granted(&self, session: &AuthoritySession, product_id: &ProductId) -> bool {
		self.wallet_services()
			.is_some_and(|services| services.chat_session_granted(session, product_id))
	}

	/// See [`WalletServices::refresh_session_identity`].
	pub async fn refresh_session_identity(&self) -> Result<Option<AuthoritySession>, String> {
		match self.wallet_services() {
			Some(services) => services.refresh_session_identity().await,
			None => Ok(self.current_session()),
		}
	}

	/// See [`WalletServices::statement_allowance_withdrawn`].
	pub async fn statement_allowance_withdrawn(
		&self,
		product_id: &ProductId,
		derivation_index: Option<&api::DerivationIndex>,
	) -> Result<(), AuthorityError> {
		match self.wallet_services() {
			Some(services) => {
				services.statement_allowance_withdrawn(product_id, derivation_index).await
			},
			None => Ok(()),
		}
	}

	/// See [`WalletServices::product_device_chat`].
	pub async fn product_device_chat(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		request: ProductDeviceChatAuthorityRequest,
	) -> Result<api::HostProductDeviceChatResponse, ProductDeviceChatAuthorityError> {
		let services =
			self.wallet_services().ok_or(ProductDeviceChatAuthorityError::Disconnected)?;
		services.product_device_chat(cx, session, request).await
	}

	/// See [`WalletServices::payment_top_up`].
	pub async fn payment_top_up(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		request: crate::host_internal::sso_messages::PaymentTopUpRequest,
	) -> Result<(), PaymentTopUpAuthorityError> {
		let services = self.wallet_services().ok_or(AuthorityError::Disconnected)?;
		services.payment_top_up(cx, session, request).await
	}

	/// See [`WalletServices::profile_disclosure_changed`].
	pub fn profile_disclosure_changed(&self, session: &AuthoritySession) {
		if let Some(services) = self.wallet_services() {
			services.profile_disclosure_changed(session);
		}
	}

	/// See [`WalletServices::contact_username`].
	pub async fn contact_username(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		peer_identity: [u8; 32],
	) -> Option<String> {
		self.wallet_services()?
			.contact_username(session, product_id, peer_identity)
			.await
	}

	/// This runtime's account-access decisions and operation reviews.
	pub fn consent(&self) -> &ProductConsent {
		&self.consent
	}

	/// Forget one product's grants and Allow once answers in memory, keeping
	/// the session and other products.
	pub fn forget_product(&self, product_id: &ProductId) {
		self.consent.forget_allowed_once_for(product_id);
		self.grants.lifecycle().revoke_product(product_id);
	}

	/// Clear one product's grants and Allow once answers, in memory and in
	/// storage, keeping the session and other products.
	pub async fn clear_product_state(&self, product_id: &ProductId) -> Result<(), String> {
		self.consent.forget_allowed_once_for(product_id);
		let session = {
			let mut lifecycle = self.grants.lifecycle();
			lifecycle.revoke_product(product_id);
			self.holder.session_state().current()
		};
		self.grants
			.persistence()
			.await
			.clear_product(session.as_ref(), product_id)
			.await
	}

	/// Forget this activation's grants and Allow once answers, then make
	/// `change` before any grant can be used again.
	pub fn change_activation<T>(&self, change: impl FnOnce() -> T) -> T {
		let mut lifecycle = self.grants.lifecycle();
		lifecycle.clear_memory();
		self.consent.forget_allowed_once();
		change()
	}

	/// Drop the kept AutoSigning keys, as a paired host's logout requires.
	pub async fn forget_auto_signing_keys(&self) -> Result<(), String> {
		self.grants.persistence().await.clear_auto_signing_keys().await
	}

	/// The test host's allocation and preimage controls.
	///
	/// For test hosts only, with the `test-host` feature enabled.
	#[cfg(feature = "test-host")]
	pub fn resource_controls(&self) -> &super::test_resource_controls::TestResourceControls {
		&self.resource_controls
	}

	/// Selected account holder identity.
	pub fn current_session(&self) -> Option<AuthoritySession> {
		self.holder.current_session()
	}

	/// This device's X25519 encryption secret, as the account holder keeps it.
	pub async fn device_encryption_secret(&self) -> Result<Option<[u8; 32]>, AuthorityError> {
		self.holder.device_encryption_secret().await
	}

	/// The grant guard, taken while `session` is still current, and that session.
	fn hold_session(
		&self,
		session: &AuthoritySession,
	) -> Result<(HostGrantGuard<'_>, SessionInfo), AuthorityError> {
		let lifecycle = self.grants.lifecycle();
		let current = self.holder.require_current_session(session)?;
		Ok((lifecycle, current))
	}

	fn hold_grant(
		&self,
		session: &AuthoritySession,
		revision: u64,
		product_id: &ProductId,
	) -> Result<HostGrantGuard<'_>, AuthorityError> {
		let (lifecycle, _) = self.hold_session(session)?;
		lifecycle.require_product_revision(revision, product_id)?;
		Ok(lifecycle)
	}

	/// The selected session and the grant revision it is read under.
	fn grant_session(
		&self,
		session: &AuthoritySession,
	) -> Result<(SessionInfo, u64), AuthorityError> {
		let (lifecycle, current) = self.hold_session(session)?;
		Ok((current, lifecycle.revision()))
	}

	/// Disclose an account only after the calling product may access it.
	///
	/// Fails `Disconnected` while signed out, `Rejected` when the product may
	/// not use the owner's accounts, and `ConfirmationFailed` when that
	/// decision can be neither read nor asked.
	pub async fn get_account(
		&self,
		cx: &CallContext,
		connection: &ProductConnection,
		account: Served<api::ProductAccountId>,
	) -> Result<[u8; 32], AuthorityError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		let product = &connection.product;
		let owner = &account.dot_ns_identifier;
		if *owner != product.product_id {
			let access = self.consent.account_access(
				&product.product_id,
				owner,
				connection.platform.as_ref(),
				|| self.session_is_current(&session),
			);
			let decision = super::until_cancelled(cx, access).await;
			// Session withdrawal takes precedence over a prompt's cancellation or
			// failure, including reactivation of the same wallet.
			if !self.session_is_current(&session) {
				return Err(AuthorityError::Disconnected);
			}
			match decision?.map_err(|err| match err {
				super::product_consent::AccountAccessError::Superseded => AuthorityError::Rejected,
				err => AuthorityError::ConfirmationFailed(api::GenericError {
					reason: err.to_string(),
				}),
			})? {
				PermissionAuthorizationStatus::Authorized => {},
				PermissionAuthorizationStatus::Denied |
				PermissionAuthorizationStatus::NotDetermined => return Err(AuthorityError::Rejected),
			}
		}
		let confirm = (*owner == product.product_id).then(|| {
			let review = UserConfirmationReview::ProductSubtree(ProductSubtreeReview {
				product_id: owner.clone(),
			});
			(connection, review)
		});
		let subtree = self.resolve_product_subtree(&session, cx, product, owner, confirm).await?;
		Self::derive_account(subtree, &account)
	}

	/// Derive an account beneath a subtree selected by an already authorized operation.
	pub async fn product_account_public_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		account: &Served<api::ProductAccountId>,
	) -> Result<[u8; 32], AuthorityError> {
		let subtree = self
			.resolve_product_subtree(session, cx, product, &account.dot_ns_identifier, None)
			.await?;
		Self::derive_account(subtree, account)
	}

	fn derive_account(
		subtree: [u8; 32],
		account: &api::ProductAccountId,
	) -> Result<[u8; 32], AuthorityError> {
		derive_product_public_key(subtree, derivation_index_bytes(&account.derivation_index))
			.map_err(|err| AuthorityError::Unknown { reason: err.to_string() })
	}

	/// `product_id`'s hard-subtree public key under the current session, for
	/// host administration, or `None` while signed out.
	///
	/// The deadline is enforced by dropping the call rather than awaiting it
	/// after cancelling. Only the SSO response wait observes the cancellation
	/// token; the statement-store setup before it does not, so a call parked
	/// there ignores a cancel and would outlive any deadline that waited for it
	/// to finish.
	pub async fn product_subtree_public_key_within(
		&self,
		product_id: &ProductId,
		timeout: Duration,
	) -> Result<Option<[u8; 32]>, AuthorityError> {
		let Some(session) = self.current_session() else {
			return Ok(None);
		};
		let mut cx = CallContext::default();
		cx.set_timeout(timeout);
		let product = ProductContext::new(product_id.clone());
		let call = self.resolve_product_subtree(&session, &cx, &product, product_id, None).fuse();
		let deadline = futures_timer::Delay::new(timeout).fuse();
		pin_mut!(call, deadline);
		futures::select! {
			result = call => result.map(Some),
			() = deadline => {
				let reason = CancellationReason::TimedOut { timeout };
				// Best effort for anything already watching the token. The call is
				// dropped on return either way, which is what actually ends it.
				cx.cancel().cancel_with_reason(reason.clone());
				Err(AuthorityError::Unavailable {
					reason: format!("Product subtree request {reason}"),
				})
			}
		}
	}

	/// Resolve `product_id`'s subtree for `product` from the kept grants, or
	/// else from the account holder.
	///
	/// When the holder has to ask for it, the user first approves the review
	/// in `confirm` on its connection; a kept subtree, or one the holder
	/// derives itself, needs no review.
	///
	/// A product the stack does not serve is refused before the kept grants
	/// are read, which can hold a subtree under any product id.
	async fn resolve_product_subtree(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		product: &ProductContext,
		product_id: &ProductId,
		confirm: Option<(&ProductConnection, UserConfirmationReview)>,
	) -> Result<[u8; 32], AuthorityError> {
		self.services.stack().require_served(product_id)?;
		let (current, revision) = self.grant_session(session)?;
		// Both lookups wait on host callbacks, so the call's deadline bounds them:
		// a host whose storage never answers must not park the request
		// (paritytech/dotli-community#271).
		let cx = super::remote_authority_context(cx);
		let known = super::remote_authority_call(&cx, async {
			Ok::<_, AuthorityError>(self.grants.known_product_subtree(&current, product_id).await)
		})
		.await?;
		if let Some(key) = known {
			self.holder.require_current_session(session)?;
			return Ok(key);
		}
		let resolution = super::remote_authority_call(
			&cx,
			self.holder
				.product_subtree_public_key(local_invocation(&cx, session, product), product_id),
		)
		.await?;
		if let Some((connection, review)) = confirm &&
			matches!(resolution, SubtreeResolution::Ask(_))
		{
			self.confirm(&cx, session, connection, review).await?;
		}
		self.keep_product_subtree(&cx, session, &current, revision, product_id, resolution)
			.await
	}

	async fn keep_product_subtree(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		current: &SessionInfo,
		revision: u64,
		product_id: &ProductId,
		resolution: SubtreeResolution<'_>,
	) -> Result<[u8; 32], AuthorityError> {
		super::remote_authority_call(cx, async {
			let key = resolution.resolve().await?;
			self.holder.require_current_session(session)?;
			if !self
				.grants
				.persist_product_subtree_if_current(current, revision, product_id, key)
				.await
			{
				return Err(AuthorityError::Disconnected);
			}
			Ok(key)
		})
		.await
	}

	/// Confirm one allocation with the user, then retain each issued grant for
	/// the selected session.
	///
	/// A declined review answers `Rejected` for every resource.
	pub async fn allocate_resources(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		connection: &ProductConnection,
		request: api::HostRequestResourceAllocationRequest,
	) -> Result<api::HostRequestResourceAllocationResponse, AuthorityError> {
		let revision = self.hold_session(session)?.0.revision();
		let product = &connection.product;
		let review = UserConfirmationReview::ResourceAllocation(ResourceAllocationReview {
			calling_product_id: product.product_id.clone(),
			resources: request.resources.clone(),
		});
		match self.confirm(cx, session, connection, review).await {
			Ok(()) => {},
			Err(AuthorityError::Rejected) => {
				return Ok(api::HostRequestResourceAllocationResponse {
					outcomes: vec![api::AllocationOutcome::Rejected; request.resources.len()],
				});
			},
			Err(error) => return Err(error),
		}
		self.allocate_confirmed_resources(cx, session, revision, product, request).await
	}

	/// Allocate resources the user already confirmed, then retain each issued
	/// grant for the selected session.
	///
	/// `revision` is the grant revision read before the confirmation, so a
	/// reset or session change while it was open fails `Disconnected`.
	pub async fn allocate_confirmed_resources(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		revision: u64,
		product: &ProductContext,
		request: api::HostRequestResourceAllocationRequest,
	) -> Result<api::HostRequestResourceAllocationResponse, AuthorityError> {
		let cx = super::remote_authority_context_with_default(
			cx,
			super::RESOURCE_ALLOCATION_REMOTE_AUTHORITY_RESPONSE_TIMEOUT,
		);
		super::remote_authority_call(&cx, async {
			self.hold_grant(session, revision, &product.product_id)?;
			#[cfg(feature = "test-host")]
			if self.resource_controls.grants_allowances_unchecked() {
				// Nothing is allocated and no proof is built: a suite in this mode
				// learns that its product handles a grant, not that a host would
				// have given one. A withheld tag is still refused here, so the one
				// resource a suite wants to prove its product lives without stays
				// refused while the rest are granted.
				return Ok(api::HostRequestResourceAllocationResponse {
					outcomes: request
						.resources
						.iter()
						.map(|resource| {
							if self.resource_controls.withholds(resource) {
								api::AllocationOutcome::Rejected
							} else {
								api::AllocationOutcome::Allocated
							}
						})
						.collect(),
				});
			}
			let mut grants = self
				.holder
				.allocate_grants(
					local_invocation(&cx, session, product),
					request,
					OnExistingAllowancePolicy::Increase,
				)
				.await?;
			let mut outcomes = Vec::new();
			while let Some(outcome) = grants.next().await {
				// A lock partway through reports the rest unavailable rather than
				// failing the call, so the product still learns what it was granted.
				let outcome = match outcome {
					Err(error @ AuthorityError::Disconnected) => {
						AccountGrantOutcome::NotAvailable { reason: Some(error.to_string()) }
					},
					outcome => outcome?,
				};
				outcomes.push(match outcome {
					AccountGrantOutcome::Allocated(grant) => {
						match self.retain_grant(&cx, session, revision, product, grant).await {
							Ok(()) => api::AllocationOutcome::Allocated,
							Err(reason) => {
								tracing::warn!(product_id = %product.product_id, %reason, "direct resource allocation item failed");
								api::AllocationOutcome::NotAvailable
							},
						}
					},
					AccountGrantOutcome::Rejected => api::AllocationOutcome::Rejected,
					AccountGrantOutcome::NotAvailable { reason } => {
						if let Some(reason) = reason {
							tracing::warn!(product_id = %product.product_id, %reason, "direct resource allocation item failed");
						}
						api::AllocationOutcome::NotAvailable
					},
				});
			}
			Ok(api::HostRequestResourceAllocationResponse { outcomes })
		})
		.await
	}

	/// Retain one issued grant for the product, under the revision read before its review.
	async fn retain_grant(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		revision: u64,
		product: &ProductContext,
		grant: AccountGrant,
	) -> Result<(), AuthorityError> {
		let (current, _) = self.grant_session(session)?;
		match grant {
			AccountGrant::Allowance(allowance) => {
				self.grants
					.retain_allowance(&current, revision, &product.product_id, &allowance)
					.await
			},
			AccountGrant::AutoSigning(key) => {
				let expected = self
					.resolve_product_subtree(session, cx, product, &product.product_id, None)
					.await?;
				self.grants
					.remember_auto_signing_key(
						&current,
						revision,
						&product.product_id,
						expected,
						key,
					)
					.await
			},
			// Nothing to keep; the allocation still answers only if this
			// product was not reset while it was made.
			AccountGrant::SmartContract | AccountGrant::ProductStatementStore => {
				self.hold_grant(session, revision, &product.product_id).map(drop)
			},
		}
	}

	/// The product's kept Statement Store key, or one the account holder issues.
	pub async fn statement_store_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<StatementStoreAllowanceKey, AuthorityError> {
		if let Some(key) = self.kept_statement_store_allowance_key(session, product).await? {
			return Ok(key);
		}
		self.issue_statement_store_allowance_key(
			cx,
			session,
			product,
			OnExistingAllowancePolicy::Ignore,
		)
		.await
	}

	/// The product's kept Statement Store key for this allowance period.
	async fn kept_statement_store_allowance_key(
		&self,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<Option<StatementStoreAllowanceKey>, AuthorityError> {
		let (current, revision) = self.grant_session(session)?;
		#[cfg(feature = "test-host")]
		self.resource_controls
			.refuse_withheld(&api::AllocatableResource::StatementStoreAllowance)?;
		if let Some(Allowance::StatementStore { key, period }) = self
			.grants
			.cached_allowance(
				&current,
				revision,
				&product.product_id,
				AllowanceResource::StatementStore,
			)
			.await?
		{
			// A key issued for one allowance period is asked for again in the
			// next; a key without one stays sponsored by the wallet that issued it.
			let current_period = match period {
				Some(period) => {
					period == statement_allowance::slot::current_period(current_unix_secs()?)
				},
				None => true,
			};
			if current_period {
				return Ok(Some(key));
			}
		}
		Ok(None)
	}

	async fn issue_statement_store_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		policy: OnExistingAllowancePolicy,
	) -> Result<StatementStoreAllowanceKey, AuthorityError> {
		#[cfg(feature = "test-host")]
		self.resource_controls
			.refuse_withheld(&api::AllocatableResource::StatementStoreAllowance)?;
		self.issue_allowance(
			cx,
			session,
			product,
			AllowanceResource::StatementStore,
			policy,
			|allowance| match allowance {
				Allowance::StatementStore { key, .. } => Some(key.clone()),
				Allowance::Bulletin(_) => None,
			},
		)
		.await
	}

	/// Forget the product's kept Statement Store key only if it is still
	/// `public_key`, preserving any replacement.
	///
	/// A paired host serves its stored key again on the next call: the phone
	/// renews the sponsorships it issued.
	pub fn forget_statement_store_allowance_key(
		&self,
		product_id: &ProductId,
		public_key: [u8; 32],
	) {
		self.grants.forget_statement_store_allowance_key(product_id, public_key);
	}

	/// The product's kept Bulletin key, or one the account holder issues.
	pub async fn bulletin_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<BulletinAllowanceKey, AuthorityError> {
		let (current, revision) = self.grant_session(session)?;
		#[cfg(feature = "test-host")]
		self.resource_controls
			.refuse_withheld(&api::AllocatableResource::BulletinAllowance)?;
		if let Some(Allowance::Bulletin(key)) = self
			.grants
			.cached_allowance(&current, revision, &product.product_id, AllowanceResource::Bulletin)
			.await?
		{
			return Ok(key);
		}
		self.issue_bulletin_allowance_key(cx, session, product, OnExistingAllowancePolicy::Ignore)
			.await
	}

	/// Increase or replace the product's Bulletin allowance after a submission
	/// was refused.
	///
	/// The kept key stays until its replacement is retained.
	pub async fn refresh_bulletin_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<BulletinAllowanceKey, AuthorityError> {
		#[cfg(feature = "test-host")]
		self.resource_controls
			.refuse_withheld(&api::AllocatableResource::BulletinAllowance)?;
		self.issue_bulletin_allowance_key(cx, session, product, OnExistingAllowancePolicy::Increase)
			.await
	}

	async fn issue_bulletin_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		policy: OnExistingAllowancePolicy,
	) -> Result<BulletinAllowanceKey, AuthorityError> {
		self.issue_allowance(
			cx,
			session,
			product,
			AllowanceResource::Bulletin,
			policy,
			|allowance| match allowance {
				Allowance::Bulletin(key) => Some(key.clone()),
				Allowance::StatementStore { .. } => None,
			},
		)
		.await
	}

	/// Ask the account holder for `resource`'s allowance and retain it,
	/// answering the key `key` reads from it.
	///
	/// An answer for another resource is `Unknown` and nothing is retained.
	async fn issue_allowance<K>(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		resource: AllowanceResource,
		policy: OnExistingAllowancePolicy,
		key: impl FnOnce(&Allowance) -> Option<K>,
	) -> Result<K, AuthorityError> {
		let (current, revision) = self.grant_session(session)?;
		let grant = self
			.holder
			.ensure_allowance(local_invocation(cx, session, product), resource, policy)
			.await?;
		let unexpected = || AuthorityError::Unknown {
			reason: "Unexpected allowance response resource".to_string(),
		};
		let AccountGrant::Allowance(allowance) = &grant else {
			return Err(unexpected());
		};
		let key = key(allowance).ok_or_else(unexpected)?;
		self.grants
			.retain_allowance(&current, revision, &product.product_id, allowance)
			.await?;
		Ok(key)
	}

	/// Derive entropy scoped to `product_id` under the selected session.
	///
	/// Fails for an id the stack does not serve. A pairing host derives the
	/// entropy from the session's entropy source without asking the wallet,
	/// so the wallet's own check does not cover it.
	pub fn derive_entropy(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		context: &[u8],
	) -> Result<[u8; 32], AuthorityError> {
		self.services.stack().require_served(product_id)?;
		self.holder.derive_entropy(session, product_id, context)
	}

	/// The handle key of `product_id` under the selected account holder.
	pub fn contact_handle_key(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<super::contacts::ContactHandleKey, AuthorityError> {
		self.holder.contact_handle_key(session, product_id)
	}

	/// Seed a subtree without an account-holder exchange.
	#[cfg(test)]
	pub fn cache_product_subtree_for_test(
		&self,
		session: &SessionInfo,
		product_id: &ProductId,
		public_key: [u8; 32],
	) {
		self.grants.cache_product_subtree_for_test(session, product_id, public_key);
	}

	/// Confirm with the user before the account holder is asked to act.
	async fn confirm(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		connection: &ProductConnection,
		review: UserConfirmationReview,
	) -> Result<(), AuthorityError> {
		self.holder.require_current_session(session)?;
		let caller = AccountCaller::Local { product: &connection.product };
		self.consent.review(cx, caller, connection.platform.as_ref(), review).await
	}

	/// Confirm a signature with one of `owner`'s accounts, once per kind for
	/// this execution when another product owns it.
	async fn confirm_signature(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		connection: &ProductConnection,
		kind: CrossProductSignatureKind,
		owner: &ProductId,
		review: UserConfirmationReview,
	) -> Result<(), AuthorityError> {
		self.holder.require_current_session(session)?;
		self.consent.review_signature(cx, connection, kind, owner, review).await
	}

	/// Confirm a call `connection`'s product hands over for `origin`, as a
	/// transaction signed with that account. The product's own account needs
	/// no prompt. The user confirms another product's account once per
	/// execution.
	pub async fn confirm_product_call(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &ProductConnection,
		origin: &api::ProductAccountId,
		call: &ProductCallDescription<'_>,
	) -> Result<(), AuthorityError> {
		let requester = self.confirmation_requester(cx, &connection.product.product_id).await?;
		let confirmation_origin = ConfirmationOrigin::ProductAccount(origin.clone());
		let review = content_review(requester, confirmation_origin, call);
		let owner = &origin.dot_ns_identifier;
		let kind = CrossProductSignatureKind::Transaction;
		self.confirm_signature(cx, session, connection, kind, owner, review).await
	}

	/// `product_id` with the brand its root manifest gives it. A manifest
	/// that cannot be read leaves the brand out, and the host shows the id.
	/// Fails only when the caller withdraws the request during the read.
	async fn confirmation_requester(
		&self,
		cx: &CallContext,
		product_id: &ProductId,
	) -> Result<ConfirmationRequester, AuthorityError> {
		let read = product_brand(&self.services, self.services.platform.as_ref(), product_id);
		let brand = super::until_cancelled(cx, read)
			.await?
			.inspect_err(
				|reason| tracing::warn!(%product_id, %reason, "the asking product's brand is unknown"),
			)
			.ok()
			.flatten();
		Ok(ConfirmationRequester { product_id: product_id.clone(), brand })
	}

	/// The kept AutoSigning key that serves `account` for `product`.
	///
	/// Only the product's own accounts are served: a kept key covers its
	/// owner's subtree, not the subtree of another product it was granted.
	async fn kept_signing_key<'a>(
		&'a self,
		session: &'a AuthoritySession,
		product: &'a ProductContext,
		account: &'a api::ProductAccountId,
	) -> Result<Option<KeptSigningKey<'a, H>>, AuthorityError> {
		if product.product_id != account.dot_ns_identifier {
			return Ok(None);
		}
		let (current, _) = self.grant_session(session)?;
		let grant = self.grants.auto_signing_key(&current, &product.product_id).await?;
		self.holder.require_current_session(session)?;
		let product_id = &product.product_id;
		Ok(grant.map(|grant| KeptSigningKey {
			accounts: self,
			session,
			product_id,
			grant,
			account,
		}))
	}

	/// Sign with a kept product key, or confirm with the user and ask the holder.
	pub async fn sign_payload(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &ProductConnection,
		request: SignPayloadAuthorityRequest,
	) -> Result<api::HostSignPayloadResponse, AuthorityError> {
		let product = &connection.product;
		if let SignPayloadAuthorityRequest::Product(payload) = &request &&
			let Some(kept) = self.kept_signing_key(session, product, &payload.account).await?
		{
			let cx = super::remote_authority_context(cx);
			return super::remote_authority_call(&cx, async {
				kept.sign_with(|keypair| {
					Ok(sign_extrinsic_payload(keypair, payload.payload.clone())?)
				})
			})
			.await;
		}
		let review = request.review(&AccountCaller::Local { product });
		match &request {
			SignPayloadAuthorityRequest::Product(payload) => {
				self.confirm_signature(
					cx,
					session,
					connection,
					CrossProductSignatureKind::Payload,
					&payload.account.dot_ns_identifier,
					review,
				)
				.await?
			},
			SignPayloadAuthorityRequest::LegacyAccount { .. } => {
				self.confirm(cx, session, connection, review).await?
			},
		}
		let cx = super::remote_authority_context(cx);
		super::remote_authority_call(
			&cx,
			self.holder.sign_payload(local_invocation(&cx, session, product), request),
		)
		.await
	}

	/// Sign raw bytes, confirming a legacy request even when a kept product
	/// key signs it.
	pub async fn sign_raw(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &ProductConnection,
		request: SignRawAuthorityRequest,
		watermarked: bool,
	) -> Result<api::HostSignPayloadResponse, AuthorityError> {
		let product = &connection.product;
		let account = match &request {
			SignRawAuthorityRequest::Product(payload) => Some(&payload.account),
			SignRawAuthorityRequest::LegacyAccount { product_account, .. } => {
				Some(&**product_account)
			},
			SignRawAuthorityRequest::IdentityAccount { .. } => None,
		};
		// The unwatermarked API is never grant-covered, so a local signature
		// would skip a prompt the review deliberately raises.
		let kept = match account {
			Some(account) if watermarked => {
				self.kept_signing_key(session, product, account).await?
			},
			_ => None,
		};
		if kept.is_none() || !matches!(request, SignRawAuthorityRequest::Product(_)) {
			let review = request.review(&AccountCaller::Local { product }, watermarked);
			match &request {
				SignRawAuthorityRequest::Product(payload) if watermarked => {
					self.confirm_signature(
						cx,
						session,
						connection,
						CrossProductSignatureKind::Raw,
						&payload.account.dot_ns_identifier,
						review,
					)
					.await?
				},
				_ => self.confirm(cx, session, connection, review).await?,
			}
		}
		let cx = super::remote_authority_context(cx);
		if let Some(kept) = kept {
			let payload = match &request {
				SignRawAuthorityRequest::Product(request) => &request.payload,
				SignRawAuthorityRequest::LegacyAccount { request, .. } |
				SignRawAuthorityRequest::IdentityAccount { request, .. } => &request.payload,
			};
			let message = raw_payload_bytes(payload.clone(), watermarked)?;
			return super::remote_authority_call(&cx, async {
				kept.sign_with(|keypair| {
					Ok(api::HostSignPayloadResponse {
						signature: keypair
							.secret
							.sign_simple(SR25519_SIGNING_CONTEXT, &message, &keypair.public)
							.to_bytes()
							.to_vec(),
						signed_transaction: None,
					})
				})
			})
			.await;
		}
		super::remote_authority_call(
			&cx,
			self.holder
				.sign_raw(local_invocation(&cx, session, product), request, watermarked),
		)
		.await
	}

	/// Build a transaction with a kept product key, or confirm with the user
	/// and ask the holder.
	pub async fn create_transaction(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &ProductConnection,
		request: CreateTransactionAuthorityRequest,
	) -> Result<api::HostCreateTransactionResponse, AuthorityError> {
		let product = &connection.product;
		let caller = AccountCaller::Local { product };
		if let CreateTransactionAuthorityRequest::Product(payload) = &request &&
			let Some(kept) = self.kept_signing_key(session, product, &payload.signer).await?
		{
			let cx = super::remote_authority_context(cx);
			return super::remote_authority_call(&cx, async {
				// A payload this host cannot assemble is an error, not a
				// fall-through to the account holder, which would raise a
				// prompt the caller was told is not coming. Assembling needs the
				// genesis's runtime metadata; an unreachable genesis holds the
				// read until its deadline.
				let metadata =
					local_transaction_metadata(&self.services.chain, payload.genesis_hash).await?;
				kept.sign_with(|keypair| {
					Ok(api::HostCreateTransactionResponse {
						transaction: build_signed_transaction(
							&Sr25519Signer::from_keypair(keypair),
							payload.genesis_hash,
							&payload.call_data,
							&payload.extensions,
							payload.tx_ext_version,
							metadata,
						)?,
					})
				})
			})
			.await;
		}
		let review = request.review(&caller);
		match &request {
			CreateTransactionAuthorityRequest::Product(payload) => {
				self.confirm_signature(
					cx,
					session,
					connection,
					CrossProductSignatureKind::Transaction,
					&payload.signer.dot_ns_identifier,
					review,
				)
				.await?
			},
			_ => self.confirm(cx, session, connection, review).await?,
		}
		let cx = super::remote_authority_context(cx);
		super::remote_authority_call(
			&cx,
			self.holder.create_transaction(local_invocation(&cx, session, product), request),
		)
		.await
	}

	/// Sign a VRF transcript with a kept product key, or confirm with the user
	/// and ask the holder.
	pub async fn sign_vrf(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &ProductConnection,
		request: Served<api::HostAccountSignVrfRequest>,
	) -> Result<api::VrfSignature, AuthorityError> {
		let product = &connection.product;
		if let Some(kept) = self.kept_signing_key(session, product, &request.account).await? {
			let cx = super::remote_authority_context(cx);
			return super::remote_authority_call(&cx, async {
				kept.sign_with(|keypair| {
					let (pre_output, proof) = crate::dynamic_vrf::sign_dynamic_vrf(
						keypair,
						&request.transcript_label,
						request
							.items
							.iter()
							.map(|item| (item.label.as_slice(), item.value.as_slice())),
					);
					Ok(api::VrfSignature { pre_output, proof })
				})
			})
			.await;
		}
		let review = UserConfirmationReview::SignVrf(SignVrfReview {
			calling_product_id: product.product_id.clone(),
			request: api::HostAccountSignVrfRequest::clone(&request),
		});
		self.confirm(cx, session, connection, review).await?;
		let cx = super::remote_authority_context(cx);
		super::remote_authority_call(
			&cx,
			self.holder
				.sign_vrf(local_invocation(&cx, session, product), request.into_inner()),
		)
		.await
	}

	/// Sign exact statement proof bytes with a kept product key, or confirm
	/// with the user and ask the holder.
	pub async fn sign_statement_store_product_payload(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &ProductConnection,
		account: Served<api::ProductAccountId>,
		payload: Vec<u8>,
	) -> Result<[u8; 64], AuthorityError> {
		let product = &connection.product;
		if let Some(kept) = self.kept_signing_key(session, product, &account).await? {
			let cx = super::remote_authority_context(cx);
			return super::remote_authority_call(&cx, async {
				kept.sign_with(|keypair| {
					Ok(keypair
						.secret
						.sign_simple(SR25519_SIGNING_CONTEXT, &payload, &keypair.public)
						.to_bytes())
				})
			})
			.await;
		}
		let review =
			UserConfirmationReview::StatementStoreProductSign(StatementStoreProductSignReview {
				calling_product_id: Some(product.product_id.clone()),
				account: api::ProductAccountId::clone(&account),
				payload: payload.clone(),
			});
		self.confirm_signature(
			cx,
			session,
			connection,
			CrossProductSignatureKind::StatementProof,
			&account.dot_ns_identifier,
			review,
		)
		.await?;
		let cx = super::remote_authority_context(cx);
		super::remote_authority_call(
			&cx,
			self.holder.sign_statement_store_product_payload(
				local_invocation(&cx, session, product),
				account.into_inner(),
				payload,
			),
		)
		.await
	}

	/// Providers registered for `ring` under the selected session.
	pub async fn ring_vrf_providers(
		&self,
		ring: &api::RingLocation,
	) -> Result<Vec<api::ProductAccountId>, RingVrfError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		self.ring_vrf_registry.providers(session.public_key, ring).await
	}

	/// Provider selected for `ring` under the selected session.
	pub async fn selected_ring_vrf_provider(
		&self,
		ring: &api::RingLocation,
	) -> Result<Option<api::ProductAccountId>, RingVrfError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		self.ring_vrf_registry.selected_provider(session.public_key, ring).await
	}

	/// Persist the provider choice under the selected session.
	pub async fn select_ring_vrf_provider(
		&self,
		ring: api::RingLocation,
		handle: api::ProductAccountId,
	) -> Result<(), RingVrfError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		self.ring_vrf_registry.select_provider(session.public_key, ring, handle).await
	}

	/// Whether `product` may act on `handle`'s ring-VRF key, by its owner's
	/// published manifest rather than the request.
	///
	/// Every refusal, including a lookup that outlives the call, answers
	/// `NotAllowlisted`.
	async fn require_ring_vrf_key_access(
		&self,
		cx: &CallContext,
		product: &ProductContext,
		handle: &api::ProductAccountId,
	) -> Result<(api::ProductAccountId, super::product_manifest::AuthorizedAccess), RingVrfError> {
		let lookup = super::product_manifest::ring_vrf_key_access_granted_within(
			&self.services,
			self.services.platform.as_ref(),
			product.product_id.clone(),
			handle,
			cx.timeout(),
		);
		let Ok(Ok(access)) = super::until_cancelled(cx, lookup).await else {
			return Err(RingVrfError::NotAllowlisted);
		};
		Ok((
			api::ProductAccountId {
				dot_ns_identifier: access.owner.clone(),
				derivation_index: handle.derivation_index.clone(),
			},
			access,
		))
	}

	/// Ring-VRF entropy from the kept AutoSigning key of `handle`'s owner, when
	/// this host keeps one and `handle` is registered under it in `ring`.
	async fn local_ring_vrf_entropy(
		&self,
		session: &AuthoritySession,
		handle: &api::ProductAccountId,
		ring: Option<&api::RingLocation>,
	) -> Result<Option<(Zeroizing<[u8; 32]>, vrf::Vrf)>, RingVrfError> {
		let (current, revision) = self.grant_session(session)?;
		let Some(grant) = self.grants.auto_signing_key(&current, &handle.dot_ns_identifier).await?
		else {
			return Ok(None);
		};
		let entry = self
			.ring_vrf_registry
			.entry(current.public_key, handle)
			.await?
			.ok_or(RingVrfError::KeyNotRegistered)?;
		if ring.is_some_and(|ring| !entry.rings.contains(ring)) {
			return Err(RingVrfError::KeyNotInRing);
		}
		let vrf = vrf::load().await?;
		let _lifecycle = self.hold_grant(session, revision, &handle.dot_ns_identifier)?;
		let entropy = Zeroizing::new(derive_ring_vrf_entropy_from_domain(
			grant.ring_vrf_domain_entropy(),
			&handle.derivation_index,
		));
		if entry.public_key != Some(vrf.member(&entropy)?) {
			return Err(RingVrfError::Unknown {
				reason: "registered ring-VRF public key does not match the AutoSigning capability"
					.to_string(),
			});
		}
		Ok(Some((entropy, vrf)))
	}

	/// Derive an alias with the product's own kept key, or ask the holder.
	pub async fn account_alias(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		product: &ProductContext,
		request: Served<api::HostAccountGetAliasRequest>,
	) -> Result<api::ContextualAlias, RingVrfError> {
		let revision = self.grants.lifecycle().revision();
		let cx = &super::remote_authority_context(cx);
		super::remote_authority_call(cx, async {
			if product.product_id == request.key_handle.dot_ns_identifier &&
				let Some((entropy, vrf)) = self
					.local_ring_vrf_entropy(
						session,
						&request.key_handle,
						Some(&request.ring_location),
					)
					.await?
			{
				self.ring_resolver.validate(&request.ring_location).await?;
				let _lifecycle = self.hold_grant(session, revision, &product.product_id)?;
				let context = context_bytes(&request.context);
				return Ok(api::ContextualAlias {
					alias: vrf.alias(&entropy, &context)?.to_vec(),
					context,
				});
			}
			self.holder.account_alias(local_invocation(cx, session, product), request).await
		})
		.await
	}

	/// Submit the user's Honour vote or clear through the holder. A local
	/// holder shows the sheet here; a paired one shows it on the device with
	/// the key. Once the user confirms, the host still submits the vote or
	/// clear when the product cancels the call or its deadline passes.
	pub async fn honour(
		self: &Arc<Self>,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &Arc<ProductConnection>,
		operation: HonourOperation,
	) -> Result<(), HonourError> {
		// The call cancels at its own deadline instead of timing out: a paired
		// host withdraws a request from the phone only on a cancel, and a vote
		// the product saw fail must not be cast from a sheet left open.
		let timeout = cx.timeout().unwrap_or(super::HONOUR_REMOTE_AUTHORITY_RESPONSE_TIMEOUT);
		let cx = CallContext::with_parts(cx.request_id().to_owned(), cx.cancel().clone());
		if let Some(reason) = cx.cancel().reason() {
			return Err(super::authority_cancellation_error(&cx, reason).into());
		}
		let (accounts, connection, session, task_cx) =
			(self.clone(), connection.clone(), session.clone(), cx.clone());
		let (sender, outcome) = oneshot::channel();
		// A cancel ends only this call's wait for the task. The prompt shares
		// the cancel token, so a cancel before the user confirms still ends it.
		self.services.spawner.spawn(async move {
			let prompt = |review| -> BoxFuture<'_, Result<(), AuthorityError>> {
				Box::pin(accounts.confirm(&task_cx, &session, &connection, review))
			};
			let invocation = local_invocation(&task_cx, &session, &connection.product);
			let result = accounts.holder.honour(invocation, operation, &prompt).await;
			if let Err(Err(error)) = sender.send(result) {
				tracing::warn!(%error, "Honour vote or clear failed after its product stopped waiting");
			}
		});
		let outcome = outcome.map(|outcome| {
			outcome.unwrap_or_else(|_| {
				Err(HonourError::HostFailure { reason: "the Honour task stopped".to_owned() })
			})
		});
		// A closing product drops this call without a cancel, which would leave
		// its sheet open and every later vote waiting behind it.
		let mut cancellation_guard = CancellationGuard(Some(cx.cancel().clone()));
		let call = super::remote_authority_call(&cx, outcome).fuse();
		let deadline = futures_timer::Delay::new(timeout).fuse();
		pin_mut!(call, deadline);
		let result = futures::select! {
			result = call => result,
			() = deadline => {
				cx.cancel().cancel();
				let reason = CancellationReason::TimedOut { timeout };
				Err(super::authority_cancellation_error(&cx, reason).into())
			}
		};
		cancellation_guard.0 = None;
		result
	}

	/// The status of the product's latest Honour vote or clear on a subject.
	/// A paired holder starts its deadline for the phone's answer only once
	/// no vote or clear of its own waits on the phone.
	pub async fn honour_status(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		connection: &ProductConnection,
		query: HonourStatusQuery,
	) -> HonourStatusResponse {
		let invocation = local_invocation(cx, session, &connection.product);
		self.holder.honour_status(invocation, query).await
	}

	/// Create a ring proof with a kept key, or ask the holder.
	///
	/// The manifest check runs before the account-holder deadline, so a lookup
	/// that outlives the call answers the uniform refusal.
	pub async fn create_proof(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		product: &ProductContext,
		request: Served<api::HostAccountCreateProofRequest>,
	) -> Result<api::HostAccountCreateProofResponse, RingVrfError> {
		let revision = self.grants.lifecycle().revision();
		let cx = &super::remote_authority_context(cx);
		// Only the reserved Lite handle skips the manifest check here. The holder
		// still requires a migrated registry key, own context and consent.
		if is_legacy_lite_handle(&request.key_handle, self.services.stack().tld()) {
			return super::remote_authority_call(cx, async {
				self.holder.create_proof(local_invocation(cx, session, product), request).await
			})
			.await;
		}
		let (handle, access) =
			self.require_ring_vrf_key_access(cx, product, &request.key_handle).await?;
		super::remote_authority_call(cx, async {
			// A grant cannot expose the owner's alias in a third product's context
			// unless that product's manifest grants the caller `context`.
			super::product_manifest::require_context_access(
				&self.services,
				&access,
				&request.context,
			)
			.await?;
			if let Some((entropy, vrf)) = self
				.local_ring_vrf_entropy(session, &handle, Some(&request.ring_location))
				.await?
			{
				let member = vrf.member(&entropy)?;
				let resolved = self
					.ring_resolver
					.resolve(&request.ring_location, &[MemberCandidate { member }])
					.await?;
				let context = context_bytes(&request.context);
				// Proved outside the grant lock, which would otherwise stall every
				// grant use, lock and wallet switch for the whole proof.
				let (proof, alias) =
					create_proof(&vrf, &entropy, &resolved, &context, &request.message)?;
				self.hold_grant(session, revision, &handle.dot_ns_identifier)?;
				return Ok(api::HostAccountCreateProofResponse {
					proof,
					contextual_alias: api::ContextualAlias { context, alias: alias.to_vec() },
					ring_index: resolved.ring_index,
					ring_revision: resolved.ring_revision,
				});
			}
			self.holder.create_proof(local_invocation(cx, session, product), request).await
		})
		.await
	}

	/// Register with the product's kept AutoSigning key when this host keeps
	/// one; the account holder records the key either way.
	pub async fn register_ring_vrf_key(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		product: &ProductContext,
		request: api::HostAccountRegisterRingVrfKeyRequest,
	) -> Result<[u8; 32], RingVrfError> {
		let (current, revision) = self.grant_session(session)?;
		let cx = &super::remote_authority_context(cx);
		super::remote_authority_call(cx, async {
			let invocation = local_invocation(cx, session, product);
			let Some(grant) = self.grants.auto_signing_key(&current, &product.product_id).await?
			else {
				return self.holder.register_ring_vrf_key(invocation, request).await;
			};
			self.ring_resolver.validate(&request.ring).await?;
			let vrf = vrf::load().await?;
			let public_key = {
				let _lifecycle = self.hold_grant(session, revision, &product.product_id)?;
				let entropy = Zeroizing::new(derive_ring_vrf_entropy_from_domain(
					grant.ring_vrf_domain_entropy(),
					&request.index,
				));
				vrf.member(&entropy)?
			};
			self.holder.record_ring_vrf_key(invocation, request, public_key).await?;
			Ok(public_key)
		})
		.await
	}

	/// Answer the product's own complete listing locally; otherwise the
	/// account holder lists and keeps the registry current.
	pub async fn list_ring_vrf_keys(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		product: &ProductContext,
		request: Served<api::HostAccountListRingVrfKeysRequest>,
	) -> Result<Vec<api::RegisteredRingVrfKey>, RingVrfError> {
		let cx = &super::remote_authority_context(cx);
		super::remote_authority_call(cx, async {
			self.holder.require_current_session(session)?;
			if product.product_id == request.owner &&
				let Some(mut entries) = self
					.ring_vrf_registry
					.complete_owner_entries(session.public_key, &request.owner)
					.await?
			{
				self.holder.require_current_session(session)?;
				apply_ring_vrf_disclosure(&mut entries, request.disclosure);
				return Ok(entries);
			}
			self.holder
				.list_ring_vrf_keys(local_invocation(cx, session, product), request)
				.await
		})
		.await
	}

	/// Sign with a registered key from a kept AutoSigning key, or ask the holder.
	///
	/// The manifest check runs before the account-holder deadline, as for
	/// [`Self::create_proof`].
	pub async fn ring_vrf_sign(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		product: &ProductContext,
		request: Served<api::HostAccountRingVrfSignRequest>,
	) -> Result<Vec<u8>, RingVrfError> {
		let revision = self.grants.lifecycle().revision();
		let cx = &super::remote_authority_context(cx);
		let (handle, _) =
			self.require_ring_vrf_key_access(cx, product, &request.key_handle).await?;
		super::remote_authority_call(cx, async {
			if let Some((entropy, vrf)) =
				self.local_ring_vrf_entropy(session, &handle, None).await?
			{
				let _lifecycle = self.hold_grant(session, revision, &handle.dot_ns_identifier)?;
				return vrf.sign(&entropy, &request.message);
			}
			self.holder.ring_vrf_sign(local_invocation(cx, session, product), request).await
		})
		.await
	}
}

/// A product's kept AutoSigning key for one of its accounts.
///
/// The key signs only through [`Self::sign_with`], so no signature is made
/// with a key a product reset, a lock or a session change has since revoked.
struct KeptSigningKey<'a, H: AccountHolder> {
	accounts: &'a HostAccounts<H>,
	session: &'a AuthoritySession,
	product_id: &'a ProductId,
	grant: AutoSigningKey,
	account: &'a api::ProductAccountId,
}

impl<H: AccountHolder> KeptSigningKey<'_, H> {
	/// Sign with the account's keypair while grant changes are held off.
	///
	/// Fails `Disconnected` when the product no longer keeps this key.
	fn sign_with<T, E: From<AuthorityError>>(
		&self,
		sign: impl FnOnce(&schnorrkel::Keypair) -> Result<T, E>,
	) -> Result<T, E> {
		let (lifecycle, current) = self.accounts.hold_session(self.session)?;
		if !lifecycle.keeps_auto_signing_key(&current, self.product_id, &self.grant) {
			return Err(AuthorityError::Disconnected.into());
		}
		let keypair = derive_product_keypair_from_subtree_secret(
			*self.grant.as_secret_bytes(),
			derivation_index_bytes(&self.account.derivation_index),
		)
		.map_err(|error| AuthorityError::Unknown { reason: error.to_string() })?;
		sign(&keypair)
	}
}

/// A call from `product` this host bound, under the session it selected.
fn local_invocation<'a>(
	cx: &'a CallContext,
	session: &'a AuthoritySession,
	product: &'a ProductContext,
) -> AccountInvocation<'a> {
	AccountInvocation { call: cx, session, caller: AccountCaller::Local { product } }
}

/// Whether `handle` is the reserved Lite personhood key, index 1 of the
/// personhood product on a dotNS network, which predates manifest grants.
fn is_legacy_lite_handle(handle: &api::ProductAccountId, tld: &str) -> bool {
	handle.derivation_index == api::DerivationIndex::Index(1) &&
		handle.dot_ns_identifier ==
			crate::host_logic::product_account::personhood_product_id(tld)
}

/// Cancels its token when dropped while it still contains one.
struct CancellationGuard(Option<CancellationToken>);

impl Drop for CancellationGuard {
	fn drop(&mut self) {
		if let Some(token) = self.0.take() {
			token.cancel();
		}
	}
}

#[cfg(test)]
mod tests;
