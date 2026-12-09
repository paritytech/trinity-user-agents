//! Private account authority for Media and consent-free resolution of its scope.

use core::time::Duration;
use std::sync::Arc;

use futures::{FutureExt, pin_mut};
use truapi::{CallContext, CancellationReason};

use crate::{
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::{
		media_protocol::{MAX_PRODUCT_ID_BYTES, MediaIdentity, UnsignedAdvertisement},
		product_account::{derive_product_public_key, index_bytes},
		session::SessionState,
	},
	platform::{ProductContext, ProductId},
};

use super::{
	RuntimeServices,
	authority::{AuthorityError, AuthoritySession, StatementStoreAllowanceKey},
	authority_cancellation_error,
};

/// Erases the account-holder transport, not the selected account or its fences.
#[async_trait::async_trait]
pub(super) trait MediaAuthority: Send + Sync {
	fn current_session(&self) -> Option<AuthoritySession>;
	fn session_state(&self) -> Arc<SessionState>;

	async fn product_subtree(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<[u8; 32], AuthorityError>;

	async fn certify_media_endpoint(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		unsigned: UnsignedAdvertisement,
	) -> Result<[u8; 64], AuthorityError>;

	/// Wallet-local transports can sign with their own identity allowance.
	fn uses_identity_signer(&self) -> bool;

	async fn statement_allowance(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		policy: OnExistingAllowancePolicy,
	) -> Result<StatementStoreAllowanceKey, AuthorityError>;

	async fn kept_statement_allowance(
		&self,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<Option<StatementStoreAllowanceKey>, AuthorityError>;

	fn sign_media_statement(
		&self,
		session: &AuthoritySession,
		payload: Vec<u8>,
		topics: Vec<[u8; 32]>,
		expires_at: u64,
	) -> Result<Vec<u8>, AuthorityError>;
}

pub(super) fn same_session(a: &AuthoritySession, b: &AuthoritySession) -> bool {
	a.validation_id == b.validation_id &&
		a.public_key == b.public_key &&
		a.identity_account_id == b.identity_account_id
}

/// SSO retains a raw string; never allow parsing to rewrite the signed label.
pub(super) fn canonical_product(product: &str) -> Result<ProductId, AuthorityError> {
	if product.len() > MAX_PRODUCT_ID_BYTES {
		return Err(AuthorityError::Rejected);
	}
	product
		.parse::<ProductId>()
		.ok()
		.filter(|id| id.as_str() == product)
		.ok_or(AuthorityError::Rejected)
}

pub(super) fn index_zero_identity(
	network: [u8; 32],
	product: &ProductId,
	subtree: [u8; 32],
) -> Result<MediaIdentity, AuthorityError> {
	let account = derive_product_public_key(subtree, index_bytes(0))
		.map_err(|_| AuthorityError::Rejected)?;
	Ok(MediaIdentity { network, product_id: product.to_string(), account })
}
const IDENTITY_TIMEOUT: Duration = Duration::from_secs(5);

/// Resolve only the configured network and the active authority's canonical
/// product Index(0). This neither opens the backend nor advertises an endpoint.
pub(super) async fn resolve_identity(
	services: &RuntimeServices,
	authority: &dyn MediaAuthority,
	product: &ProductContext,
	cx: &CallContext,
) -> Result<(AuthoritySession, MediaIdentity), AuthorityError> {
	if let Some(reason) = cx.cancel().reason() {
		return Err(authority_cancellation_error(cx, reason));
	}
	let session = authority.current_session().ok_or(AuthorityError::Disconnected)?;
	if product.product_id.as_str().len() > MAX_PRODUCT_ID_BYTES {
		return Err(AuthorityError::Rejected);
	}
	let network = services.statement_store.genesis_hash();
	if network == [0; 32] {
		return Err(AuthorityError::Unavailable {
			reason: "Media network is not configured".into(),
		});
	}

	let timeout = cx.timeout().unwrap_or(IDENTITY_TIMEOUT).min(IDENTITY_TIMEOUT);
	let mut bounded = cx.clone();
	bounded.set_timeout(timeout);
	let subtree = {
		let subtree = authority.product_subtree(&bounded, &session, product).fuse();
		let cancelled = bounded.cancel().cancelled().fuse();
		let deadline = futures_timer::Delay::new(timeout).fuse();
		pin_mut!(subtree, cancelled, deadline);
		// No additional unwind grace: this path has a hard five-second cap.
		futures::select_biased! {
			reason = cancelled => return Err(authority_cancellation_error(cx, reason)),
			() = deadline => {
				let reason = CancellationReason::TimedOut { timeout };
				bounded.cancel().cancel_with_reason(reason.clone());
				return Err(authority_cancellation_error(cx, reason));
			},
			result = subtree => result?,
		}
	};
	if !authority.current_session().is_some_and(|current| same_session(&current, &session)) {
		return Err(AuthorityError::Disconnected);
	}
	if let Some(reason) = cx.cancel().reason() {
		return Err(authority_cancellation_error(cx, reason));
	}
	Ok((session, index_zero_identity(network, &product.product_id, subtree)?))
}
