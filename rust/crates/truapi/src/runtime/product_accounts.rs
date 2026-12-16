//! The account operations one product connection may call, bound to its product.

use core::time::Duration;
use std::sync::Arc;

use truapi::{
	CallContext,
	latest::{
		HostAccountCreateProofRequest, HostAccountCreateProofResponse, HostAccountGetAliasRequest,
		HostAccountGetAliasResponse, HostAccountListRingVrfKeysRequest,
		HostAccountListRingVrfKeysResponse, HostAccountRegisterRingVrfKeyRequest,
		HostAccountRegisterRingVrfKeyResponse, HostAccountRingVrfSignRequest,
		HostAccountRingVrfSignResponse, HostAccountSignVrfRequest, HostCreateTransactionResponse,
		HostRequestResourceAllocationRequest, HostRequestResourceAllocationResponse,
		HostSignPayloadResponse, ProductAccountId, VrfSignature,
	},
};

#[cfg(not(target_arch = "wasm32"))]
use super::review_content::ProductCallDescription;
#[cfg(test)]
use crate::host_logic::session::SessionInfo;
use crate::{
	host_internal::sso_messages::{
		HonourError, HonourOperation, HonourStatusQuery, HonourStatusResponse, RingVrfError,
	},
	platform::{ProductId, UserConfirmationReview},
};

use super::{
	HostAccounts, ProductConnection,
	authority::{
		AccountCaller, AccountHolder, AuthorityError, AuthoritySession, BulletinAllowanceKey,
		CreateTransactionAuthorityRequest, SignPayloadAuthorityRequest, SignRawAuthorityRequest,
		StatementStoreAllowanceKey,
	},
	contacts::ContactHandleKey,
	product_consent::ProductConsent,
	served::Served,
};

/// The host's accounts as one product connection sees them.
///
/// Its account calls act for that connection's product, except
/// [`Self::product_subtree_public_key_within`], which serves host
/// administration for any product. [`Self::consent`] is the runtime's
/// consent, shared by every product.
pub struct ProductAccounts<H: AccountHolder> {
	accounts: Arc<HostAccounts<H>>,
	connection: Arc<ProductConnection>,
}

impl<H: AccountHolder> Clone for ProductAccounts<H> {
	fn clone(&self) -> Self {
		Self { accounts: self.accounts.clone(), connection: self.connection.clone() }
	}
}

impl<H: AccountHolder> ProductAccounts<H> {
	/// Bind the host's accounts to one product connection.
	pub fn new(accounts: Arc<HostAccounts<H>>, connection: Arc<ProductConnection>) -> Self {
		Self { accounts, connection }
	}

	/// Current account-authority session, if connected.
	pub fn current_session(&self) -> Option<AuthoritySession> {
		self.accounts.current_session()
	}

	/// This device's X25519 encryption secret, as the account holder keeps it.
	pub async fn device_encryption_secret(&self) -> Result<Option<[u8; 32]>, AuthorityError> {
		self.accounts.device_encryption_secret().await
	}

	pub async fn refresh_session_identity(&self) -> Result<Option<AuthoritySession>, String> {
		self.accounts.refresh_session_identity().await
	}

	/// Stop background renewal of this product's withdrawn statement allowance.
	pub async fn statement_allowance_withdrawn(
		&self,
		derivation_index: Option<&truapi::latest::DerivationIndex>,
	) -> Result<(), AuthorityError> {
		self.accounts
			.statement_allowance_withdrawn(&self.connection.product.product_id, derivation_index)
			.await
	}

	/// The host's accounts, for core-owned observers that act beyond one call.
	pub(super) fn host_accounts(&self) -> &Arc<HostAccounts<H>> {
		&self.accounts
	}

	/// Revalidate this product's authority after asynchronous work or consent.
	pub fn session_is_current(&self, session: &AuthoritySession) -> bool {
		self.accounts.session_is_current(session)
	}

	pub fn chat_session_granted(&self, session: &AuthoritySession) -> bool {
		self.accounts.chat_session_granted(session, &self.connection.product.product_id)
	}

	pub async fn product_device_chat(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		operation: truapi::latest::HostProductDeviceChatRequest,
		session_consent: bool,
	) -> Result<
		truapi::latest::HostProductDeviceChatResponse,
		super::authority::ProductDeviceChatAuthorityError,
	> {
		self.accounts
			.product_device_chat(
				cx,
				session,
				super::authority::ProductDeviceChatAuthorityRequest {
					calling_product_id: self.connection.product.product_id.clone(),
					operation,
					session_consent,
				},
			)
			.await
	}

