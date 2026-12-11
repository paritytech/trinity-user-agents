//! Product-facing resources capability adapters.

use tracing::instrument;
use truapi::{
	CallContext, CallError,
	api::{Entropy, ResourceAllocation},
	latest,
	versioned::{
		entropy::{HostDeriveEntropyError, HostDeriveEntropyRequest, HostDeriveEntropyResponse},
		resource_allocation::{
			HostRequestResourceAllocationError, HostRequestResourceAllocationRequest,
			HostRequestResourceAllocationResponse, HostResourceAllocationStateError,
			HostResourceAllocationStateRequest, HostResourceAllocationStateResponse,
		},
	},
};

use crate::runtime::{
	AccountHolder, ProductRuntimeHost, authority::AuthorityError, remote_authority_call,
	remote_authority_context, versioning::version,
};

#[async_trait::async_trait]
impl<H: AccountHolder> ResourceAllocation for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "resource_allocation.request"))]
	async fn request(
		&self,
		cx: &CallContext,
		request: HostRequestResourceAllocationRequest,
	) -> Result<HostRequestResourceAllocationResponse, CallError<HostRequestResourceAllocationError>>
	{
		version(request)
			.exec(|inner| async move {
				let session = self.accounts.current_session().ok_or_else(|| {
					CallError::Domain(latest::ResourceAllocationError::Unknown {
						reason: "No active session".to_string(),
					})
				})?;
				self.accounts.allocate_resources(cx, &session, inner).await.map_err(|error| {
					match error {
						AuthorityError::ConfirmationFailed(error) => CallError::HostFailure {
							reason: format!("resource allocation confirmation failed: {error:?}"),
						},
						error => CallError::Domain(latest::ResourceAllocationError::Unknown {
							reason: error.to_string(),
						}),
					}
				})
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "resource_allocation.state"))]
	async fn state(
		&self,
		cx: &CallContext,
		request: HostResourceAllocationStateRequest,
	) -> Result<HostResourceAllocationStateResponse, CallError<HostResourceAllocationStateError>> {
		version(request)
			.exec(|latest::HostResourceAllocationStateRequest { resources }| async move {
				let unknown = |reason: String| {
					CallError::Domain(latest::ResourceAllocationError::Unknown { reason })
				};
				let session = self
					.accounts
					.current_session()
					.ok_or_else(|| unknown("No active session".to_string()))?;
				let mut states = Vec::with_capacity(resources.len());
				for resource in resources {
					states.push(match resource {
						latest::ResourceKind::BulletinAllowance => {
							let cx = remote_authority_context(cx);
							let state = remote_authority_call(
								&cx,
								self.accounts.bulletin_state(&cx, &session),
							)
							.await
							.map_err(|error| unknown(error.to_string()))?;
							latest::ResourceState::BulletinAllowance(state)
						},
					});
				}
				Ok(latest::HostResourceAllocationStateResponse { states })
			})
			.await
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Entropy for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "entropy.derive"))]
	async fn derive(
		&self,
		_cx: &CallContext,
		request: HostDeriveEntropyRequest,
	) -> Result<HostDeriveEntropyResponse, CallError<HostDeriveEntropyError>> {
		version(request)
			.exec(|latest::HostDeriveEntropyRequest { context }| async move {
				let session = self.accounts.current_session().ok_or_else(|| {
					CallError::Domain(latest::HostDeriveEntropyError::Unknown {
						reason: "Not connected".to_string(),
					})
				})?;
				let entropy = self.accounts.derive_entropy(&session, &context).map_err(|err| {
					CallError::Domain(latest::HostDeriveEntropyError::Unknown {
						reason: err.to_string(),
					})
				})?;

				Ok(latest::HostDeriveEntropyResponse { entropy })
			})
			.await
	}
}
