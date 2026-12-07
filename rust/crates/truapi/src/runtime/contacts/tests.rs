use super::*;

const ALICE: [u8; 32] = [10u8; 32];
const BOB: [u8; 32] = [11u8; 32];

fn product(id: &str) -> ProductId {
	ProductId::for_test(id)
}

/// One identity's handle key in `product_id`, derived the way a live session's is.
fn handle_key_in(product_id: &ProductId) -> ContactHandleKey {
	ContactHandleKey::from_root_entropy_source(&[1u8; 32], product_id)
}

/// The handle key a host holds for one identity in one product.
fn handle_key() -> ContactHandleKey {
	handle_key_in(&product("voting.dot"))
}

/// The same product's handle key for another identity.
fn other_handle_key() -> ContactHandleKey {
	ContactHandleKey::from_root_entropy_source(&[2u8; 32], &product("voting.dot"))
}

/// The bytes of [`handle_key`].
fn raw_handle_key() -> [u8; 32] {
	product_handle_key(&user_handle_key(&[1u8; 32]), &product("voting.dot"))
}

/// The bytes of [`other_handle_key`].
fn other_raw_handle_key() -> [u8; 32] {
	product_handle_key(&user_handle_key(&[2u8; 32]), &product("voting.dot"))
}

#[test]
fn the_handle_key_mints_under_the_product_key() {
	assert_eq!(handle_key().mint(&ALICE), contact_handle(&raw_handle_key(), &ALICE));
}

#[test]
fn one_contact_has_one_handle_within_a_product() {
	// Stable across the user's hosts: the same root source and product give
	// the same handle.
	assert_eq!(handle_key_in(&product("voting.dot")).mint(&ALICE), handle_key_in(&product("voting.dot")).mint(&ALICE));
}

#[test]
fn one_contact_has_a_different_handle_in_each_product() {
	assert_ne!(handle_key_in(&product("voting.dot")).mint(&ALICE), handle_key_in(&product("games.dot")).mint(&ALICE));
}

#[test]
fn a_handle_from_one_product_names_nobody_in_another() {
	let handle = handle_key_in(&product("games.dot")).mint(&ALICE);
	assert!(!handle_key_in(&product("voting.dot")).matches(&handle, &ALICE));
}

#[test]
fn a_cached_handle_from_another_product_is_a_miss() {
	// The cache is shared by every product runtime of a host.
	let cache = ContactHandleCache::default();
	let games = handle_key_in(&product("games.dot"));
	let handle = games.mint(&BOB);
	cache.insert(&games, handle, BOB, cache.generation());
	assert_eq!(cache.get(&handle, &handle_key_in(&product("voting.dot"))), None);
}

#[test]
fn another_products_cached_handle_does_not_refuse_a_call() {
	// One product's picks must not decide whether another's call goes through.
	let cache = ContactHandleCache::default();
	let games = handle_key_in(&product("games.dot"));
	let handle = games.mint(&BOB);
	cache.insert(&games, handle, BOB, cache.generation());

	assert!(!cache.has_undeclared_handle(&product("voting.dot"), &handle, &[]));
	assert!(cache.has_undeclared_handle(&product("games.dot"), &handle, &[]));
}

#[test]
fn two_contacts_have_different_handles() {
	assert_ne!(contact_handle(&raw_handle_key(), &ALICE), contact_handle(&raw_handle_key(), &BOB));
}

#[test]
fn two_users_have_different_handles_for_one_contact() {
	// Keyed per identity, so the same person is a different pseudonym to a
	// different user.
	assert_ne!(contact_handle(&raw_handle_key(), &ALICE), contact_handle(&other_raw_handle_key(), &ALICE));
}

#[test]
fn the_handle_key_is_not_the_root_source_it_came_from() {
	// Domain separation: the key is not the raw entropy source, so it cannot
	// collide with another use of the same secret.
	let source = [1u8; 32];
	assert_ne!(user_handle_key(&source), source);
}

#[test]
fn a_handle_does_not_reveal_the_account() {
	// Not a strength claim -- just that the account is not passed through.
	assert_ne!(contact_handle(&raw_handle_key(), &ALICE), ALICE);
}

#[test]
fn a_handle_names_the_account_it_was_minted_for() {
	let handle = contact_handle(&raw_handle_key(), &BOB);
	assert!(handle_key().matches(&handle, &BOB));
}

#[test]
fn a_handle_names_no_other_account() {
	// A host answering with the wrong contact, or with somebody for a
	// handle a product invented, must be caught here.
	let handle = contact_handle(&raw_handle_key(), &BOB);
	assert!(!handle_key().matches(&handle, &ALICE));
	assert!(!handle_key().matches(&[0u8; 32], &BOB));
}

#[test]
fn a_handle_names_nobody_under_another_handle_key() {
	let handle = contact_handle(&raw_handle_key(), &BOB);
	assert!(!other_handle_key().matches(&handle, &BOB));
}

