use parity_scale_codec::{Decode, Encode};
use sp_crypto_hashing::blake2_256;
use truapi::latest::HonourSubject;

use super::subject_id;

/// The subject as the core decodes it from a product's request.
fn decode_product(name: &str) -> Result<HonourSubject, parity_scale_codec::Error> {
	HonourSubject::decode(&mut &(0u8, name).encode()[..])
}

fn product(name: &str) -> HonourSubject {
	decode_product(name).unwrap()
}

/// Products and the product SDK compute the id on their own to read a score,
/// so its preimage is fixed.
#[test]
fn subject_id_hash_of_prefixed_product_name() {
	assert_eq!(
		hex::encode(subject_id(&product("chess.dot")).unwrap()),
		"f6c74224b43a0bd2953d3c5772fadf65608e46eb458c64be4cce6c0feba7b36e",
	);
}

/// Products that spell one product differently vote on one subject.
#[test]
fn product_name_normalization() {
	assert_eq!(subject_id(&product("Chess.DOT")), subject_id(&product("chess.dot")));
}

/// A product gets `MalformedFrame` for a name [`crate::ProductId`] rejects,
/// as for any other request field that contains a product id.
#[test]
fn malformed_name_decode_failure() {
	for name in ["", "chess", "not a name.dot"] {
		assert!(decode_product(name).is_err());
	}
}

/// Honour is a generic protocol, so a name outside dotNS is a subject too.
#[test]
fn non_dotns_subject_id() {
	assert_eq!(
		subject_id(&product("example.com")),
		Some(blake2_256(b"honour/subject/product:example.com")),
	);
}

#[test]
fn development_id_rejection() {
	for name in ["localhost", "localhost:3000"] {
		assert_eq!(subject_id(&product(name)), None);
	}
}
