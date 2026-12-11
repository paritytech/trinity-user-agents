//! A signing host shared by its product executions.

use std::sync::Arc;

use crate::{
	Bytes32, ProductId, ProductIdError, SigningHost,
	host_logic::root_entropy::RootEntropy,
	platform::{
		PermissionAuthorizationRequest, PermissionAuthorizationStatus, StackRefresh, StackStatus,
	},
};

use super::{
	HostCallbacks, HostRejection, NativeRuntimeConfigError, ProductContext,
	host_events::HostEvents,
	host_runtime::{HostCapabilities, HostConfiguration, HostBinding, HostRuntimeSetup},
	product_execution::{ProductCallbacks, ProductDebugObserver, ProductExecution},
	worker_claim::NativeWorkerClaim,
};

/// A long-lived signing host owning its local account-authority session.
///
/// Product executions share its platform services, stack and session state.
#[derive(uniffi::Object)]
pub struct SigningHostRuntime {
	host: HostBinding<SigningHost>,
}

#[uniffi::export]
impl SigningHostRuntime {
	/// Build a signing host after loading its persisted stack record.
	///
	/// Rejects invalid host or stack configuration and an unavailable executor.
	#[uniffi::constructor]
	pub async fn create(
		callbacks: Arc<dyn HostCallbacks>,
		events: Arc<HostEvents>,
		capabilities: HostCapabilities,
		config: HostConfiguration,
	) -> Result<Arc<Self>, NativeRuntimeConfigError> {
		let setup = HostRuntimeSetup::new(callbacks, events, capabilities, config).await?;
		let runtime = setup.signing_runtime()?;
		Ok(Arc::new(Self { host: HostBinding::new(runtime, setup, None) }))
	}

	/// Read the stack status, absent for a directly configured test stack.
	pub fn stack_status(&self) -> Option<StackStatus> {
		self.host.stack_refresh.as_ref().map(StackRefresh::status)
	}

	/// Request a descriptor refresh when this host has a stack-fetch callback.
	///
	/// Returns immediately; status changes arrive through the stack callback.
	pub fn refresh_stack(&self) {
		if let Some(refresh) = &self.host.stack_refresh {
			refresh.refresh_now();
		}
	}

	/// Open a product connection using this host's session and platform services.
	///
	/// Rejects a product the stack does not serve.
	pub fn product_runtime(
		&self,
		product: ProductContext,
		callbacks: Arc<dyn ProductCallbacks>,
		debug_observer: Option<Arc<dyn ProductDebugObserver>>,
	) -> Result<Arc<ProductExecution>, NativeRuntimeConfigError> {
		self.host.product_runtime(product, callbacks, debug_observer)
	}

	/// Disconnect the active local signing session.
	pub async fn disconnect_session(&self) {
		self.host.runtime.disconnect_session().await;
	}

