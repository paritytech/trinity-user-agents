//! The subject of an Honour vote and its id on chain.

use sp_crypto_hashing::blake2_256;
use truapi::latest::HonourSubject;

use crate::ProductId;

const PRODUCT_PREFIX: &[u8] = b"honour/subject/product:";

/// A subject the host accepts: a published product, by its dotNS name in
/// the form [`ProductId`] normalizes it to.
#[derive(Debug, PartialEq, Eq)]
pub struct Subject {
	product: ProductId,
}

/// The subject is a development `localhost` id, not a published product.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("'{product}' is a development id, not a published product")]
pub struct InvalidSubject {
	/// The id as the product sent it, normalized.
	pub product: ProductId,
}

impl Subject {
	/// The subject in `subject`, unless it is a development id.
	pub fn try_new(subject: &HonourSubject) -> Result<Self, InvalidSubject> {
		let HonourSubject::Product(product) = subject;
		if product.is_localhost() {
			return Err(InvalidSubject { product: product.clone() });
		}
		Ok(Self { product: product.clone() })
	}

	/// The subject id the chain keys scores by:
	/// `blake2_256("honour/subject/product:" ++ name)`.
	pub fn id(&self) -> [u8; 32] {
		blake2_256(&[PRODUCT_PREFIX, self.product.as_str().as_bytes()].concat())
	}

	/// The subject, for the user's sheet.
	pub fn to_wire(&self) -> HonourSubject {
		HonourSubject::Product(self.product.clone())
	}
}

#[cfg(test)]
mod tests;
