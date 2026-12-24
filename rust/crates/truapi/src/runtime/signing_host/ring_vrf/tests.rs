use truapi::{ProductId, v01::DerivationIndex};

use super::*;
use crate::host_logic::product_account::index_bytes;

/// The alias context hashes `product/{product_id}/` followed by the
/// suffix's 32-byte derivation index, so the alias and the product account
/// it belongs to are selected by the same value.
#[test]
fn context_bytes_pins_derivation_index_preimage() {
	let context = ProductProofContext {
		product_id: ProductId::for_test("voting.dot"),
		suffix: DerivationIndex::Index(0),
	};

	let mut expected = b"product/voting.dot/".to_vec();
	expected.extend_from_slice(&index_bytes(0));

	assert_eq!(context_bytes(&context), sp_crypto_hashing::blake2_256(&expected));
}

/// A raw 32-byte selector is used verbatim, and never collides with a
/// plain index.
#[test]
fn context_bytes_distinguishes_selector_forms() {
	let indexed = ProductProofContext {
		product_id: ProductId::for_test("voting.dot"),
		suffix: DerivationIndex::Index(0),
	};
	let raw = ProductProofContext {
		product_id: ProductId::for_test("voting.dot"),
		suffix: DerivationIndex::Raw([0; 32]),
	};

	assert_ne!(context_bytes(&indexed), context_bytes(&raw));
}
