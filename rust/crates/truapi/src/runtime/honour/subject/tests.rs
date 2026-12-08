use parity_scale_codec::{Decode, Encode};
use truapi::latest::HonourSubject;

use super::subject_id;

/// The `DotNs` subject as the core decodes it from a product's request.
fn decode_dotns(name: &str) -> Result<HonourSubject, parity_scale_codec::Error> {
	HonourSubject::decode(&mut &(0u8, name).encode()[..])
}

fn dotns(name: &str) -> HonourSubject {
	decode_dotns(name).unwrap()
}

fn tag(tag: &str) -> HonourSubject {
	HonourSubject::Tag(tag.into())
}

fn item(scope: &str, id: &str) -> HonourSubject {
	HonourSubject::decode(&mut &(2u8, scope, id).encode()[..]).unwrap()
}

fn encode_subject_id(subject: &HonourSubject) -> String {
	hex::encode(subject_id(subject).unwrap())
}

/// Products and the product SDK compute the id on their own to read a score,
/// so each preimage is fixed.
#[test]
fn dotns_subject_id() {
	assert_eq!(
		encode_subject_id(&dotns("chess.dot")),
		"4e30d167e62d6b44fb601c5cb285de76b2226a3baa138f19633dc65fb01c24f9",
	);
}

#[test]
fn tag_subject_id() {
	assert_eq!(
		encode_subject_id(&tag("rust")),
		"e642e918294489510eff9446ef8ba5283cea51d09b462ee14571d4da15126af0",
	);
}

#[test]
fn item_subject_id() {
	assert_eq!(
		encode_subject_id(&item("market.dot", "item-8f3a")),
		"705e4a76f2b648e4e7ba7ea5529fad16f8b26646954f9e3150eafab8a442632b",
	);
}

/// Products that spell one name differently vote on one subject.
#[test]
fn dotns_name_normalization() {
	assert_eq!(subject_id(&dotns("Chess.DOT")), subject_id(&dotns("chess.dot")));
}

/// A product gets `MalformedFrame` for a name [`crate::ProductId`] rejects,
/// as for any other request field that contains a product id.
#[test]
fn malformed_name_decode_failure() {
	for name in ["", "chess", "not a name.dot"] {
		assert!(decode_dotns(name).is_err());
	}
}

/// Honour is a generic protocol, so a name outside dotNS is a subject too.
#[test]
fn non_dotns_subject_id() {
	assert_eq!(
		encode_subject_id(&dotns("example.com")),
		"3b420485a1aad75a75abf71e9f9273a687a5075a795a0c486433d26d8bb53dfe",
	);
}

#[test]
fn development_id_rejection() {
	for name in ["localhost", "localhost:3000"] {
		assert_eq!(subject_id(&dotns(name)), None);
		assert_eq!(subject_id(&item(name, "item-8f3a")), None);
	}
}

#[test]
fn invalid_tag_rejection() {
	for text in
		[String::new(), "a".repeat(129), "Rust".into(), "a.b".into(), "a/b".into(), "a b".into()]
	{
		assert_eq!(subject_id(&tag(&text)), None);
	}
}

#[test]
fn invalid_item_id_rejection() {
	for text in [String::new(), "a".repeat(129), "Item".into(), "a b".into()] {
		assert_eq!(subject_id(&item("market.dot", &text)), None);
	}
}

#[test]
fn longest_tag_subject_id() {
	assert_eq!(
		encode_subject_id(&tag(&"a".repeat(128))),
		"47729c9be916dff3813a6d69e8a4ce067d81cdf71f884c78dbe2d3ba235f8d69",
	);
}

#[test]
fn tag_symbols_subject_id() {
	assert_eq!(
		encode_subject_id(&tag("web3-rust_lang")),
		"bfe793036f6b6a8f5ad8a5120d0bbc3adf455f4fe235ec652b370b09da6953bb",
	);
}

#[test]
fn item_id_symbols_subject_id() {
	assert_eq!(
		encode_subject_id(&item("market.dot", "a.b_c/d")),
		"b60de46ac9331dc7073fd82717ffbefc3c3c7bf999a46a02f8d96cac756737fa",
	);
}
