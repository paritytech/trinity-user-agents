use super::*;
use crate::{platform::CoreStorage, test_support::StubPlatform};

const WALLET: [u8; 32] = [7; 32];

fn copies() -> (Arc<RenewalListCopies>, Arc<StubPlatform>) {
	let platform = Arc::new(StubPlatform::default());
	(RenewalListCopies::new(platform.clone()), platform)
}

fn product(label: &str) -> ProductId {
	ProductId::for_test(label)
}

fn item(key: u8, size: u64) -> AutoRenewItem {
	AutoRenewItem { key: vec![key; 32], size }
}

/// Store `items` as the Account Holder's answer to a read that starts now.
fn answer(copies: &RenewalListCopies, product_id: &ProductId, items: Vec<AutoRenewItem>) {
	let read = copies.begin_read(WALLET, product_id);
	futures::executor::block_on(copies.store(&read, items)).expect("the stub stores");
}

fn change(copies: &RenewalListCopies, product_id: &ProductId, change: AutoRenewChange) {
	futures::executor::block_on(copies.apply(WALLET, product_id, &change))
		.expect("the stub stores");
}

fn list(
	copies: &RenewalListCopies,
	wallet: [u8; 32],
	product_id: &ProductId,
) -> Option<Vec<AutoRenewItem>> {
	futures::executor::block_on(copies.list(wallet, product_id)).expect("the stub reads")
}

#[test]
fn a_list_has_a_copy_only_after_the_account_holder_sent_it() {
	// No copy has to read as none and not as an empty list, which would tell
	// the product that nothing is renewed. A copy is of one wallet's list for
	// one product.
	let (copies, _) = copies();
	let photos = product("photos.dot");
	let before = list(&copies, WALLET, &photos);

	answer(&copies, &photos, vec![item(1, 6)]);

	assert_eq!(
		(
			before,
			list(&copies, WALLET, &photos),
			list(&copies, WALLET, &product("notes.dot")),
			list(&copies, [8; 32], &photos),
		),
		(None, Some(vec![item(1, 6)]), None, None)
	);
}

#[test]
fn an_answer_from_before_a_change_does_not_replace_the_copy() {
	// The Account Holder answered the read before it accepted the change, so
	// its answer lacks the change. Storing it would show the product a list
	// without the data it has just added.
	let (copies, _) = copies();
	let photos = product("photos.dot");
	answer(&copies, &photos, vec![item(1, 6)]);
	let read = copies.begin_read(WALLET, &photos);

	change(&copies, &photos, AutoRenewChange::On { items: vec![item(2, 4)] });
	futures::executor::block_on(copies.store(&read, vec![item(1, 6)])).expect("the stub stores");

	assert_eq!(list(&copies, WALLET, &photos), Some(vec![item(1, 6), item(2, 4)]));
}

#[test]
fn a_change_follows_the_account_holder_in_the_copy() {
	let (copies, _) = copies();
	let photos = product("photos.dot");
	answer(&copies, &photos, vec![item(1, 6), item(2, 4)]);

	change(&copies, &photos, AutoRenewChange::Off { keys: vec![vec![1; 32]] });
	change(&copies, &photos, AutoRenewChange::On { items: vec![item(2, 4), item(3, 5)] });

	assert_eq!(list(&copies, WALLET, &photos), Some(vec![item(2, 4), item(3, 5)]));
}

#[test]
fn a_change_does_not_create_a_copy() {
	// The Account Holder's list can name more than this change, so a copy
	// made of the change alone would hide the rest. Without a copy the next
	// `list` waits for the Account Holder.
	let (copies, _) = copies();
	let photos = product("photos.dot");

	change(&copies, &photos, AutoRenewChange::On { items: vec![item(1, 6)] });

	assert_eq!(list(&copies, WALLET, &photos), None);
}

#[test]
fn one_background_read_runs_per_list() {
	// A product can request its list many times while the Account Holder is
	// away. Each request would add a statement to the session's channel.
	let (copies, _) = copies();
	let photos = product("photos.dot");

	let first = copies.begin_refresh(WALLET, &photos);
	let second = copies.begin_refresh(WALLET, &photos).is_some();
	let other_list = copies.begin_refresh(WALLET, &product("notes.dot")).is_some();
	drop(first);
	let after_the_first_ended = copies.begin_refresh(WALLET, &photos).is_some();

	assert_eq!((second, other_list, after_the_first_ended), (false, true, true));
}

#[test]
fn copies_this_host_cannot_read_are_discarded() {
	// Bytes in another layout must not block the product: the next list the
	// Account Holder sends is stored again.
	let (copies, platform) = copies();
	let photos = product("photos.dot");
	futures::executor::block_on(platform.write_core_storage(
		CoreStorageKey::RenewalListCopies { root_public_key: WALLET },
		vec![0xff; 8],
	))
	.expect("the stub writes");
	let unreadable = list(&copies, WALLET, &photos);

	answer(&copies, &photos, vec![item(1, 6)]);

	assert_eq!((unreadable, list(&copies, WALLET, &photos)), (None, Some(vec![item(1, 6)])));
}
