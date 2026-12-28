use super::*;

#[test]
fn every_collection_identifier_is_distinct_and_exactly_32_bytes() {
	// The identifier is a fixed-width storage key, so a padding slip would
	// silently read a neighbouring collection rather than fail.
	for collection in PersonhoodCollection::ALL {
		assert_eq!(collection.identifier().len(), 32, "{collection}");
		assert!(collection.identifier().is_ascii(), "{collection} identifier is not ASCII");
	}
	assert_ne!(
		PersonhoodCollection::People.identifier(),
		PersonhoodCollection::LitePeople.identifier(),
	);
}

#[test]
fn the_people_identifier_is_the_padded_form_the_wallet_uses() {
	assert_eq!(
		PersonhoodCollection::People.identifier().as_slice(),
		b"pop:polkadot.network/people     ".as_slice(),
	);
	assert_eq!(&PersonhoodCollection::People.identifier()[..27], b"pop:polkadot.network/people",);
	// Padding is spaces, not zeroes: a zero-padded key addresses nothing.
	assert!(PersonhoodCollection::People.identifier()[27..].iter().all(|byte| *byte == b' '));
}

#[test]
fn people_is_offered_before_lite_people() {
	// Callers stop at the first collection that yields a slot, so ordering
	// is what makes a full person spend their wider budget first.
	assert_eq!(
		PersonhoodCollection::ALL,
		[PersonhoodCollection::People, PersonhoodCollection::LitePeople],
	);
}

#[test]
fn each_collection_displays_as_its_variant_name() {
	// The extensions encode the collection by variant name, and logs name it
	// the same way.
	assert_eq!(PersonhoodCollection::People.to_string(), "People");
	assert_eq!(PersonhoodCollection::LitePeople.to_string(), "LitePeople");
}

/// The core database names a used unload token by this encoding. With other
/// indices, stored used tokens would look free.
#[test]
fn each_collection_is_stored_under_a_fixed_index() {
	assert_eq!(PersonhoodCollection::People.encode(), [0]);
	assert_eq!(PersonhoodCollection::LitePeople.encode(), [1]);
}