	pub async fn payment_top_up(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		request: crate::host_internal::sso_messages::PaymentTopUpRequest,
	) -> Result<(), super::authority::PaymentTopUpAuthorityError> {
		self.accounts.payment_top_up(cx, session, request).await
	}

	pub async fn contact_username(
		&self,
		session: &AuthoritySession,
		peer_identity: [u8; 32],
	) -> Option<String> {
		self.accounts
			.contact_username(session, &self.connection.product.product_id, peer_identity)
			.await
	}

	pub fn profile_disclosure_changed(&self, session: &AuthoritySession) {
		self.accounts.profile_disclosure_changed(session);
	}

	/// Seed a product subtree for authority tests.
	#[cfg(test)]
	pub fn cache_product_subtree_for_test(
		&self,
		session: &SessionInfo,
		product_id: &ProductId,
		public_key: [u8; 32],
	) {
		self.accounts.cache_product_subtree_for_test(session, product_id, public_key);
	}

	/// The host's account-access decisions and review prompts.
	pub fn consent(&self) -> &ProductConsent {
		self.accounts.consent()
	}

	/// The revision kept grants are read under; see [`HostAccounts::grant_revision`].
	pub fn grant_revision(&self) -> u64 {
		self.accounts.grant_revision()
	}

	/// Confirm `review` with the user on this product's connection, unless
	/// the product may skip it.
	///
	/// Fails `Rejected` when the user declines.
	pub async fn confirm(
		&self,
		cx: &CallContext,
		review: UserConfirmationReview,
	) -> Result<(), AuthorityError> {
		let caller = AccountCaller::Local { product: &self.connection.product };
		self.consent()
			.review(cx, caller, self.connection.platform.as_ref(), review)
			.await
	}

	/// Public key of `account`, after any account-access check it needs.
	pub async fn get_account(
		&self,
		cx: &CallContext,
		account: Served<ProductAccountId>,
	) -> Result<[u8; 32], AuthorityError> {
		self.accounts.get_account(cx, &self.connection, account).await
	}

