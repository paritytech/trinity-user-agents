//! The subject of an Honour vote and its id on chain.

use sp_crypto_hashing::blake2_256;
use truapi::latest::HonourSubject;

const PRODUCT_PREFIX: &[u8] = b"honour/subject/product:";

/// The id the chain keys `subject`'s scores by:
/// `blake2_256("honour/subject/product:" ++ name)` over the name in the form
/// [`crate::ProductId`] normalizes it to. `None` for a development
/// `localhost` id, which is not a subject.
pub fn subject_id(subject: &HonourSubject) -> Option<[u8; 32]> {
	let HonourSubject::Product(product) = subject;
	if product.is_localhost() {
		return None;
	}
	Some(blake2_256(&[PRODUCT_PREFIX, product.as_str().as_bytes()].concat()))
}

#[cfg(test)]
mod tests;
