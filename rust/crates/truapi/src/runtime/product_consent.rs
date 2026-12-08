//! Account-access decisions and operation-review rules shared by local and paired callers.

use std::{
	collections::HashSet,
	sync::{Arc, Mutex},
};

use truapi::{CallContext, latest::GenericError};

use super::{
	ProductConnection,
	authority::{AccountCaller, AuthorityError},
};
use crate::{
	host_internal::permissions::{
		PermissionAuthority, authorization_status, cross_product_signature_key,
		set_authorization_status,
	},
	platform::{
		AccountAccessReview, CoreStorageKey, CreateTransactionReview, CrossProductSignatureKind,
		PermissionAuthorizationStatus, PermissionDecision, Platform, ProductId, SignPayloadReview,
		SignRawReview, UserConfirmationReview,
	},
};

/// One runtime's consent policy: one decision store, one prompt at a time, one set of rules.
pub struct ProductConsent {
	platform: Arc<dyn Platform>,
	permission_prompt: futures::lock::Mutex<()>,
	allowed_once: Mutex<HashSet<(String, String)>>,
	authority: Arc<PermissionAuthority>,
}

impl ProductConsent {
	/// Store decisions through `platform`, the runtime-wide one.
	pub fn new(platform: Arc<dyn Platform>) -> Self {
		Self {
			platform,
			permission_prompt: futures::lock::Mutex::new(()),
			allowed_once: Mutex::default(),
			authority: Arc::default(),
		}
	}

	pub(super) fn with_authority(mut self, authority: Arc<PermissionAuthority>) -> Self {
		self.authority = authority;
		self
	}

	/// Whether `requester` may use `target`'s accounts, prompting through `prompt`
	/// when nothing is decided.
	///
	/// Allow once lasts until this runtime forgets it; only one prompt runs at a time,
	/// and a request that waited for it reuses the answer.
	pub async fn account_access(
		&self,
		requester: &ProductId,
		target: &ProductId,
		prompt: &dyn Platform,
	) -> Result<PermissionAuthorizationStatus, AccountAccessError> {
		if requester == target {
			return Ok(PermissionAuthorizationStatus::Authorized);
		}
		// Filed per product, the granularity a manifest grant uses, so a refused
		// product cannot keep access by respelling itself under a subname.
		let scope = self.authority.scope(requester);
		{
			let _mutation = scope.mutation.lock().await;
			if let Some(status) = self.decided(requester, target).await? {
				return Ok(status);
			}
			if requester.has_trusted_remote_permissions() {
				return Ok(PermissionAuthorizationStatus::Authorized);
			}
		}
		let _prompt = self.permission_prompt.lock().await;
		let mutation = scope.mutation.lock().await;
		let revision = scope.revision();
		if let Some(status) = self.decided(requester, target).await? {
			return Ok(status);
		}
		drop(mutation);
		let decision = scope
			.prompt(
				revision,
				prompt.confirm_permission(UserConfirmationReview::AccountAccess(
					AccountAccessReview {
						requesting_product_id: requester.clone(),
						target_product_id: target.clone(),
					},
				)),
			)
			.await
			.map_err(AccountAccessError::Confirmation)?;
		let _mutation = scope.mutation.lock().await;
		scope.require_revision(revision).map_err(AccountAccessError::Confirmation)?;
		let status = match decision {
			PermissionDecision::AllowOnce => {
				let pair = (requester.bare_label().to_string(), target.bare_label().to_string());
				self.allowed_once.lock().expect("account access mutex poisoned").insert(pair);
				return Ok(PermissionAuthorizationStatus::Authorized);
			},
			PermissionDecision::AllowAlways => PermissionAuthorizationStatus::Authorized,
			PermissionDecision::Deny => PermissionAuthorizationStatus::Denied,
		};
		set_authorization_status(
			self.platform.as_ref(),
			CoreStorageKey::product_account_access_authorization(requester, target),
			status,
		)
		.await
		.map_err(AccountAccessError::PermissionStorage)?;
		Ok(status)
	}

	/// Confirm an operation through `prompt` unless `caller` may skip its review.
	pub async fn review(
		&self,
		cx: &CallContext,
		caller: AccountCaller<'_>,
		prompt: &dyn Platform,
		review: UserConfirmationReview,
	) -> Result<(), AuthorityError> {
		if skips_review(caller, &review) {
			return Ok(());
		}
		let approved = super::until_cancelled(cx, prompt.confirm_user_action(review))
			.await?
			.map_err(AuthorityError::ConfirmationFailed)?;
		if approved { Ok(()) } else { Err(AuthorityError::Rejected) }
	}