	/// Public key of a product account this product may already use.
	pub async fn product_account_public_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		account: &Served<ProductAccountId>,
	) -> Result<[u8; 32], AuthorityError> {
		self.accounts
			.product_account_public_key(cx, session, &self.connection.product, account)
			.await
	}

	/// `product_id`'s hard-subtree public key for host administration, or
	/// `None` while signed out. A resolution still running after `timeout` is dropped.
	pub async fn product_subtree_public_key_within(
		&self,
		product_id: &ProductId,
		timeout: Duration,
	) -> Result<Option<[u8; 32]>, AuthorityError> {
		self.accounts.product_subtree_public_key_within(product_id, timeout).await
	}

	/// Sign an RFC-0023 Merlin transcript with a product account.
	pub async fn sign_vrf(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: Served<HostAccountSignVrfRequest>,
	) -> Result<VrfSignature, AuthorityError> {
		self.accounts.sign_vrf(session, cx, &self.connection, request).await
	}

	/// Sign a SCALE transaction payload for a product account.
	pub async fn sign_payload(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: SignPayloadAuthorityRequest,
	) -> Result<HostSignPayloadResponse, AuthorityError> {
		self.accounts.sign_payload(session, cx, &self.connection, request).await
	}

	/// Sign arbitrary bytes for a product account.
	pub async fn sign_raw(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: SignRawAuthorityRequest,
		watermarked: bool,
	) -> Result<HostSignPayloadResponse, AuthorityError> {
		self.accounts
			.sign_raw(session, cx, &self.connection, request, watermarked)
			.await
	}

	/// Build a transaction for a product account.
	pub async fn create_transaction(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: CreateTransactionAuthorityRequest,
	) -> Result<HostCreateTransactionResponse, AuthorityError> {
		self.accounts.create_transaction(session, cx, &self.connection, request).await
	}

	/// Confirm a call the product hands over for `origin`.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn confirm_product_call(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		origin: &ProductAccountId,
		call: &ProductCallDescription<'_>,
	) -> Result<(), AuthorityError> {
		self.accounts
			.confirm_product_call(session, cx, &self.connection, origin, call)
			.await
	}

	/// Derive a contextual alias for an explicit registered ring-VRF key.
	pub async fn account_alias(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: Served<HostAccountGetAliasRequest>,
	) -> Result<HostAccountGetAliasResponse, RingVrfError> {
		self.accounts
			.account_alias(session, cx, &self.connection.product, request)
			.await
	}

	/// Submit the user's Honour vote or clear for this product.
	pub async fn honour(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		operation: HonourOperation,
	) -> Result<(), HonourError> {
		self.accounts.honour(session, cx, &self.connection, operation).await
	}

	/// The status of this product's latest Honour vote or clear on a subject.
	pub async fn honour_status(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		query: HonourStatusQuery,
	) -> HonourStatusResponse {
		self.accounts.honour_status(session, cx, &self.connection, query).await
	}

	/// Create a ring-VRF proof bound to a context and message.
	pub async fn create_proof(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: Served<HostAccountCreateProofRequest>,
	) -> Result<HostAccountCreateProofResponse, RingVrfError> {
		self.accounts.create_proof(session, cx, &self.connection.product, request).await
	}

	/// Register a ring-VRF key owned by this product.
	pub async fn register_ring_vrf_key(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: HostAccountRegisterRingVrfKeyRequest,
	) -> Result<HostAccountRegisterRingVrfKeyResponse, RingVrfError> {
		self.accounts
			.register_ring_vrf_key(session, cx, &self.connection.product, request)
			.await
	}

	/// List registered ring-VRF keys.
	pub async fn list_ring_vrf_keys(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: Served<HostAccountListRingVrfKeysRequest>,
	) -> Result<HostAccountListRingVrfKeysResponse, RingVrfError> {
		self.accounts
			.list_ring_vrf_keys(session, cx, &self.connection.product, request)
			.await
	}

	/// Sign bytes directly with a registered ring-VRF key.
	pub async fn ring_vrf_sign(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		request: Served<HostAccountRingVrfSignRequest>,
	) -> Result<HostAccountRingVrfSignResponse, RingVrfError> {
		self.accounts
			.ring_vrf_sign(session, cx, &self.connection.product, request)
			.await
	}

	/// Whether this product's pending operation survived wallet and product
	/// resets since `revision` was read.
	pub fn grant_is_current(&self, session: &AuthoritySession, revision: u64) -> bool {
		self.accounts
			.grant_is_current(session, revision, &self.connection.product.product_id)
	}

	/// Allocate resources for this product that the user confirmed under `revision`.
	pub async fn allocate_confirmed_resources(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		revision: u64,
		request: HostRequestResourceAllocationRequest,
	) -> Result<HostRequestResourceAllocationResponse, AuthorityError> {
		self.accounts
			.allocate_confirmed_resources(cx, session, revision, &self.connection.product, request)
			.await
	}

	/// Statement-store allowance key material for this product.
	pub async fn statement_store_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
	) -> Result<StatementStoreAllowanceKey, AuthorityError> {
		self.accounts
			.statement_store_allowance_key(cx, session, &self.connection.product)
			.await
	}

	/// Forget this product's kept Statement Store key if it is still `public_key`.
	pub fn forget_statement_store_allowance_key(&self, public_key: [u8; 32]) {
		self.accounts
			.forget_statement_store_allowance_key(&self.connection.product.product_id, public_key);
	}

	/// Whether preimage submissions stay in the core instead of reaching Bulletin.
	#[cfg(feature = "test-host")]
	pub fn submits_preimages_locally(&self) -> bool {
		self.accounts.resource_controls().submits_preimages_locally()
	}

	/// Bulletin allowance key material for this product.
	pub async fn bulletin_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
	) -> Result<BulletinAllowanceKey, AuthorityError> {
		self.accounts
			.bulletin_allowance_key(cx, session, &self.connection.product)
			.await
	}

	/// Replace this product's Bulletin key after a submission was refused.
	pub async fn refresh_bulletin_allowance_key(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
	) -> Result<BulletinAllowanceKey, AuthorityError> {
		self.accounts
			.refresh_bulletin_allowance_key(cx, session, &self.connection.product)
			.await
	}

	/// Sign exact statement-store proof bytes with a product account.
	pub async fn sign_statement_store_product_payload(
		&self,
		session: &AuthoritySession,
		cx: &CallContext,
		account: Served<ProductAccountId>,
		payload: Vec<u8>,
	) -> Result<[u8; 64], AuthorityError> {
		self.accounts
			.sign_statement_store_product_payload(session, cx, &self.connection, account, payload)
			.await
	}

	/// Derive entropy scoped to this product.
	pub fn derive_entropy(
		&self,
		session: &AuthoritySession,
		context: &[u8],
	) -> Result<[u8; 32], AuthorityError> {
		self.accounts
			.derive_entropy(session, &self.connection.product.product_id, context)
	}

	/// This product's handle key, alike on every host of the user.
	pub fn contact_handle_key(
		&self,
		session: &AuthoritySession,
	) -> Result<ContactHandleKey, AuthorityError> {
		self.accounts.contact_handle_key(session, &self.connection.product.product_id)
	}
}
