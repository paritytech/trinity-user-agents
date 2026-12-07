use std::sync::{Arc, Weak};

use super::WalletAccountHolder;
use crate::{
	host_logic::{
		product_account::SR25519_SIGNING_CONTEXT,
		statement_store::validate_unsigned_statement_signing_payload,
	},
	latest::ProductAccountId,
	runtime::{
		AccountHolder,
		authority::{AuthorityError, AuthoritySession},
	},
};

/// Host-owned account operations for one local wallet activation.
/// This handle does not retain wallet keys or survive a replacement or lock.
pub struct LocalWalletAccount {
	wallet: Weak<WalletAccountHolder>,
	session: AuthoritySession,
}

impl WalletAccountHolder {
	/// Capture an already selected local wallet activation without retaining its keys.
	pub fn local_wallet_account(self: &Arc<Self>, session: AuthoritySession) -> LocalWalletAccount {
		LocalWalletAccount { wallet: Arc::downgrade(self), session }
	}
}

impl LocalWalletAccount {
	pub(super) fn wallet(&self) -> Result<Arc<WalletAccountHolder>, AuthorityError> {
		self.wallet.upgrade().ok_or(AuthorityError::Disconnected)
	}

	fn with_keys<T>(
		&self,
		apply: impl FnOnce(&super::WalletKeys) -> Result<T, AuthorityError>,
	) -> Result<T, AuthorityError> {
		self.wallet()?.with_keys(&self.session, apply)
	}

	pub(super) fn check_activation(
		&self,
		wallet: &WalletAccountHolder,
	) -> Result<(), AuthorityError> {
		wallet.require_current_session(&self.session).map(drop)
	}

	pub(super) fn with_host_identity<T>(
		&self,
		expected: [u8; 32],
		apply: impl FnOnce(&super::WalletKeys, schnorrkel::Keypair) -> Result<T, AuthorityError>,
	) -> Result<T, AuthorityError> {
		self.with_keys(|keys| {
			let signer = if self.session.identity_account_id == Some(expected) {
				keys.identity_keypair()?
			} else {
				keys.legacy_identity_keypair()?
			};
			if signer.public.to_bytes() != expected {
				return Err(AuthorityError::Unavailable {
					reason: "requested signer is not a local identity on this stack".into(),
				});
			}
			apply(keys, signer)
		})
	}

	/// The root public key of this activation, if it is still current.
	pub fn root_public_key(&self) -> Result<[u8; 32], AuthorityError> {
		Ok(self.wallet()?.require_current_session(&self.session)?.public_key)
	}

	/// The identity account on the signing runtime's selected network.
	pub fn identity_public_key(&self) -> Result<[u8; 32], AuthorityError> {
		self.wallet()?
			.require_current_session(&self.session)?
			.identity_account_id
			.ok_or_else(|| AuthorityError::Unavailable {
				reason: "local identity account is unavailable".into(),
			})
	}

	/// The previously used `uid.<stack>` account 0, for a host restoring legacy state.
	/// This does not change which identity the runtime uses for authorization.
	pub fn legacy_identity_public_key(&self) -> Result<[u8; 32], AuthorityError> {
		self.with_keys(|keys| Ok(keys.legacy_identity_keypair()?.public.to_bytes()))
	}

	/// The public key of a product account served by the current stack.
	pub fn product_public_key(
		&self,
		account: ProductAccountId,
	) -> Result<[u8; 32], AuthorityError> {
		let wallet = self.wallet()?;
		let account = wallet.serve(account)?;
		wallet
			.with_keys(&self.session, |keys| Ok(keys.product_keypair(&account)?.public.to_bytes()))
	}

	/// Sign canonical unsigned statement fields as the expected identity on this stack.
	pub fn sign_statement(
		&self,
		expected_signer: [u8; 32],
		fields: &[u8],
	) -> Result<[u8; 64], AuthorityError> {
		validate_unsigned_statement_signing_payload(fields)
			.map_err(|error| AuthorityError::NotSupported { reason: error.to_string() })?;
		self.with_host_identity(expected_signer, |_, signer| {
			Ok(signer.sign_simple(SR25519_SIGNING_CONTEXT, fields).to_bytes())
		})
	}
}
