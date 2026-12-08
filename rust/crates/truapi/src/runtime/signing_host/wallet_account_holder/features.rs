//! Wallet-local operations bound to the selected wallet activation and product.

use std::sync::Arc;
use truapi::latest as api;

use super::WalletAccountHolder;
use crate::{
	platform::ProductId,
	runtime::{
		NativeChatContactsSnapshot, RuntimeServices,
		authority::{AccountHolder, AccountInvocation, AuthorityError, AuthoritySession, PaymentTopUpAuthorityError, ProductDeviceChatAuthorityError, ProductDeviceChatAuthorityRequest},
		native_chat::{NativeChatContext, TopUpSource},
		until_cancelled,
	},
};

impl WalletAccountHolder {
	pub(in crate::runtime) fn services(&self) -> &RuntimeServices {
		&self.services
	}

	pub(in crate::runtime) fn product_revision(
		&self,
		session: &AuthoritySession,
		product: &ProductId,
	) -> Result<u64, AuthorityError> {
		let state = self.lifecycle.lock().expect("wallet lifecycle mutex poisoned");
		state.require_session(self.session_state.current(), session)?;
		state.require_product(session, product)?;
		Ok(state.product_revisions.get(product).copied().unwrap_or_default())
	}

	pub(super) fn native_chat_context(
		&self,
		session: &AuthoritySession,
		product: Option<(&ProductId, u64)>,
	) -> Result<NativeChatContext, AuthorityError> {
		let entropy = self.with_keys(session, |keys| Ok::<_, AuthorityError>(keys.entropy.clone()))?;
		let lifecycle = Arc::downgrade(&self.lifecycle);
		let session_state = Arc::downgrade(&self.session_state);
		let selected = session.clone();
		let product = product.map(|(product, revision)| (product.clone(), revision));
		let session_valid = Arc::new(move || {
			let (Some(lifecycle), Some(session_state)) = (lifecycle.upgrade(), session_state.upgrade()) else {
				return false;
			};
			let state = lifecycle.lock().expect("wallet lifecycle mutex poisoned");
			state.require_session(session_state.current(), &selected).is_ok()
				&& product.as_ref().is_none_or(|(product, revision)| {
					state.product_revisions.get(product).copied().unwrap_or_default() == *revision
				})
		});
		let lifecycle = Arc::downgrade(&self.lifecycle);
		let session_state = Arc::downgrade(&self.session_state);
		let selected = session.clone();
		let chat_session_granted = Arc::new(move |product: &ProductId| {
			let (Some(lifecycle), Some(session_state)) = (lifecycle.upgrade(), session_state.upgrade()) else {
				return false;
			};
			let state = lifecycle.lock().expect("wallet lifecycle mutex poisoned");
			state.require_session(session_state.current(), &selected).is_ok()
				&& state.chat_session_grants.contains(product)
		});
		Ok(NativeChatContext {
			services: self.services.clone(),
			session: session.clone(),
			entropy,
			session_valid,
			chat_session_granted,
			network_suffix: self.services.stack().tld().to_string(),
			genesis_hash: self.services.stack().chains().people,
			coinage_instance_id: self.services.coinage_instance_id(),
		})
	}

	pub(in crate::runtime) fn invalidate_chat_product(&self, product: &ProductId) {
		let mut state = self.lifecycle.lock().expect("wallet lifecycle mutex poisoned");
		let revision = state.product_revisions.entry(product.clone()).or_default();
		*revision = revision.checked_add(1).expect("Chat product revision exhausted");
		state.chat_session_grants.remove(product);
	}

	pub(super) fn invalidate_product_authority(&self, product: &ProductId) {
		let mut state = self.lifecycle.lock().expect("wallet lifecycle mutex poisoned");
		state.generation = state.generation.checked_add(1).expect("wallet generation exhausted");
		let generation = state.generation;
		state.product_generations.insert(product.clone(), generation);
		let revision = state.product_revisions.entry(product.clone()).or_default();
		*revision = revision.checked_add(1).expect("Chat product revision exhausted");
		state.chat_session_grants.remove(product);
	}

	pub(in crate::runtime) async fn forget_chat_product(&self, product: &ProductId) -> Result<(), String> {
		let Some(session) = self.current_session() else { return Ok(()) };
		let context = self.native_chat_context(&session, None).map_err(|error| error.to_string())?;
		self.native_chat.forget_product(&context, product.as_str()).await
			.map_err(|error| format!("native Chat reset failed: {error:?}"))
	}

