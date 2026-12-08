//! Native wallet lifecycle, shared host accounts and incoming SSO.
//!
//! Wallet replacement and retained grants use the same lifecycle guard.

mod local_activation;
pub mod ring_vrf;
mod wallet_account_holder;

use std::sync::Arc;

pub use local_activation::LocalActivation;
#[cfg(not(target_arch = "wasm32"))]
use wallet_account_holder::StatementRenewalError;
#[cfg(not(target_arch = "wasm32"))]
pub use wallet_account_holder::TrackedStatementRenewalTarget;
pub use wallet_account_holder::{
	AllowanceAllocationError, BackupError, NotificationClaim, StatementAccountClaim,
	StatementRenewalTarget, WalletAccountHolder,
};

#[cfg(not(target_arch = "wasm32"))]
use super::allowances::current_unix_secs;
use super::{
	AccountHolder, HostAccounts, HostRole, HostSession, RuntimeServices, authority::AuthorityError,
	connected_session_ui_info, device_enc_public_key, host_grants::HostGrantStore,
	product_consent::ProductConsent, ring_vrf_registry::RingVrfRegistryStore,
	sso_responder_service::SsoResponderService,
};
use crate::{
	host_logic::session::SessionState,
	runtime::{auth_state::AuthStateMachine, statement_allowance},
};
use ring_vrf::{ChainRingResolver, RingResolver};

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
use truapi::{CallError, latest};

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
	sso_responder: SsoResponderService,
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

impl SigningHost {
	/// Build a locked signing host for the stack `services` runs.
	pub fn new(services: Arc<RuntimeServices>) -> Arc<Self> {
		let ring_resolver = ChainRingResolver::new(services.chain.clone());
		Self::with_ring_resolver(services, ring_resolver)
	}

	fn with_ring_resolver(
		services: Arc<RuntimeServices>,
		ring_resolver: Arc<dyn RingResolver>,
	) -> Arc<Self> {
		let platform = services.platform.clone();
		let ring_vrf_registry = RingVrfRegistryStore::new(platform.clone(), services.stack());
		let consent = Arc::new(ProductConsent::new(platform.clone(), services.stack().clone()));
		let wallet = WalletAccountHolder::new(
			services.clone(),
			consent.clone(),
			ring_resolver.clone(),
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
			ring_resolver,
			ring_vrf_registry,
			consent.clone(),
			#[cfg(feature = "test-host")]
			wallet.resource_controls().clone(),
		));
		Arc::new(Self {
			services: services.clone(),
			sso_responder: SsoResponderService::new(services, wallet.clone(), consent),
			auth_state: AuthStateMachine::new(platform),
			accounts,
			wallet,
			#[cfg(not(target_arch = "wasm32"))]
			renewal_loop_started: std::sync::atomic::AtomicBool::new(false),
		})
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

	#[cfg(test)]
	fn new_with_ring_resolver(
		platform: Arc<dyn Platform>,
		ring_resolver: Arc<dyn RingResolver>,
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
		Self::with_ring_resolver(services, ring_resolver)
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

	/// Clear one product's grants and Allow once answers.
	///
	/// The wallet session and other products' grants are kept.
	pub fn clear_product_state(&self, product_id: &ProductId) {
		self.accounts.forget_product(product_id);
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
		self.accounts.change_activation(|| self.wallet.clear());
	}
}

/// Host-only calls the web signing host makes for itself: statement-account
/// claims, its backup and the prototype field key binding. Products have no
/// call that reaches them.
impl SigningHost {
	fn active_session(&self) -> Result<super::authority::AuthoritySession, AuthorityError> {
		self.wallet.current_session().ok_or(AuthorityError::Disconnected)
	}

	/// Register `target` as a notification statement account for the current
	/// period under the active wallet session, or only validate the claim.
	pub async fn claim_notification_account(
		&self,
		target: [u8; 32],
		submission: statement_allowance::ClaimSubmission,
	) -> Result<NotificationClaim, AllowanceAllocationError> {
		let session = self.active_session()?;
		self.wallet.claim_notification_account(&session, target, submission).await
	}

	/// Give `product_id`'s own account at `Raw(index)` a Statement Store
	/// allowance slot for the current period under the active wallet session,
	/// or only validate the claim.
	pub async fn claim_product_statement_account(
		&self,
		product_id: &ProductId,
		index: [u8; 32],
		submission: statement_allowance::ClaimSubmission,
	) -> Result<StatementAccountClaim, AllowanceAllocationError> {
		let session = self.active_session()?;
		self.wallet
			.claim_product_statement_account(&session, product_id, index, submission)
			.await
	}

	/// The backup statement account's public key under the active wallet
	/// session.
	pub fn backup_account(&self) -> Result<[u8; 32], AllowanceAllocationError> {
		let session = self.active_session()?;
		self.wallet.backup_account(&session)
	}

	/// Give the backup statement account a general Statement Store slot for
	/// the current period under the active wallet session, or only validate
	/// the claim.
	pub async fn claim_backup_statement_account(
		&self,
		submission: statement_allowance::ClaimSubmission,
	) -> Result<StatementAccountClaim, AllowanceAllocationError> {
		let session = self.active_session()?;
		self.wallet.claim_backup_statement_account(&session, submission).await
	}

	/// Sign a backup pointer statement's unsigned signing payload as the
	/// backup statement account.
	pub fn sign_backup_pointer(&self, payload: &[u8]) -> Result<[u8; 64], BackupError> {
		let session = self.active_session()?;
		self.wallet.sign_backup_pointer(&session, payload)
	}

	/// PROTOTYPE. Sign a field key binding as `product_id`'s account at
	/// `Raw(index)` under the active wallet session; answers the account and
	/// the signature. See [`crate::host_logic::field_key_binding`].
	pub fn sign_field_key_binding(
		&self,
		product_id: &ProductId,
		index: [u8; 32],
		binding: &[u8; crate::host_logic::field_key_binding::FIELD_KEY_BINDING_LEN],
	) -> Result<([u8; 32], [u8; 64]), AuthorityError> {
		let session = self.active_session()?;
		self.wallet.sign_field_key_binding(&session, product_id, index, binding)
	}

	/// Store an encrypted backup snapshot on Bulletin under the backup
	/// Bulletin account, claiming long-term storage first when its
	/// authorization cannot hold it. Answers its preimage key once the store
	/// is in a block, and stores nothing for a session that ended meanwhile.
	pub async fn store_backup_blob(&self, value: &[u8]) -> Result<[u8; 32], BackupError> {
		#[cfg(not(target_arch = "wasm32"))]
		use std::time::Instant;
		#[cfg(target_arch = "wasm32")]
		use web_time::Instant;

		use crate::host_internal::bulletin::preimage_key;

		/// How long one snapshot may take to reach a Bulletin block.
		const STORE_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(300);

		let session = self.active_session()?;
		let size = u64::try_from(value.len()).expect("a slice length fits in u64");
		let allowance = self.wallet.allocate_backup_bulletin(&session, size).await?;
		#[cfg(feature = "test-host")]
		if self.wallet.resource_controls().submits_preimages_locally() {
			let key = preimage_key(value);
			self.services.keep_local_preimage(key, value.to_vec());
			return Ok(key);
		}
		// The allocation awaited the chain: store nothing for a session that ended.
		self.wallet.require_current_session(&session)?;
		self.services
			.bulletin
			.submit_preimage(
				&crate::CallContext::default(),
				Instant::now() + STORE_TIMEOUT,
				&allowance,
				value,
			)
			.await?;
		self.wallet.require_current_session(&session)?;
		Ok(preimage_key(value))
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
		self.clear_local_session();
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
