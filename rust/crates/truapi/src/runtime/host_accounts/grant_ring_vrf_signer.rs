//! [`GrantRingVrfSigner`]: proves with a product's kept AutoSigning key.

use super::HostAccounts;
use crate::runtime::{
	authority::{AccountHolder, AuthoritySession},
	membership::{
		EntropyRingVrfSigner, RingExponent, RingVrfMultiContextProof, RingVrfProof,
		RingVrfPublicKey, RingVrfSigner, RingVrfSignerError,
	},
};

/// Proves with a ring-VRF key derived from a kept AutoSigning grant.
///
/// A proof finished after the grant revision moved on, as a product reset, a
/// lock or a session change moves it, fails with
/// [`RingVrfSignerError::SessionEnded`].
pub struct GrantRingVrfSigner<'a, H: AccountHolder> {
	accounts: &'a HostAccounts<H>,
	session: &'a AuthoritySession,
	grant_revision: u64,
	product_id: &'a crate::platform::ProductId,
	key: EntropyRingVrfSigner,
}

impl<'a, H: AccountHolder> GrantRingVrfSigner<'a, H> {
	/// A signer for `key`, derived from a grant `accounts` kept under
	/// `grant_revision` for `session`.
	pub fn new(
		accounts: &'a HostAccounts<H>,
		session: &'a AuthoritySession,
		grant_revision: u64,
		product_id: &'a crate::platform::ProductId,
		key: EntropyRingVrfSigner,
	) -> Self {
		Self { accounts, session, grant_revision, product_id, key }
	}

	/// Fails with [`RingVrfSignerError::SessionEnded`] when the grant the key
	/// came from is no longer held.
	fn require_grant(&self) -> Result<(), RingVrfSignerError> {
		self.accounts
			.hold_grant(self.session, self.grant_revision, self.product_id)
			.map(drop)
			.map_err(|_| RingVrfSignerError::SessionEnded)
	}
}

impl<H: AccountHolder> RingVrfSigner for GrantRingVrfSigner<'_, H> {
	fn member_key(&self) -> Result<RingVrfPublicKey, RingVrfSignerError> {
		self.key.member_key()
	}

	fn alias(&self, context: &[u8; 32]) -> Result<[u8; 32], RingVrfSignerError> {
		self.key.alias(context)
	}

	fn create_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<RingVrfProof, RingVrfSignerError> {
		let proof = self.key.create_proof(ring, exponent, context, message)?;
		self.require_grant()?;
		Ok(proof)
	}

	fn create_multi_context_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError> {
		let proof = self.key.create_multi_context_proof(ring, exponent, contexts, message)?;
		self.require_grant()?;
		Ok(proof)
	}
}