	pub(in crate::runtime) async fn get_native_chat_contacts(&self) -> Result<NativeChatContactsSnapshot, api::GenericError> {
		let session = self.current_session().ok_or_else(|| api::GenericError {
			reason: "native Chat contacts require a local signing session".into(),
		})?;
		let context = self.native_chat_context(&session, None).map_err(|error| api::GenericError { reason: error.to_string() })?;
		let snapshot = self.native_chat.contacts(&context).await.map_err(|error| api::GenericError {
			reason: format!("native Chat contacts unavailable: {error:?}"),
		})?;
		self.require_current_session(&session).map_err(|error| api::GenericError { reason: error.to_string() })?;
		Ok(snapshot)
	}

	pub(in crate::runtime) fn start_chat_recovery(&self) {
		if let Some(session) = self.current_session()
			&& let Ok(context) = self.native_chat_context(&session, None)
		{
			self.native_chat.ensure_host_channel(context.clone());
			self.native_chat.resume_wallet_recovery(context);
		}
	}

	pub(super) fn relay_profile_disclosure(&self, session: &AuthoritySession) {
		if let Ok(context) = self.native_chat_context(session, None) {
			self.native_chat.relay_profile_disclosure(context);
		}
	}

	pub(super) async fn resolve_chat_contact_username(
		&self, session: &AuthoritySession, product: &ProductId, peer: [u8; 32],
	) -> Option<String> {
		let revision = self.product_revision(session, product).ok()?;
		let context = self.native_chat_context(session, Some((product, revision))).ok()?;
		self.native_chat.contact_username(&context, product.as_str(), peer).await
	}

	pub(super) fn has_chat_grant(&self, session: &AuthoritySession, product: &ProductId) -> bool {
		let state = self.lifecycle.lock().expect("wallet lifecycle mutex poisoned");
		state.require_session(self.session_state.current(), session).is_ok()
			&& state.require_product(session, product).is_ok()
			&& state.chat_session_grants.contains(product)
	}

	pub(in crate::runtime) async fn execute_chat_at_revision(
		&self,
		invocation: AccountInvocation<'_>,
		request: ProductDeviceChatAuthorityRequest,
		revision: u64,
	) -> Result<api::HostProductDeviceChatResponse, ProductDeviceChatAuthorityError> {
		let product = invocation.caller.product_id().filter(|id| **id == request.calling_product_id)
			.ok_or(AuthorityError::Rejected)?;
		if product.network_suffix().is_some_and(|suffix| suffix != self.services.stack().tld()) {
			return Err(AuthorityError::Rejected.into());
		}
		if self.product_revision(invocation.session, product)? != revision {
			return Err(AuthorityError::Disconnected.into());
		}
		let context = self.native_chat_context(invocation.session, Some((product, revision)))?;
		if let Some(reason) = invocation.call.cancel().reason() {
			return Err(crate::runtime::authority_cancellation_error(invocation.call, reason).into());
		}
		if request.session_consent {
			let mut state = self.lifecycle.lock().expect("wallet lifecycle mutex poisoned");
			state.require_session(self.session_state.current(), invocation.session)?;
			if state.product_revisions.get(product).copied().unwrap_or_default() != revision {
				return Err(AuthorityError::Disconnected.into());
			}
			state.chat_session_grants.insert(product.clone());
		}
		until_cancelled(invocation.call, self.native_chat.execute(context, request.calling_product_id.into(), request.operation))
			.await?.map_err(ProductDeviceChatAuthorityError::Domain)
	}

	pub(super) async fn execute_top_up(
		&self,
		invocation: AccountInvocation<'_>,
		request: api::HostPaymentTopUpRequest,
	) -> Result<(), PaymentTopUpAuthorityError> {
		let source = TopUpSource::new(request).map_err(PaymentTopUpAuthorityError::Domain)?;
		let product = invocation.caller.product_id().ok_or(AuthorityError::Rejected)?;
		if product.network_suffix().is_some_and(|suffix| suffix != self.services.stack().tld()) {
			return Err(AuthorityError::Rejected.into());
		}
		let revision = self.product_revision(invocation.session, product)?;
		let context = self.native_chat_context(invocation.session, Some((product, revision)))?;
		until_cancelled(invocation.call, self.native_chat.top_up(context, product.as_str(), source))
			.await?.map_err(PaymentTopUpAuthorityError::Domain)
	}
}
