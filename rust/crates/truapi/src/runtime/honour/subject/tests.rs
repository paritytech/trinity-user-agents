use truapi::latest::HonourSubject;

use super::{InvalidSubject, Subject};

fn product(name: &str) -> HonourSubject {
	HonourSubject::Product(name.to_owned())
}

/// Products and the product SDK compute the id on their own to read a score,
/// so its preimage is fixed.
#[test]
fn subject_id_hashes_the_prefixed_product_name() {
	assert_eq!(
		hex::encode(Subject::try_new(&product("chess.dot")).unwrap().id()),
		"f6c74224b43a0bd2953d3c5772fadf65608e46eb458c64be4cce6c0feba7b36e",
	);
}

/// Products that spell one product differently vote on one subject.
#[test]
fn product_names_normalize_to_one_subject() {
	assert_eq!(Subject::try_new(&product("Chess.DOT")), Subject::try_new(&product("chess.dot")));
}

#[test]
fn names_other_than_a_published_product_are_rejected() {
	for name in ["", "chess", "localhost", "not a name.dot"] {
		assert_eq!(Subject::try_new(&product(name)), Err(InvalidSubject { name: name.to_owned() }));
	}
}