	/// Read a product's authorization, including the OS gate for device permissions.
	///
	/// Reports host failures while reading permission state.
	pub async fn permission_authorization_status(
		&self,
		product_id: ProductId,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, HostRejection> {
		Ok(self.host.runtime.permission_authorization_status(&product_id, request).await?)
	}

	/// Read authorizations in request order, including device OS gates.
	///
	/// Reports host failures while reading permission state.
	pub async fn permission_authorization_statuses(
		&self,
		product_id: ProductId,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, HostRejection> {
		Ok(self.host.runtime.permission_authorization_statuses(&product_id, requests).await?)
	}

	/// Update a product's stored authorization.
	///
	/// Reports a host failure to persist the decision.
	pub async fn set_permission_authorization_status(
		&self,
		product_id: ProductId,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), HostRejection> {
		Ok(self
			.host
			.runtime
			.set_permission_authorization_status(&product_id, request, status)
			.await?)
	}

	/// Revoke one product's capabilities and clear its persisted product values.
	///
	/// Keeps the shared session and other products. Reports storage failures.
	pub async fn clear_product_state(&self, product_id: ProductId) -> Result<(), HostRejection> {
		Ok(self.host.runtime.clear_product_state(&product_id).await?)
	}

	/// Normalize a product name under the stack's served namespace.
	///
	/// Rejects invalid product names and names the stack does not serve.
	pub fn parse_product_id(&self, name: String) -> Result<ProductId, HostRejection> {
		let product_id: ProductId = name.parse().map_err(|error: ProductIdError| {
			HostRejection::Rejected { reason: error.to_string() }
		})?;
		self.host.runtime
			.stack()
			.served_id(&product_id)
			.map_err(|error| HostRejection::Rejected { reason: error.to_string() })
	}

	/// Hold a worker until the returned claim is released or dropped.
	///
	/// Returns no claim when the stack does not serve this product.
	pub fn claim_worker(&self, product_id: ProductId) -> Option<Arc<NativeWorkerClaim>> {
		self.host.runtime
			.hold_worker(&product_id)
			.map(|reference| NativeWorkerClaim::new(Some(reference)))
	}

	/// Report an unrequested worker exit so remaining demand can restart it.
	pub fn worker_exited(&self, product_id: ProductId) {
		self.host.runtime.worker_exited(&product_id);
	}

	/// Whether this product receives remote permissions without prompting.
	///
	/// Trust is limited to products served by this stack and its listed providers.
	#[must_use]
	pub fn has_trusted_remote_permissions(&self, product_id: ProductId) -> bool {
		self.host.runtime.has_trusted_remote_permissions(&product_id)
	}

	/// Derive a product subtree key from the active signing session.
	///
	/// An inactive session returns no key; an unserved product is rejected.
	pub fn product_subtree_public_key(
		&self,
		product_id: ProductId,
	) -> Result<Option<Bytes32>, HostRejection> {
		Ok(self.host.runtime.product_subtree_public_key(&product_id)?)
	}

	/// Activate a local signing session from BIP-39 entropy.
	///
	/// Resolves after the session becomes active, or rejects invalid entropy.
	pub async fn activate_local_session(&self, secret: Vec<u8>) -> Result<(), HostRejection> {
		Ok(self.host.runtime.activate_local_session(RootEntropy::new(secret)).await?)
	}

	/// Activate a local signing session with known identity metadata.
	///
	/// Resolves after the session becomes active, or rejects invalid entropy.
	pub async fn activate_local_session_with_identity(
		&self,
		secret: Vec<u8>,
		lite_username: Option<String>,
	) -> Result<(), HostRejection> {
		Ok(self
			.host
			.runtime
			.activate_local_session_with_identity(RootEntropy::new(secret), lite_username)
			.await?)
	}
}

#[cfg(feature = "test-host")]
#[uniffi::export]
impl SigningHostRuntime {
	/// Keep preimage submissions local when a test host supplies off-chain allowances.
	///
	/// Refused allowances still refuse the submission.
	pub fn set_submit_preimages_locally(&self, local: bool) {
		self.host.runtime.set_submit_preimages_locally(local);
	}

	/// Let a test host grant allowances without allocating them on chain.
	///
	/// Preimages remain local because these allowances have no chain authorization.
	pub fn set_grant_allowances_unchecked(&self, granted: bool) {
		self.host.runtime.set_grant_allowances_unchecked(granted);
	}

	/// Replace the resource tags a test host refuses during allocation.
	///
	/// Each tag is an `AllocatableResource` variant name and covers every index.
	pub fn set_withheld_resources(&self, tags: Vec<String>) {
		self.host.runtime.set_withheld_resources(tags);
	}
}

#[cfg(not(target_arch = "wasm32"))]
mod native;

#[cfg(not(target_arch = "wasm32"))]
pub use native::{BalanceFeed, HostStorage, NativeAnnouncedPairing, NativePairingError, PaymentFeed, PersistentHost, TopUpFeed, open_persistent_host, parse_pairing_deeplink};
