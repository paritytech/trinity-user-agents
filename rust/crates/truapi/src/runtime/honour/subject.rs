//! The subject of a Honour vote and its id on chain.

use sp_crypto_hashing::blake2_256;
use truapi::latest::HonourSubject;

use crate::ProductId;

const PRODUCT_PREFIX: &[u8] = b"honour/subject/product:";

/// A subject the host accepts: a published product, by its dotNS name in
/// the form [`ProductId`] normalizes it to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
	product: ProductId,
}

/// The subject's product name is not a dotNS name.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("'{name}' is not a dotNS name")]
pub struct InvalidSubject {
	/// The name as the product sent it.
	pub name: String,
}

impl Subject {
	/// The subject `subject` names, with its name normalized.
	pub fn try_new(subject: &HonourSubject) -> Result<Self, InvalidSubject> {
		let HonourSubject::Product(name) = subject;
		let product = name
			.parse::<ProductId>()
			.ok()
			.filter(|product| !product.is_localhost())
			.ok_or_else(|| InvalidSubject { name: name.clone() })?;
		Ok(Self { product })
	}

	/// The subject id the chain keys scores by:
	/// `blake2_256("honour/subject/product:" ++ name)`.
	pub fn id(&self) -> [u8; 32] {
		blake2_256(&[PRODUCT_PREFIX, self.product.as_str().as_bytes()].concat())
	}

	/// The subject with its normalized name, for the user's sheet.
	pub fn to_wire(&self) -> HonourSubject {
		HonourSubject::Product(self.product.as_str().to_owned())
	}
}

#[cfg(test)]
mod tests;
