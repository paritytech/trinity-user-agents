//! What calls need of the signed-in account, whichever device holds its keys.

use core::time::Duration;

use futures::{FutureExt, pin_mut};
use truapi::{CallContext, CancellationReason, latest};

use super::{HostAccounts, local_invocation};
use crate::{
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::media_protocol::{
		MAX_PRODUCT_ID_BYTES, MediaIdentity, UnsignedAdvertisement, validate_unsigned_advertisement,
	},
	platform::ProductContext,
	runtime::{
		authority::{
			AccountHolder, AuthorityError, AuthoritySession, GrantKeeping,
			StatementStoreAllowanceKey,
		},
		authority_cancellation_error,
		served::serve,
	},
	unix_time::current_unix_secs,
};

/// How long [`MediaAccounts::resolve_identity`] waits for the account holder.
const IDENTITY_TIMEOUT: Duration = Duration::from_secs(5);

/// The account operations of one host's calling services, over any
/// [`AccountHolder`].
#[async_trait::async_trait]
pub trait MediaAccounts: Send + Sync {
	/// Selected account holder identity.
	fn current_session(&self) -> Option<AuthoritySession>;

	/// `product`'s `Index(0)` account on this host's network, and the session
	/// it belongs to. Never asks the user.
	///
	/// The wait ends with `cx`, and after [`IDENTITY_TIMEOUT`] at the latest.
	async fn resolve_identity(
		&self,
		cx: &CallContext,
		product: &ProductContext,
	) -> Result<(AuthoritySession, MediaIdentity), AuthorityError>;

	/// The account holder's signature over `advertisement`, checked.
	///
	/// `Rejected` unless the advertisement names the `Index(0)` account of
	/// `product` on this host's network.
	async fn certify_endpoint(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		advertisement: UnsignedAdvertisement,
	) -> Result<[u8; 64], AuthorityError>;

	/// See [`AccountHolder::sign_media_statement`].
	fn sign_statement(
		&self,
		session: &AuthoritySession,
		payload: Vec<u8>,
		topics: Vec<[u8; 32]>,
		expires_at: u64,
	) -> Result<Vec<u8>, AuthorityError>;

	/// Whether the account holder signs a call's packets itself, so a call
	/// needs none of the product's Statement Store allowance.
	fn signs_packets(&self) -> bool;

	/// `product`'s Statement Store key. `Ignore` serves the kept one, and
	/// `Increase` asks the wallet for more capacity under it.
	async fn statement_allowance(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		policy: OnExistingAllowancePolicy,
	) -> Result<StatementStoreAllowanceKey, AuthorityError>;

	/// `product`'s kept Statement Store key. Never asks the wallet.
	async fn kept_statement_allowance(
		&self,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<Option<StatementStoreAllowanceKey>, AuthorityError>;
}

impl<H: AccountHolder> HostAccounts<H> {
	async fn media_identity(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<MediaIdentity, AuthorityError> {
		let product_id = &product.product_id;
		if product_id.as_str().len() > MAX_PRODUCT_ID_BYTES {
			return Err(AuthorityError::Rejected);
		}
		let stack = self.services.stack();
		let slot_zero = serve(
			stack,
			latest::ProductAccountId {
				dot_ns_identifier: product_id.clone(),
				derivation_index: latest::DerivationIndex::Index(0),
			},
		)?;
		Ok(MediaIdentity {
			network: stack.chains().people,
			product_id: slot_zero.dot_ns_identifier.to_string(),
			account: self.product_account_public_key(cx, session, product, &slot_zero).await?,
		})
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> MediaAccounts for HostAccounts<H> {
	fn current_session(&self) -> Option<AuthoritySession> {
		HostAccounts::current_session(self)
	}

	async fn resolve_identity(
		&self,
		cx: &CallContext,
		product: &ProductContext,
	) -> Result<(AuthoritySession, MediaIdentity), AuthorityError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		let timeout = cx.timeout().unwrap_or(IDENTITY_TIMEOUT).min(IDENTITY_TIMEOUT);
		let mut bounded = cx.clone();
		bounded.set_timeout(timeout);
		let identity = {
			let resolving = self.media_identity(&bounded, &session, product).fuse();
			let cancelled = cx.cancel().cancelled().fuse();
			let deadline = futures_timer::Delay::new(timeout).fuse();
			pin_mut!(resolving, cancelled, deadline);
			futures::select_biased! {
				reason = cancelled => Err(authority_cancellation_error(cx, reason)),
				() = deadline => {
					Err(authority_cancellation_error(cx, CancellationReason::TimedOut { timeout }))
				},
				identity = resolving => identity,
			}?
		};
		self.holder.require_current_session(&session)?;
		Ok((session, identity))
	}

	async fn certify_endpoint(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		advertisement: UnsignedAdvertisement,
	) -> Result<[u8; 64], AuthorityError> {
		let identity = self.media_identity(cx, session, product).await?;
		validate_unsigned_advertisement(&advertisement, &identity, current_unix_secs())
			.map_err(|_| AuthorityError::Rejected)?;
		let signature = self
			.holder
			.certify_media_endpoint(local_invocation(cx, session, product), advertisement.clone())
			.await?;
		self.holder.require_current_session(session)?;
		advertisement
			.authenticate(signature, current_unix_secs())
			.map_err(|_| AuthorityError::Rejected)?;
		Ok(signature)
	}

	fn sign_statement(
		&self,
		session: &AuthoritySession,
		payload: Vec<u8>,
		topics: Vec<[u8; 32]>,
		expires_at: u64,
	) -> Result<Vec<u8>, AuthorityError> {
		self.holder.sign_media_statement(session, payload, topics, expires_at)
	}

	fn signs_packets(&self) -> bool {
		self.grants.keeping() == GrantKeeping::Wallet
	}

	async fn statement_allowance(
		&self,
		cx: &CallContext,
		session: &AuthoritySession,
		product: &ProductContext,
		policy: OnExistingAllowancePolicy,
	) -> Result<StatementStoreAllowanceKey, AuthorityError> {
		match policy {
			OnExistingAllowancePolicy::Ignore => {
				self.statement_store_allowance_key(cx, session, product).await
			},
			OnExistingAllowancePolicy::Increase => {
				self.issue_statement_store_allowance_key(cx, session, product, policy).await
			},
		}
	}

	async fn kept_statement_allowance(
		&self,
		session: &AuthoritySession,
		product: &ProductContext,
	) -> Result<Option<StatementStoreAllowanceKey>, AuthorityError> {
		self.kept_statement_store_allowance_key(session, product).await
	}
}
