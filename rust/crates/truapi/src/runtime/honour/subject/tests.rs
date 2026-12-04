use parity_scale_codec::{Decode, Encode};
use sp_crypto_hashing::blake2_256;
use truapi::latest::HonourSubject;

use super::{InvalidSubject, Subject};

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
		hex::encode(Subject::try_new(&product("chess.dot")).unwrap().id()),
		"f6c74224b43a0bd2953d3c5772fadf65608e46eb458c64be4cce6c0feba7b36e",
	);
}

/// Products that spell one product differently vote on one subject.
#[test]
fn product_name_normalization() {
	assert_eq!(Subject::try_new(&product("Chess.DOT")), Subject::try_new(&product("chess.dot")));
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
		Subject::try_new(&product("example.com")).map(|subject| subject.id()),
		Ok(blake2_256(b"honour/subject/product:example.com")),
	);
}

#[test]
fn development_id_rejection() {
	for name in ["localhost", "localhost:3000"] {
		let subject = product(name);
		let HonourSubject::Product(id) = subject.clone();
		assert_eq!(Subject::try_new(&subject), Err(InvalidSubject { product: id }));
	}
}
