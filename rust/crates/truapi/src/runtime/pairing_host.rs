//! Pairing role: product calls reach a wallet on a paired phone.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use super::{
	HostAccounts, HostRole, HostSession, RemoteAccountHolder,
	authority::{
		AuthoritySession, PaymentTopUpAuthorityError, ProductDeviceChatAuthorityError,
		ProductDeviceChatAuthorityRequest, WalletServices,
	},
	host_grants::{GrantBarrier, HostGrantStore},
	membership::MembershipProver,
	product_consent::ProductConsent,
	remote_account_holder::forward,
	ring_vrf_registry::RingVrfRegistryStore,
	services::RuntimeServices,
	sso_request_service::{PairedSessionOwner, SsoRequestService},
};
use crate::{
	host_internal::sso_messages::{
		PaymentTopUpRequest, ProductRequest, SsoProductDeviceChatOperation,
	},
	host_logic::session::{SessionInfo, SessionState},
	platform::{PairingHostConfig, ProductId},
};
use truapi::{CallContext, latest};

/// The paired session's kept grants and Allow once answers, as the session
/// service changes them.
struct PairedGrants {
	grants: Arc<HostGrantStore>,
	consent: Arc<ProductConsent>,
}

#[async_trait::async_trait]
impl PairedSessionOwner for PairedGrants {
	async fn write_barrier(&self) -> GrantBarrier {
		self.grants.barrier().await
	}

	fn session_ended(&self, previous: Option<&SessionInfo>, revoked: bool) {
		self.grants.session_ended(previous, revoked);
		self.consent.forget_allowed_once();
	}

	fn begin_cleanup(&self, barrier: &GrantBarrier) -> bool {
		self.grants.persistence_under(barrier).begin_cleanup()
	}

	async fn finish_cleanup(&self, barrier: &GrantBarrier) -> Result<(), String> {
		self.grants.persistence_under(barrier).drain_cleanup().await
	}

	async fn prepare_session(
		&self,
		barrier: &GrantBarrier,
		previous: Option<&SessionInfo>,
		next: &SessionInfo,
	) {
		self.grants.persistence_under(barrier).prepare_session(previous, next).await;
	}
}

/// A host that reaches the user's wallet over a paired SSO session.
///
/// Construct its [`HostRuntime`](crate::HostRuntime) with
/// `HostRuntime::<PairingHost>::new`.
pub struct PairingHost {
	accounts: Arc<HostAccounts<RemoteAccountHolder>>,
	/// The paired session, selected and served by [`SsoRequestService`].
	session: Arc<SsoRequestService>,
}

impl HostRole for PairingHost {
	type Holder = RemoteAccountHolder;

	fn accounts(&self) -> &Arc<HostAccounts<Self::Holder>> {
		&self.accounts
	}

	fn host_session(self: &Arc<Self>) -> Arc<dyn HostSession> {
		self.session.clone()
	}
}

impl PairingHost {
	/// Bind account calls to a paired session whose changes reach the host
	/// accounts that keep its grants.
	pub fn new(services: Arc<RuntimeServices>, host_config: PairingHostConfig) -> Arc<Self> {
		let platform = services.platform.clone();
		let session_state = SessionState::new_awaiting_restore();
		let consent = Arc::new(ProductConsent::new(
			platform.clone(),
			services.permissions.clone(),
			services.stack().clone(),
		));
		let grants = Arc::new(HostGrantStore::new(
			platform.clone(),
			services.stack().run(),
			RemoteAccountHolder::GRANT_KEEPING,
			session_state.clone(),
		));
		let session = SsoRequestService::new(
			services.clone(),
			host_config,
			session_state,
			Arc::new(PairedGrants { grants: grants.clone(), consent: consent.clone() }),
		);
		let ring_vrf_registry = RingVrfRegistryStore::new(platform, services.stack());
		let accounts = Arc::new(HostAccounts::new(
			services.clone(),
			Arc::new(RemoteAccountHolder::new(
				session.clone(),
				ring_vrf_registry.clone(),
				services.spawner.clone(),
			)),
			grants,
			MembershipProver::over_chain(&services.chain),
			ring_vrf_registry,
			consent,
			#[cfg(feature = "test-host")]
			Arc::default(),
		));
		// The accounts' own holder keeps the session alive, so these services
		// last as long as the accounts do, without a cycle back to them.
		let wallet_services: Arc<dyn WalletServices> = session.clone();
		accounts.install_wallet_services(Arc::downgrade(&wallet_services));
		Arc::new(Self { accounts, session })
	}

	/// The paired session: login, replacement and disconnection.
	pub fn session(&self) -> &Arc<SsoRequestService> {
		&self.session
	}

	/// Disconnect and discard pairing bootstrap material so the next login
	/// generates a new device keypair and topic.
	pub async fn logout_and_reset_pairing(&self) -> Result<(), String> {
		self.session.disconnect().await;
		self.accounts.forget_auto_signing_keys().await.map_err(|reason| {
			format!("session disconnected, but AutoSigning reset failed: {reason}")
		})?;
		self.session.forget_pairing_identity().await
	}

	/// Clear one product's grants and Allow once answers, keeping the session and other products.
	pub async fn clear_product_state(&self, product_id: &ProductId) -> Result<(), String> {
		self.accounts.clear_product_state(product_id).await
	}
}

/// Chat and top-up run on the paired wallet; the paired session forwards them
/// and the host keeps no Chat state of its own.
#[async_trait::async_trait]
impl WalletServices for SsoRequestService {
	async fn refresh_session_identity(&self) -> Result<Option<AuthoritySession>, String> {
		self.refresh_current_session_identity().await
	}

	async fn product_device_chat(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		request: ProductDeviceChatAuthorityRequest,
	) -> Result<latest::HostProductDeviceChatResponse, ProductDeviceChatAuthorityError> {
		let request = ProductRequest {
			calling_product_id: request.calling_product_id,
			payload: SsoProductDeviceChatOperation::V3(request.operation),
		};
		let truapi::versioned::account::HostProductDeviceChatResponse::V2(response) =
			forward(self, cx, session, request).await?.map_err(|error| {
				let truapi::versioned::account::HostProductDeviceChatError::V1(error) = error;
				ProductDeviceChatAuthorityError::Domain(error)
			})?;
		Ok(response)
	}

	async fn payment_top_up(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		request: PaymentTopUpRequest,
	) -> Result<(), PaymentTopUpAuthorityError> {
		forward(self, cx, session, request)
			.await?
			.map_err(|error| PaymentTopUpAuthorityError::Domain(error.0))
	}
}