	/// Confirm a signature by `connection`'s product with an account `owner` holds,
	/// on the product's own connection.
	///
	/// Another product's account is confirmed once per kind of signature and owning
	/// product, for as long as the connection's execution lasts. Signature prompts
	/// open one at a time, and a signature already approved never waits for one.
	pub(super) async fn review_signature(
		&self,
		cx: &CallContext,
		connection: &ProductConnection,
		kind: CrossProductSignatureKind,
		owner: &ProductId,
		review: UserConfirmationReview,
		keep_approval: impl FnOnce(CoreStorageKey) -> Result<(), AuthorityError>,
	) -> Result<(), AuthorityError> {
		let product = &connection.product;
		let approvals = &connection.temporary_permissions;
		let prompt = connection.platform.as_ref();
		let caller = AccountCaller::Local { product };
		if *owner == product.product_id {
			return self.review(cx, caller, prompt, review).await;
		}
		let approval = cross_product_signature_key(&product.product_id, owner, kind);
		if approvals.authorize(&approval, false) {
			return Ok(());
		}
		let _prompt = super::until_cancelled(cx, approvals.signature_prompt()).await?;
		if approvals.authorize(&approval, false) {
			return Ok(());
		}
		self.review(cx, caller, prompt, review).await?;
		keep_approval(approval)
	}

	/// Forget every Allow once answer, as on lock or a wallet change.
	pub fn forget_allowed_once(&self) {
		self.allowed_once.lock().expect("account access mutex poisoned").clear();
	}

	/// Forget the Allow once answers `product_id` received, as on its reset or a
	/// change to its account access in settings.
	pub fn forget_allowed_once_for(&self, product_id: &ProductId) {
		let requester = product_id.bare_label();
		self.allowed_once
			.lock()
			.expect("account access mutex poisoned")
			.retain(|(granted, _)| granted != requester);
	}

	/// A stored decision wins over Allow once, so a change made in settings applies at once.
	async fn decided(
		&self,
		requester: &ProductId,
		target: &ProductId,
	) -> Result<Option<PermissionAuthorizationStatus>, AccountAccessError> {
		let stored = authorization_status(
			self.platform.as_ref(),
			CoreStorageKey::product_account_access_authorization(requester, target),
		)
		.await
		.map_err(AccountAccessError::PermissionStorage)?;
		if stored != PermissionAuthorizationStatus::NotDetermined {
			return Ok(Some(stored));
		}
		let allowed_once = self
			.allowed_once
			.lock()
			.expect("account access mutex poisoned")
			.contains(&(requester.bare_label().to_string(), target.bare_label().to_string()));
		Ok(allowed_once.then_some(PermissionAuthorizationStatus::Authorized))
	}
}

/// Why an account-access decision could not be made.
#[derive(Debug, thiserror::Error)]
pub enum AccountAccessError {
	/// The decision could not be read or written.
	#[error("permission storage failed: {0:?}")]
	PermissionStorage(GenericError),
	/// The prompt could not be shown or answered.
	#[error("account access confirmation failed: {0:?}")]
	Confirmation(GenericError),
}

/// Reviews a product bound by this host may skip; a paired caller never skips one.
fn skips_review(caller: AccountCaller<'_>, review: &UserConfirmationReview) -> bool {
	let AccountCaller::Local { product } = caller else {
		return false;
	};
	let first_party = product.product_id.has_trusted_remote_permissions();
	match review {
		UserConfirmationReview::SignPayload(SignPayloadReview::Product { .. }) |
		UserConfirmationReview::SignRaw(SignRawReview::Product { .. }) |
		UserConfirmationReview::SignVrf(_) |
		UserConfirmationReview::CreateTransaction(CreateTransactionReview::Product { .. }) |
		UserConfirmationReview::ResourceAllocation(_) |
		UserConfirmationReview::ProductSubtree(_) |
		UserConfirmationReview::NftPurseDrain(_) => first_party,
		// Watermarked bytes cannot pass for a transaction's signing payload, so a
		// trusted product signs them the way it signs with its own accounts.
		UserConfirmationReview::SignRaw(SignRawReview::LegacyAccount {
			watermarked: true, ..
		}) => first_party,
		UserConfirmationReview::StatementStoreProductSign(review) => {
			first_party || review.account.dot_ns_identifier == product.product_id
		},
		_ => false,
	}
}

#[cfg(test)]
mod tests;