#[test]
fn the_handle_matches_the_published_host_vector() {
	// Hosts compute handles themselves to answer a lookup, so the
	// derivation is a cross-language contract: BLAKE2b-256, keyed with the
	// handle key, over the account's 32 raw bytes. This vector is quoted in
	// the platform docs; it was produced by Python's `hashlib`, not by this
	// code.
	assert_eq!(
		hex::encode(contact_handle(&[0x11; 32], &[0x22; 32])),
		"d48c96fce9805f689b0bfa602feacdf3c7770d27e76c25d980eff0955e3714d2"
	);
}

#[test]
fn a_cached_handle_resolves_without_asking_the_host() {
	let cache = ContactHandleCache::default();
	let handle = contact_handle(&raw_handle_key(), &BOB);
	cache.insert(&handle_key(), handle, BOB, cache.generation());
	assert_eq!(cache.get(&handle, &handle_key()), Some(BOB));
}

#[test]
fn a_cached_handle_from_another_key_is_a_miss() {
	// An entry left from an earlier session must not answer for this one.
	let cache = ContactHandleCache::default();
	let handle = contact_handle(&raw_handle_key(), &BOB);
	cache.insert(&handle_key(), handle, BOB, cache.generation());
	assert_eq!(cache.get(&handle, &other_handle_key()), None);
}

#[test]
fn clearing_the_cache_forgets_every_handle() {
	let cache = ContactHandleCache::default();
	let handle = contact_handle(&raw_handle_key(), &BOB);
	cache.insert(&handle_key(), handle, BOB, cache.generation());
	cache.clear();
	assert_eq!(cache.get(&handle, &handle_key()), None);
}

#[test]
fn a_full_cache_empties_rather_than_grows() {
	let cache = ContactHandleCache::default();
	for byte in 0..=u16::try_from(HANDLE_CACHE_MAX_ENTRIES).expect("cache size fits in u16") {
		let account = {
			let mut account = [0u8; 32];
			account[..2].copy_from_slice(&byte.to_le_bytes());
			account
		};
		cache.insert(&handle_key(), contact_handle(&raw_handle_key(), &account), account, cache.generation());
	}
	assert_eq!(
		cache.state().entries.len(),
		1,
		"the entry that overflowed the bound is the only one left"
	);
}

#[test]
fn an_answer_from_before_a_clear_is_not_cached() {
	// The race a host lookup runs against a removal: the answer was read
	// before the host signalled, and must not be written back after.
	let cache = ContactHandleCache::default();
	let handle = contact_handle(&raw_handle_key(), &BOB);
	let before = cache.generation();
	cache.clear();
	cache.insert(&handle_key(), handle, BOB, before);
	assert_eq!(cache.get(&handle, &handle_key()), None);
}

#[test]
fn a_known_handle_the_call_does_not_declare_is_caught() {
	let cache = ContactHandleCache::default();
	let handle = contact_handle(&raw_handle_key(), &BOB);
	cache.insert(&handle_key(), handle, BOB, cache.generation());
	let mut call = vec![0x04, 0x00];
	call.extend_from_slice(&handle);

	assert!(cache.has_undeclared_handle(&product("voting.dot"), &call, &[]));
	assert!(!cache.has_undeclared_handle(&product("voting.dot"), &call, &[handle]));
	assert!(!cache.has_undeclared_handle(&product("voting.dot"), &[0x04, 0x00], &[]));
}

#[test]
fn wire_exposes_only_the_contact_interactions_and_game_username_read() {
	// No product reaches contact accounts or the list, and only the game
	// product reaches usernames, which the refusal tests in `runtime/tests.rs`
	// hold for every other product. This asserts the dispatch table itself, so
	// any other `Contacts` method fails here rather than shipping.
	use crate::generated::wire_table::{WIRE_TABLE, WireKind};

	let contacts: Vec<_> = WIRE_TABLE.iter()
		.filter_map(|entry| {
			let ids = match &entry.kind {
				WireKind::Request(ids) | WireKind::Subscription(ids) => ids,
			};
			(ids.trait_id == 20).then_some((ids.method_id, entry.method))
		})
		.collect();
	assert_eq!(
		contacts,
		[
			(0, "contacts_pick"),
			(1, "contacts_usernames"),
			(2, "contacts_pick_many"),
			(3, "contacts_place_labels"),
		],
	);
}

#[test]
fn a_picked_outcome_carries_nothing_but_a_handle() {
	// Encoded width pins the payload: one discriminant plus 32 bytes leaves
	// no room for a name, an account, or a count to ride along.
	let picked = truapi::latest::ContactPickOutcome::Picked {
		handle: truapi::latest::ContactHandle { bytes: contact_handle(&raw_handle_key(), &ALICE) },
	};
	assert_eq!(picked.encode().len(), 33);
}

#[test]
fn the_outcomes_that_disclose_nothing_encode_to_one_byte() {
	// Dismissed and NoContacts carry a discriminant and nothing else.
	assert_eq!(truapi::latest::ContactPickOutcome::Dismissed.encode().len(), 1);
	assert_eq!(truapi::latest::ContactPickOutcome::NoContacts.encode().len(), 1);
}
