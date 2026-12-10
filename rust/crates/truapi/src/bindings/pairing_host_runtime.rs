//! A pairing host shared by its product executions.

use std::sync::Arc;

use crate::{
	Bytes32, Bytes64, HostRuntime, PairingHost, ProductId, ProductIdError, Spawner,
	platform::{
		PermissionAuthorizationRequest, PermissionAuthorizationStatus, StackRefresh, StackStatus,
	},
};

use super::{
	HostCallbacks, HostRejection, NativeRuntimeConfigError, ProductExecutionConfig,
	host_events::HostEvents,
	host_runtime::{HostCapabilities, HostConfiguration, HostRuntimeSetup},
	product_execution::{ProductCallbacks, ProductDebugObserver, ProductExecution},
	worker_claim::NativeWorkerClaim,
};

/// A long-lived pairing host sharing one account-authority session.
///
/// Product executions share its platform services, stack and session state.
#[derive(uniffi::Object)]
pub struct PairingHostRuntime {
	runtime: HostRuntime<PairingHost>,
	stack_refresh: Option<StackRefresh>,
	spawner: Spawner,
}

#[uniffi::export]
impl PairingHostRuntime {
	/// Build a pairing host after loading its persisted stack record.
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
		let runtime = setup.pairing_runtime()?;
		setup.start_refresh();
		Ok(Arc::new(Self { runtime, stack_refresh: setup.stack_refresh, spawner: setup.spawner }))
	}

	/// Read the stack status, absent for a directly configured test stack.
	pub fn stack_status(&self) -> Option<StackStatus> {
		self.stack_refresh.as_ref().map(StackRefresh::status)
	}

	/// Request a descriptor refresh when this host has a stack-fetch callback.
	///
	/// Returns immediately; status changes arrive through the stack callback.
	pub fn refresh_stack(&self) {
		if let Some(refresh) = &self.stack_refresh {
			refresh.refresh_now();
		}
	}

	/// Open a product connection using this host's session and platform services.
	///
	/// Rejects a product the stack does not serve.
	pub fn product_runtime(
		&self,
		product: ProductExecutionConfig,
		callbacks: Arc<dyn ProductCallbacks>,
		debug_observer: Option<Arc<dyn ProductDebugObserver>>,
	) -> Result<Arc<ProductExecution>, NativeRuntimeConfigError> {
		ProductExecution::new(
			&self.runtime,
			product,
			callbacks,
			debug_observer,
			self.spawner.clone(),
		)
	}

	/// Disconnect the shared account-authority session.
	pub async fn disconnect_session(&self) {
		self.runtime.disconnect_session().await;
	}

	/// Cancel an in-flight pairing flow.
	pub fn cancel_pairing(&self) {
		self.runtime.cancel_pairing();
	}

	/// Read the session's X25519 chat secret, absent without an active session.
	pub fn session_chat_identity_key(&self) -> Option<Bytes32> {
		self.runtime.session_chat_identity_key()
	}

	/// Read the session's sr25519 statement secret, absent without an active session.
	pub fn device_statement_key(&self) -> Option<Bytes64> {
		self.runtime.device_statement_key()
	}

	/// Read the device's X25519 secret, absent before pairing.
	///
	/// Reports a failure to read the persisted key.
	pub async fn device_encryption_key(&self) -> Result<Option<Bytes32>, HostRejection> {
		Ok(self.runtime.device_encryption_key().await?)
	}

	/// Resolve a product subtree key from the cache, persisted slot or Account Holder.
	///
	/// `timeout_ms` bounds the remote wait. An inactive session returns no key;
	/// an unserved product or expired wait is rejected.
	pub async fn product_subtree_public_key(
		&self,
		product_id: ProductId,
		timeout_ms: Option<u32>,
	) -> Result<Option<Bytes32>, HostRejection> {
		Ok(self.runtime.product_subtree_public_key(&product_id, timeout_ms).await?)
	}

	/// Activate an external canonical session without writing it to core storage.
	///
	/// Resolves after product frames may use it, or rejects an invalid session.
	pub async fn activate_external_session(&self, blob: Vec<u8>) -> Result<(), HostRejection> {
		Ok(self.runtime.activate_external_session(&blob).await?)
	}

	/// Restore the persisted session, resolving only after it becomes active.
	///
	/// Reports invalid session data or storage failures.
	pub async fn activate_stored_session(&self) -> Result<(), HostRejection> {
		Ok(self.runtime.activate_stored_session().await?)
	}

	/// Notify the runtime that its persisted auth session may have changed.
	pub fn notify_session_store_changed(&self) {
		self.runtime.notify_session_store_changed();
	}

	/// Read a product's authorization, including the OS gate for device permissions.
	///
	/// Reports host failures while reading permission state.
	pub async fn permission_authorization_status(
		&self,
		product_id: ProductId,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, HostRejection> {
		Ok(self.runtime.permission_authorization_status(&product_id, request).await?)
	}

	/// Read authorizations in request order, including device OS gates.
	///
	/// Reports host failures while reading permission state.
	pub async fn permission_authorization_statuses(
		&self,
		product_id: ProductId,
		requests: Vec<PermissionAuthorizationRequest>,
	) -> Result<Vec<PermissionAuthorizationStatus>, HostRejection> {
		Ok(self.runtime.permission_authorization_statuses(&product_id, requests).await?)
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
			.runtime
			.set_permission_authorization_status(&product_id, request, status)
			.await?)
	}

	/// Revoke one product's capabilities and clear its persisted product values.
	///
	/// Keeps the shared session and other products. Reports storage failures.
	pub async fn clear_product_state(&self, product_id: ProductId) -> Result<(), HostRejection> {
		Ok(self.runtime.clear_product_state(&product_id).await?)
	}

	/// Clear the canonical paired-session state without notifying the peer.
	pub async fn reset_session_state(&self) {
		self.runtime.reset_session_state().await;
	}

	/// Normalize a product name under the stack's served namespace.
	///
	/// Rejects invalid product names and names the stack does not serve.
	pub fn parse_product_id(&self, name: String) -> Result<ProductId, HostRejection> {
		let product_id: ProductId = name.parse().map_err(|error: ProductIdError| {
			HostRejection::Rejected { reason: error.to_string() }
		})?;
		self.runtime
			.stack()
			.served_id(&product_id)
			.map_err(|error| HostRejection::Rejected { reason: error.to_string() })
	}

	/// Hold a worker until the returned claim is released or dropped.
	///
	/// Returns no claim when the stack does not serve this product.
	pub fn claim_worker(&self, product_id: ProductId) -> Option<Arc<NativeWorkerClaim>> {
		self.runtime
			.hold_worker(&product_id)
			.map(|reference| NativeWorkerClaim::new(Some(reference)))
	}

	/// Report an unrequested worker exit so remaining demand can restart it.
	pub fn worker_exited(&self, product_id: ProductId) {
		self.runtime.worker_exited(&product_id);
	}

	/// Whether this product receives remote permissions without prompting.
	///
	/// Trust is limited to products served by this stack and its listed providers.
	#[must_use]
	pub fn has_trusted_remote_permissions(&self, product_id: ProductId) -> bool {
		self.runtime.has_trusted_remote_permissions(&product_id)
	}
}

#[cfg(feature = "test-host")]
#[uniffi::export]
impl PairingHostRuntime {
	/// Keep preimage submissions local when a test host supplies off-chain allowances.
	///
	/// Refused allowances still refuse the submission.
	pub fn set_submit_preimages_locally(&self, local: bool) {
		self.runtime.set_submit_preimages_locally(local);
	}
}
