//! [`ProductSigner`]: the product account keys each attempt of a call is
//! signed with.

use std::sync::Weak;

use truapi::latest::ProductAccountId;

use crate::{host_internal::extrinsic::Sr25519Signer, runtime::AuthorityError};

/// Signs with product account keys. The secrets never leave the implementor.
pub trait ProductSigner: Send + Sync {
	/// A signer for the product account `origin` names. Fails without a
	/// session.
	fn product_signer(&self, origin: &ProductAccountId) -> Result<Sr25519Signer, AuthorityError>;
}

/// For a signer that owns the durable engine, which must not keep it alive
/// in turn. Once the signer is gone there is nothing to sign with.
impl<Signer: ProductSigner> ProductSigner for Weak<Signer> {
	fn product_signer(&self, origin: &ProductAccountId) -> Result<Sr25519Signer, AuthorityError> {
		let Some(signer) = self.upgrade() else {
			let reason = "the product signer was dropped".to_string();
			return Err(AuthorityError::Unavailable { reason });
		};
		signer.product_signer(origin)
	}
}
