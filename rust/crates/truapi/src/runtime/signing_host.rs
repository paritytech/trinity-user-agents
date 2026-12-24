//! Native wallet lifecycle, shared host accounts and incoming SSO.
//!
//! Wallet replacement and retained grants use the same lifecycle guard.
mod local_activation;
pub mod ring_vrf;
mod wallet_account_holder;

use std::sync::{Arc, Mutex};

use super::native_chat::{NativeChatContext, NativeChatRegistry};
pub use crate::runtime::statement_allowance::inspection::WalletAllowanceSnapshot;
pub use local_activation::LocalActivation;
#[cfg(not(target_arch = "wasm32"))]
use wallet_account_holder::StatementRenewalError;
#[cfg(not(target_arch = "wasm32"))]
pub use wallet_account_holder::TrackedStatementRenewalTarget;
pub use wallet_account_holder::{
	LocalIdentity, LocalIdentityContext, StatementRenewalTarget, WalletAccountHolder,
};

#[cfg(not(target_arch = "wasm32"))]
use super::allowances::current_unix_secs;
use super::{
	AccountHolder, HostAccounts, HostRole, HostSession, RuntimeServices,
	authority::{
		AuthorityError, AuthoritySession, PaymentTopUpAuthorityError,
		ProductDeviceChatAuthorityError, ProductDeviceChatAuthorityRequest, WalletServices,
	},
	connected_session_ui_info, device_enc_public_key,
	host_grants::{HostGrantGuard, HostGrantStore},
	product_consent::ProductConsent,
	ring_vrf_registry::RingVrfRegistryStore,
	sso_responder_service::SsoResponderService,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::runtime::statement_allowance;
use crate::{
	BackgroundTask,
	chain::WatchedStorage,
	host_internal::sso_messages::{OnExistingAllowancePolicy, PaymentTopUpRequest, RingVrfError},
	host_logic::session::SessionState,
	runtime::{auth_state::AuthStateMachine, membership::MembershipProver},
};

/// The network suffix the unit tests configure their signing host for. `dot`
/// keeps the `peopl.dot` handles the RFC examples use meaningful; the
/// per-network behaviour has its own tests.
#[cfg(test)]
const TEST_NETWORK_SUFFIX: &str = "dot";

/// Fallback renewal tick delay when the system clock is unusable.
#[cfg(not(target_arch = "wasm32"))]
const CLOCK_FAILURE_TICK_DELAY: core::time::Duration = core::time::Duration::from_hours(1);

#[cfg(test)]
use crate::platform::Platform;
use crate::platform::{ProductContext, ProductId};
use truapi::{CallContext, CallError, latest, v01};

/// A host that holds the wallet locally and answers incoming SSO requests.
///
/// Construct its [`HostRuntime`](crate::HostRuntime) with
/// `HostRuntime::<SigningHost>::new`.
pub struct SigningHost {
	services: Arc<RuntimeServices>,
	wallet: Arc<WalletAccountHolder>,
	auth_state: AuthStateMachine,
	/// Product account policy and the grants kept for this wallet activation.
	accounts: Arc<HostAccounts<WalletAccountHolder>>,
	/// Wallet/network engine and product-scoped Host-only transport devices.
	native_chat: NativeChatRegistry,
	coinage_instance_id: Option<u32>,
	sso_responder: SsoResponderService,
	/// Storage the username lookup watches for gateway registrations.
	chain_storage: Arc<dyn WatchedStorage>,
	/// The username lookup of the local session last activated. Activating
	/// another, or clearing the session, stops it.
	username_lookup: Mutex<Option<BackgroundTask>>,
	#[cfg(not(target_arch = "wasm32"))]
	renewal_loop_started: std::sync::atomic::AtomicBool,
}

impl HostRole for SigningHost {
	type Holder = WalletAccountHolder;

	fn accounts(&self) -> &Arc<HostAccounts<Self::Holder>> {
		&self.accounts
	}

	fn host_session(self: &Arc<Self>) -> Arc<dyn HostSession> {
		self.clone()
	}
}

impl Drop for SigningHost {
	fn drop(&mut self) {
		self.clear_local_session();
	}
}

impl SigningHost {
	/// Build a locked signing host for the stack `services` runs, serving
	/// `coinage_instance_id` as its trusted Coinage asset instance.
	pub fn new(services: Arc<RuntimeServices>, coinage_instance_id: Option<u32>) -> Arc<Self> {
		let membership = MembershipProver::over_chain(&services.chain);
		let chain_storage = Arc::new(services.chain.clone());
		Self::with_chain_readers(services, membership, chain_storage, coinage_instance_id)
	}

	fn with_chain_readers(
		services: Arc<RuntimeServices>,
		membership: MembershipProver,
		chain_storage: Arc<dyn WatchedStorage>,
		coinage_instance_id: Option<u32>,
	) -> Arc<Self> {
		let platform = services.platform.clone();
		let ring_vrf_registry = RingVrfRegistryStore::new(platform.clone(), services.stack());
		let consent = Arc::new(ProductConsent::new(
			platform.clone(),
			services.permissions.clone(),
			services.stack().clone(),
		));
		let wallet = WalletAccountHolder::new(
			services.clone(),
			consent.clone(),
			membership.clone(),
			ring_vrf_registry.clone(),
		);
		let accounts = Arc::new(HostAccounts::new(
			services.clone(),
			wallet.clone(),
			Arc::new(HostGrantStore::new(
				platform.clone(),
				services.stack().run(),
				WalletAccountHolder::GRANT_KEEPING,
				wallet.session_state(),
			)),
			membership,
			ring_vrf_registry,
			consent.clone(),
			#[cfg(feature = "test-host")]
			wallet.resource_controls().clone(),
		));
		let host = Arc::new(Self {
			services: services.clone(),
			sso_responder: SsoResponderService::new(
				services,
				wallet.clone(),
				accounts.clone(),
				consent,
			),
			auth_state: AuthStateMachine::new(platform),
			accounts,
			wallet,
			native_chat: NativeChatRegistry::default(),
			coinage_instance_id,
			chain_storage,
			username_lookup: Mutex::new(None),
			#[cfg(not(target_arch = "wasm32"))]
			renewal_loop_started: std::sync::atomic::AtomicBool::new(false),
		});
		let wallet_services: Arc<dyn WalletServices> = host.clone();
		host.accounts.install_wallet_services(Arc::downgrade(&wallet_services));
		host
	}

	/// Answer resource allocation as granted without performing it in test hosts.
	#[cfg(feature = "test-host")]
	pub fn set_grant_allowances_unchecked(&self, granted: bool) {
		self.wallet.resource_controls().set_grant_allowances_unchecked(granted);
	}

	/// Replace resource tags refused by this test host.
	#[cfg(feature = "test-host")]
	pub fn set_withheld_resources(&self, tags: Vec<String>) {
		self.wallet.resource_controls().set_withheld_resources(tags);
	}

	/// A host over `services` whose ring proofs go through `membership`.
	#[cfg(test)]
	pub fn with_services_and_membership(
		services: Arc<RuntimeServices>,
		membership: MembershipProver,
	) -> Arc<Self> {
		let chain_storage = Arc::new(services.chain.clone());
		Self::with_chain_readers(services, membership, chain_storage, None)
	}

	/// A host on the test stack whose ring proofs go through `membership`.
	#[cfg(test)]
	fn on_test_stack_with_membership(
		platform: Arc<dyn Platform>,
		membership: MembershipProver,
	) -> Arc<Self> {
		let services = RuntimeServices::new(
			platform,
			crate::platform::HostInfo {
				name: "Polkadot Mobile".to_string(),
				icon: None,
				version: None,
				platform: truapi::latest::HostPlatform::Unknown,
			},
			crate::test_support::test_stack(TEST_NETWORK_SUFFIX, [0; 32], [0xbb; 32], [0xcc; 32]),
			crate::Spawner::for_test(),
		);
		Self::with_services_and_membership(services, membership)
	}

	/// Incoming SSO for this host's wallet, answered by its runtime.
	pub fn sso_responder(&self) -> &SsoResponderService {
		&self.sso_responder
	}

	/// This install's X25519 encryption secret, the key behind
	/// `SessionUiInfo::device_enc_public_key`.
	///
	/// Generated and persisted on first read unless the host adopted one.
	pub async fn device_encryption_secret(&self) -> Result<[u8; 32], String> {
		self.wallet.encryption_secret().await
	}

	/// Make `secret` this install's X25519 encryption secret, for a host that
	/// announced a key of its own before the core kept one.
	///
	/// Refused while a wallet session is active, because its
	/// `AuthState::Connected` already names the stored key.
	pub async fn adopt_device_encryption_secret(&self, secret: [u8; 32]) -> Result<(), String> {
		if self.wallet.session_state().current().is_some() {
			return Err("the device encryption key cannot change while a wallet session is active"
				.to_string());
		}
		self.wallet.adopt_encryption_secret(secret).await
	}

	/// Make `secret` this install's X25519 encryption secret while a wallet
	/// session may be active, for an install that takes over the device key of
	/// the install it replaces in a device transfer.
	///
	/// An active session's `AuthState::Connected` is announced again with the
	/// new public key. Hosts that paired with this install before keep the
	/// public key their pairing answer named. Fails when the host storage write
	/// fails, and the previous key then stays in effect.
	pub async fn replace_device_encryption_secret(&self, secret: [u8; 32]) -> Result<(), String> {
		self.wallet.adopt_encryption_secret(secret).await?;
		if let Some(session) = self.wallet.session_state().current() {
			self.auth_state.connected(&connected_session_ui_info(
				&session,
				Some(device_enc_public_key(secret)),
			));
		}
		Ok(())
	}

	/// The active local identity and the activation it belongs to.
	pub fn local_identity_context(&self) -> Result<LocalIdentityContext, latest::GenericError> {
		self.wallet.local_identity_context()
	}

	/// Fail unless `activation_id` is still the active local activation.
	pub fn check_identity_activation(
		&self,
		activation_id: &str,
	) -> Result<(), latest::GenericError> {
		self.wallet.check_identity_activation(activation_id)
	}

	/// Sign the identity backend's auth challenge as the active identity.
	pub fn local_identity_auth_proof(
		&self,
		activation_id: &str,
		challenge: &[u8],
	) -> Result<Vec<u8>, latest::GenericError> {
		self.wallet.local_identity_auth_proof(activation_id, challenge)
	}

	/// The identity backend's Lite registration body for the active identity.
	pub async fn local_lite_registration_body(
		&self,
		activation_id: &str,
		username_base: &str,
		verifier: [u8; 32],
	) -> Result<String, latest::GenericError> {
		self.wallet
			.local_lite_registration_body(activation_id, username_base, verifier)
			.await
	}

	/// Read the active identity's dotNS usernames again and report them.
	pub async fn refresh_local_identity(
		&self,
		activation_id: &str,
	) -> Result<LocalIdentity, latest::GenericError> {
		let identity = self.wallet.refresh_local_identity(activation_id).await?;
		if let Some(session) = self.wallet.session_state().current() {
			let device_enc_public_key = self
				.wallet
				.device_encryption_secret()
				.await
				.map_err(|error| latest::GenericError { reason: error.to_string() })?
				.map(device_enc_public_key);
			self.auth_state
				.connected(&connected_session_ui_info(&session, device_enc_public_key));
		}
		Ok(identity)
	}

	/// Read finalized allowance state for this activation; never allocate or sign.
	pub async fn get_wallet_allowance_snapshot(
		&self,
		activation_id: &str,
		product_ids: Vec<String>,
	) -> Result<WalletAllowanceSnapshot, latest::GenericError> {
		self.wallet.get_wallet_allowance_snapshot(activation_id, product_ids).await
	}

	/// Clear one product's grants, Allow once answers and background renewal.
	///
	/// The wallet session and other products' grants are kept.
	pub async fn clear_product_state(&self, product_id: &ProductId) -> Result<(), AuthorityError> {
		{
			let _permissions = self.services.permissions.invalidate_pending(Some(product_id)).await;
			self.accounts.forget_product(product_id);
			self.wallet.revoke_product(product_id);
		}
		// After the revision bump, so an allocation still in flight either
		// records its target before this removes it or is refused.
		self.wallet.untrack_product_renewal(product_id).await.map_err(|error| {
			AuthorityError::Unavailable {
				reason: format!("product renewal could not be stopped: {error}"),
			}
		})?;
		if let Some(session) = self.wallet.current_session() {
			let context = self.native_chat_context(&session).map_err(|error| {
				AuthorityError::Unavailable {
					reason: format!("native Chat product state unavailable: {error:?}"),
				}
			})?;
			self.native_chat.forget_product(&context, product_id).await.map_err(|_| {
				AuthorityError::Unavailable {
					reason: "native Chat product state could not be cleared".into(),
				}
			})?;
		}
		Ok(())
	}

	/// The product's hard-subtree public key under the active wallet, or
	/// `None` while the wallet is locked.
	pub fn product_subtree_public_key(
		&self,
		product_id: &ProductId,
	) -> Result<Option<[u8; 32]>, AuthorityError> {
		self.wallet.derive_subtree_public_key(product_id)
	}

	fn clear_local_session(&self) {
		let mut username_lookup =
			self.username_lookup.lock().expect("username lookup mutex poisoned");
		username_lookup.take();
		self.change_activation(|| self.wallet.clear());
	}

	/// Forget this activation's grants and Allow once answers, then make
	/// `change` before any grant can be used again, and restart native Chat
	/// on the wallet that is active afterwards.
	fn change_activation<T>(&self, change: impl FnOnce() -> T) -> T {
		let changed = self.accounts.change_activation(|| {
			self.services.contacts_session_changed();
			change()
		});
		self.native_chat.release();
		if let Some(session) = self.wallet.current_session() &&
			let Ok(context) = self.native_chat_context(&session)
		{
			self.native_chat.resume_wallet_recovery(context);
		}
		changed
	}

	fn hold_session(
		&self,
		session: &AuthoritySession,
	) -> Result<HostGrantGuard<'_>, AuthorityError> {
		let lifecycle = self.accounts.grants().lifecycle();
		self.wallet.require_current_session(session)?;
		Ok(lifecycle)
	}

	fn native_chat_context(
		&self,
		session: &AuthoritySession,
	) -> Result<NativeChatContext, ProductDeviceChatAuthorityError> {
		let entropy = self.wallet.native_chat_entropy(session)?;
		let wallet = Arc::downgrade(&self.wallet);
		let selected = session.clone();
		let session_valid = Arc::new(move || {
			wallet
				.upgrade()
				.is_some_and(|wallet| wallet.require_current_session(&selected).is_ok())
		});
		let grants = Arc::downgrade(self.accounts.grants());
		let owner = session.public_key;
		let chat_session_granted = Arc::new(move |product: &ProductId| {
			grants
				.upgrade()
				.is_some_and(|grants| grants.lifecycle().chat_session_granted(owner, product))
		});
		Ok(NativeChatContext {
			services: self.services.clone(),
			session: session.clone(),
			entropy,
			session_valid,
			chat_session_granted,
			network_suffix: self.wallet.network_suffix().to_string(),
			genesis_hash: self.services.people_chain_genesis_hash(),
			coinage_instance_id: self.coinage_instance_id,
		})
	}

	fn native_chat_product_context(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<NativeChatContext, ProductDeviceChatAuthorityError> {
		let revision = self.hold_session(session)?.product_revision(product_id);
		let mut context = self.native_chat_context(session)?;
		let session_valid = context.session_valid.clone();
		let grants = Arc::downgrade(self.accounts.grants());
		let product_id = product_id.clone();
		context.session_valid = Arc::new(move || {
			session_valid() &&
				grants.upgrade().is_some_and(|grants| {
					grants.lifecycle().product_revision(&product_id) == revision
				})
		});
		Ok(context)
	}

	/// Read the current wallet's authenticated native Chat roster for the host shell.
	pub async fn get_native_chat_contacts(
		&self,
	) -> Result<super::NativeChatContactsSnapshot, v01::GenericError> {
		let session = self.wallet.current_session().ok_or_else(|| v01::GenericError {
			reason: "native Chat contacts require a local signing session".into(),
		})?;
		let context = self.native_chat_context(&session).map_err(|error| v01::GenericError {
			reason: format!("native Chat contacts unavailable: {error:?}"),
		})?;
		let snapshot = self.native_chat.contacts(&context).await.map_err(|error| {
			v01::GenericError { reason: format!("native Chat contacts unavailable: {error:?}") }
		})?;
		self.wallet
			.require_current_session(&session)
			.map_err(|error| v01::GenericError { reason: error.to_string() })?;
		Ok(snapshot)
	}

	/// Import an existing iOS Lite identity without replacing a registered key.
	pub(crate) async fn ensure_legacy_lite_person_provider(
		&self,
		people_chain_id: [u8; 32],
		owner: &ProductId,
	) -> Result<(), RingVrfError> {
		self.wallet.ensure_legacy_lite_person_provider(people_chain_id, owner).await
	}

	/// Fund a product account only when it does not already hold a full PGAS claim.
	pub(crate) async fn prewarm_smart_contract_allowance(
		&self,
		product_id: &ProductId,
		derivation_index: v01::DerivationIndex,
	) -> Result<(), AuthorityError> {
		let session = self.wallet.current_session().ok_or(AuthorityError::Disconnected)?;
		let call = truapi::CallContext::default();
		let allocation = self.wallet.product_allocation(&session, product_id, &call)?;
		self.wallet
			.allocate_smart_contract_allowance(
				allocation,
				derivation_index,
				OnExistingAllowancePolicy::Ignore,
				None,
				false,
			)
			.await
			.map_err(AuthorityError::from)
	}
}

#[async_trait::async_trait]
impl WalletServices for SigningHost {
	fn chat_session_granted(&self, session: &AuthoritySession, product_id: &ProductId) -> bool {
		self.hold_session(session)
			.is_ok_and(|grants| grants.chat_session_granted(session.public_key, product_id))
	}

	async fn refresh_session_identity(&self) -> Result<Option<AuthoritySession>, String> {
		let Ok(context) = self.local_identity_context() else {
			return Ok(None);
		};
		self.refresh_local_identity(&context.activation_id)
			.await
			.map_err(|error| error.reason)?;
		self.check_identity_activation(&context.activation_id)
			.map_err(|error| error.reason)?;
		Ok(self.wallet.current_session())
	}

	/// The revision bump first refuses any allocation for the product still in
	/// flight, so it cannot record the target again after this removes it.
	async fn statement_allowance_withdrawn(
		&self,
		product_id: &ProductId,
		derivation_index: Option<&truapi::latest::DerivationIndex>,
	) -> Result<(), AuthorityError> {
		self.wallet.revoke_product(product_id);
		self.wallet
			.untrack_product_allowance_renewal(product_id, derivation_index)
			.await
			.map_err(|error| AuthorityError::Unavailable {
				reason: format!("product renewal could not be stopped: {error}"),
			})
	}

	async fn product_device_chat(
		&self,
		_cx: &CallContext,
		session: &AuthoritySession,
		request: ProductDeviceChatAuthorityRequest,
	) -> Result<latest::HostProductDeviceChatResponse, ProductDeviceChatAuthorityError> {
		let context = self.native_chat_product_context(session, &request.calling_product_id)?;
		if request.session_consent {
			self.hold_session(session)?
				.grant_chat_session(session.public_key, &request.calling_product_id);
		}
		self.native_chat
			.execute(context, request.calling_product_id, request.operation)
			.await
			.map_err(ProductDeviceChatAuthorityError::Domain)
	}

	async fn payment_top_up(
		&self,
		_cx: &CallContext,
		session: &AuthoritySession,
		request: PaymentTopUpRequest,
	) -> Result<(), PaymentTopUpAuthorityError> {
		let product = request.calling_product_id.clone();
		let context =
			self.native_chat_product_context(session, &product)
				.map_err(|error| match error {
					ProductDeviceChatAuthorityError::Disconnected => AuthorityError::Disconnected,
					_ => AuthorityError::Unavailable {
						reason: "Wallet payment context unavailable".to_string(),
					},
				})?;
		let (_, payload) = request.into_parts();
		self.native_chat
			.top_up(context, product, payload)
			.await
			.map_err(PaymentTopUpAuthorityError::Domain)
	}

	fn profile_disclosure_changed(&self, session: &AuthoritySession) {
		if let Ok(context) = self.native_chat_context(session) {
			self.native_chat.relay_profile_disclosure(context);
		}
	}

	async fn contact_username(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		peer_identity: [u8; 32],
	) -> Option<String> {
		let context = self.native_chat_product_context(session, product_id).ok()?;
		self.native_chat.contact_username(&context, product_id, peer_identity).await
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl SigningHost {
	/// Start the periodic statement-store renewal loop. Idempotent.
	///
	/// The loop holds only a weak reference, so it exits when the host is dropped.
	pub fn start_statement_allowance_renewal(self: &Arc<Self>) {
		if self.renewal_loop_started.swap(true, std::sync::atomic::Ordering::SeqCst) {
			return;
		}
		let weak_host = Arc::downgrade(self);
		self.services.spawner.spawn(async move {
			loop {
				{
					let Some(host) = weak_host.upgrade() else {
						return;
					};
					host.wallet.renewal_tick().await;
				}
				let delay = match current_unix_secs() {
					Ok(now) => statement_allowance::renewal::next_tick_delay(now),
					Err(_) => CLOCK_FAILURE_TICK_DELAY,
				};
				futures_timer::Delay::new(delay).await;
			}
		});
	}

	/// Record statement accounts to keep renewed under the active wallet.
	pub async fn track_statement_renewal_targets(
		&self,
		targets: Vec<StatementRenewalTarget>,
	) -> Result<(), StatementRenewalError> {
		self.wallet.track_statement_renewal_targets(targets).await
	}

	/// Every statement account the renewal ledger tracks.
	pub async fn statement_renewal_targets(
		&self,
	) -> Result<Vec<TrackedStatementRenewalTarget>, StatementRenewalError> {
		self.wallet.statement_renewal_targets().await
	}

	/// A signer for the identity account of the active session.
	///
	/// For the writes a host makes itself as the identity, so it keeps no
	/// entropy once the session is active. Fails with `Disconnected` without
	/// an active session.
	pub fn identity_signer(
		&self,
	) -> Result<crate::host_internal::extrinsic::Sr25519Signer, AuthorityError> {
		self.wallet.identity_signer()
	}

	/// Root public key the active wallet records its ledger entries under.
	pub fn statement_renewal_owner_key(&self) -> Result<[u8; 32], StatementRenewalError> {
		self.wallet.statement_renewal_owner_key()
	}

	/// Stop renewing one statement account.
	pub async fn untrack_statement_renewal_account(
		&self,
		account_id: &[u8; 32],
	) -> Result<bool, StatementRenewalError> {
		self.wallet.untrack_statement_renewal_account(account_id).await
	}

	/// Run one renewal pass now.
	pub async fn renew_statement_allowances(
		&self,
	) -> Result<statement_allowance::renewal::StatementRenewalReport, StatementRenewalError> {
		self.wallet.renew_statement_allowances().await
	}

	/// The most recent pass the renewal loop ran.
	///
	/// A direct call to [`Self::renew_statement_allowances`] returns its own
	/// report, so only the loop needs somewhere to leave one.
	pub fn last_statement_renewal_report(
		&self,
	) -> Option<statement_allowance::renewal::StatementRenewalReport> {
		self.wallet.last_statement_renewal_report()
	}
}

#[async_trait::async_trait]
impl HostSession for SigningHost {
	/// Shared session holder for connection-status subscriptions.
	fn session_state(&self) -> Arc<SessionState> {
		self.wallet.session_state()
	}

	async fn request_login(
		&self,
		_product: &ProductContext,
	) -> Result<latest::HostRequestLoginResponse, CallError<latest::HostRequestLoginError>> {
		if let Some(session) = self.wallet.session_state().current() {
			let device_enc_public_key = self
				.wallet
				.device_encryption_secret()
				.await
				.map_err(|error| CallError::HostFailure { reason: error.to_string() })?
				.map(device_enc_public_key);
			self.auth_state
				.connected(&connected_session_ui_info(&session, device_enc_public_key));
			Ok(latest::HostRequestLoginResponse::AlreadyConnected)
		} else {
			// Wallet unlock and session activation are platform-owned.
			Ok(latest::HostRequestLoginResponse::Rejected)
		}
	}

	async fn disconnect(&self) {
		{
			let _permissions = self.services.permissions.invalidate_pending(None).await;
			self.clear_local_session();
		}
		self.auth_state.store_disconnected();
	}

	async fn primary_username(&self) -> Option<String> {
		self.wallet.current_session()?.primary_username().map(str::to_string)
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::nft::ItemKeyDeriver for SigningHost {
	fn derive_item_keys(
		&self,
		slots: &[crate::nft::ItemSlot],
	) -> Result<Vec<crate::nft::ItemKey>, AuthorityError> {
		self.wallet.item_keys(slots)
	}

	fn derive_item_key_range(
		&self,
		purse: crate::nft::PurseId,
		installation: crate::installation::InstallationId,
		indices: core::ops::Range<u32>,
	) -> Result<Vec<crate::nft::ItemKey>, AuthorityError> {
		self.wallet.item_key_range(purse, installation, indices)
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::installation_registry::DataStoreKeys for SigningHost {
	fn data_store_owner(&self) -> Result<[u8; 20], AuthorityError> {
		self.wallet.data_store_owner()
	}

	fn decrypt_installation_records(
		&self,
		records: &[Vec<u8>],
	) -> Result<std::collections::HashSet<crate::installation::InstallationId>, AuthorityError> {
		self.wallet.decrypt_installation_records(records)
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::nft::ItemSigner for SigningHost {
	fn item_signer(
		&self,
		slot: crate::nft::ItemSlot,
	) -> Result<crate::host_internal::extrinsic::Sr25519Signer, AuthorityError> {
		self.wallet.item_signer(slot)
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::product_transactions::ProductSigner for SigningHost {
	fn product_signer(
		&self,
		origin: &truapi::latest::ProductAccountId,
	) -> Result<crate::host_internal::extrinsic::Sr25519Signer, AuthorityError> {
		self.wallet.product_signer(origin)
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::nft::ItemSecrets for SigningHost {
	fn derive_item_secrets(
		&self,
		slots: &[crate::nft::ItemSlot],
	) -> Result<Vec<crate::nft::ItemSecret>, AuthorityError> {
		self.wallet.item_secrets(slots)
	}
}

#[cfg(not(target_arch = "wasm32"))]
#[async_trait::async_trait]
impl crate::pgas_claims::PgasClaimBuilder for SigningHost {
	async fn build_claim(
		&self,
		target: subxt::utils::AccountId32,
		excluded: &std::collections::BTreeSet<crate::pgas_claims::ClaimSlot>,
	) -> Result<crate::pgas_claims::BuiltClaim, crate::pgas_claims::ClaimBuildError> {
		Ok(self.wallet.build_pgas_claim(&target.0, excluded).await?)
	}
}

/// The user's chat key, until the team settles which key products publish
/// for `Static` cheques.
#[cfg(not(target_arch = "wasm32"))]
impl crate::nft_purse::StaticReceiveSecret for SigningHost {
	fn static_receive_secret(
		&self,
	) -> Result<crate::host_logic::x25519_seal::X25519PrivateKey, AuthorityError> {
		Ok(crate::host_logic::x25519_seal::X25519PrivateKey::from(
			self.wallet.identity_chat_private_key()?,
		))
	}
}

#[cfg(test)]
mod tests;
