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
			HostRequestResourceAllocationResponse,
		},
	},
};

use crate::{
	host_internal::permissions::{authorization_key, authorization_status},
	platform::{PermissionAuthorizationRequest, PermissionAuthorizationStatus, ResourceAllocationReview, UserConfirmationReview},
	runtime::{
		AccountHolder, HostAccounts, ProductConnection, ProductRuntimeHost,
		authority::{AuthorityError, AuthoritySession}, authority_cancellation_error, until_cancelled, versioning::version,
	},
};

impl<H: AccountHolder> ProductRuntimeHost<H> {
	pub(in crate::runtime) async fn require_statement_store_allowance(
		&self, cx: &CallContext, session: &AuthoritySession, index: Option<latest::DerivationIndex>,
	) -> Result<(), String> {
		let resource = index.map_or(
			latest::AllocatableResource::StatementStoreAllowance,
			latest::AllocatableResource::ProductStatementStoreAllowance,
		);
		self.accounts.host_accounts()
			.review_statement_allowances(cx, session, &self.connection, &[resource], false)
			.await.map(|_| ()).map_err(|error| error.to_string())
	}

	pub(in crate::runtime) async fn check_statement_store_allowance(
		&self, cx: &CallContext, session: &AuthoritySession, derivation_index: Option<latest::DerivationIndex>,
	) -> Result<(), String> {
		let service = self.connection.permissions_service();
		let scope = service.scope();
		let revision = scope.revision();
		let request = PermissionAuthorizationRequest::StatementStoreAllowance { derivation_index };
		let status = until_cancelled(cx, service.authorization_status(&request)).await
			.map_err(|error| error.to_string())?.map_err(|error| error.reason)?;
		self.accounts.holder().require_product_session(session, self.connection.product_id())
			.map_err(|error| error.to_string())?;
		scope.require_revision(revision).map_err(|error| error.reason)?;
		if status != PermissionAuthorizationStatus::Authorized {
			return Err("Statement allowance authorization denied".into());
		}
		Ok(())
	}
}

impl<H: AccountHolder> HostAccounts<H> {
	/// Explicit increases always need review. A grant can be reused only for ensuring a slot.
	pub(in crate::runtime) async fn review_statement_allowances(
		&self, cx: &CallContext, session: &AuthoritySession, connection: &ProductConnection,
		resources: &[latest::AllocatableResource], increase: bool,
	) -> Result<bool, AuthorityError> {
		use PermissionAuthorizationStatus::{Authorized, Denied, NotDetermined};
		let service = connection.permissions_service();
		let scope = service.scope();
		let revision = scope.revision();
		let require_current = || {
			if let Some(reason) = cx.cancel().reason() {
				return Err(authority_cancellation_error(cx, reason));
			}
			self.holder().require_product_session(session, connection.product_id())?;
			scope.require_revision(revision).map_err(|_| AuthorityError::Disconnected)
		};
		let unavailable = |error: latest::GenericError| AuthorityError::Unavailable { reason: error.reason };
		let mut grants = Vec::new();
		for resource in resources {
			let derivation_index = match resource {
				latest::AllocatableResource::StatementStoreAllowance => None,
				latest::AllocatableResource::ProductStatementStoreAllowance(index) => Some(index.clone()),
				_ => continue,
			};
			let request = PermissionAuthorizationRequest::StatementStoreAllowance { derivation_index };
			if grants.iter().any(|(existing, _)| existing == &request) {
				continue;
			}
			require_current()?;
			let status = until_cancelled(cx, service.authorization_status(&request)).await?.map_err(unavailable)?;
			require_current()?;
			if status == Denied {
				return Err(AuthorityError::Rejected);
			}
			grants.push((request, status));
		}
		if grants.is_empty() {
			return Ok(false);
		}
		if !increase && grants.iter().all(|(_, status)| *status == Authorized) {
			return Ok(true);
		}
		let product = connection.product_id();
		let review = UserConfirmationReview::ResourceAllocation(ResourceAllocationReview {
			calling_product_id: product.clone(), resources: resources.to_vec(),
		});
		let confirmed = until_cancelled(cx,
			scope.prompt(revision, connection.platform.confirm_user_action(review))
		).await?.map_err(AuthorityError::ConfirmationFailed)?;
		let _mutation = until_cancelled(cx, scope.mutation.lock()).await?;
		require_current()?;
		// An administrative change always wins. A concurrent implicit approval can
		// satisfy the same request without writing another decision.
		for (request, before) in &mut grants {
			let current = until_cancelled(cx, authorization_status(
				connection.platform.as_ref(), authorization_key(product, request),
			)).await?.map_err(unavailable)?;
			require_current()?;
			if current != *before && (increase || current != Authorized) {
				return Err(AuthorityError::Rejected);
			}
			*before = current;
		}
		for (request, status) in grants {
			if status == NotDetermined {
				let decision = if confirmed { Authorized } else { Denied };
				service.write_authorization_status(&request, decision).await.map_err(unavailable)?;
				require_current()?;
			}
		}
		if confirmed { Ok(true) } else { Err(AuthorityError::Rejected) }
	}
}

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
