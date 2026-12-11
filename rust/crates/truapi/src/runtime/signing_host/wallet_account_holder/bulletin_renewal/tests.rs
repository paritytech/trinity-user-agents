use super::*;

const MIB: u64 = 1 << 20;

fn amount(bytes: u64, transactions: u32) -> api::BulletinAmount {
	api::BulletinAmount { bytes, transactions }
}

/// What a lite person's claim grants on the People chain today.
fn lite_grant() -> api::BulletinAmount {
	amount(4 * MIB, 10)
}

fn product(label: &str) -> ProductId {
	ProductId::for_test(label)
}

fn record(target: api::BulletinAmount) -> ProductRenewals {
	ProductRenewals::new(product("photos.dot"), target)
}

fn authorization(
	expires_at: u32,
	caps: api::BulletinAmount,
	renewed_bytes: u64,
	transactions: u32,
) -> api::BulletinState {
	api::BulletinState {
		authorization: Some(api::BulletinAuthorization {
			expires_at,
			caps,
			stored_bytes: 0,
			renewed_bytes,
			transactions,
		}),
	}
}

fn item(key: u16, size: u64) -> api::AutoRenewItem {
	api::AutoRenewItem { key: [key.to_be_bytes().as_slice(), &[0; 30]].concat(), size }
}

/// A change that turns auto-renew on for `items`, given as key and size.
fn on(items: &[(u16, u64)]) -> AutoRenewChange {
	AutoRenewChange::On { items: items.iter().map(|(key, size)| item(*key, *size)).collect() }
}

fn off(keys: &[u16]) -> AutoRenewChange {
	AutoRenewChange::Off { keys: keys.iter().map(|key| item(*key, 0).key).collect() }
}

/// A change that names `count` items of one byte each, with keys from `first`.
fn on_many(first: u16, count: u16) -> AutoRenewChange {
	AutoRenewChange::On { items: (first..first + count).map(|key| item(key, 1)).collect() }
}

fn due(content_hash: u8, size: u64) -> DueRenewal {
	DueRenewal { content_hash: [content_hash; 32], size }
}

#[test]
fn a_target_takes_the_larger_number_of_claims_of_its_two_dimensions() {
	// 9 MiB need three lite claims by bytes, 25 transactions need three by
	// transactions, and 31 transactions need four: the dimension that needs
	// more claims decides, each quotient rounded up.
	let claims = [amount(9 * MIB, 1), amount(1, 25), amount(9 * MIB, 31), amount(0, 0)]
		.map(|target| claims_for(&target, &lite_grant()));

	assert_eq!(claims, [Some(3), Some(3), Some(4), Some(0)]);
}

#[test]
fn a_grant_without_a_dimension_the_amount_needs_provides_it_with_no_number_of_claims() {
	assert_eq!(claims_for(&amount(1, 1), &amount(4 * MIB, 0)), None);
}

#[test]
fn a_list_grows_only_while_its_sizes_fit_the_target() {
	// Each prepaid renewal takes its item's size from the authorization, so a
	// list larger than the target would name renewals no claim pays for.
	let mut record = record(amount(10, 100));

	let outcomes =
		[record.apply(&on(&[(1, 6)])), record.apply(&on(&[(2, 5)])), record.apply(&on(&[(3, 4)]))];

	assert_eq!(
		(outcomes, record.items),
		(
			[Ok(()), Err(api::RemotePreimageSetAutoRenewError::TargetExceeded), Ok(())],
			vec![item(1, 6), item(3, 4)]
		)
	);
}

#[test]
fn a_request_that_does_not_fit_adds_none_of_its_data() {
	// A product lists the parts of one file together. Adding the parts that
	// fit would renew a file that cannot be read without the others.
	let mut record = record(amount(10, 100));

	let outcome = record.apply(&on(&[(1, 6), (2, 5)]));

	assert_eq!(
		(outcome, record.items),
		(Err(api::RemotePreimageSetAutoRenewError::TargetExceeded), vec![])
	);
}

#[test]
fn data_named_twice_is_listed_once() {
	// A repeated request, or a key repeated in one request, must not count
	// its size twice against the target.
	let mut record = record(amount(10, 100));

	let outcomes = [record.apply(&on(&[(1, 6), (1, 6)])), record.apply(&on(&[(1, 6)]))];

	assert_eq!((outcomes, record.items), ([Ok(()), Ok(())], vec![item(1, 6)]));
}

#[test]
fn listed_data_is_accepted_again_under_a_lower_target() {
	// A product repeats its request at every start. After the person lowered
	// the target the repeat adds nothing, so it must not fail.
	let mut record = record(amount(10, 100));
	assert_eq!(record.apply(&on(&[(1, 6), (2, 4)])), Ok(()));
	record.target = amount(5, 100);

	assert_eq!(record.apply(&on(&[(2, 4), (1, 6)])), Ok(()));
}

#[test]
fn turning_auto_renew_off_frees_the_room_of_the_data() {
	let mut record = record(amount(10, 100));
	assert_eq!(record.apply(&on(&[(1, 6), (2, 4)])), Ok(()));

	let outcomes = [record.apply(&off(&[1, 2, 9])), record.apply(&on(&[(3, 10)]))];

	assert_eq!((outcomes, record.items), ([Ok(()), Ok(())], vec![item(3, 10)]));
}

#[test]
fn a_request_and_a_list_name_at_most_the_limit_of_items() {
	// A request and a list each travel between hosts as one statement, whose
	// size the limit bounds.
	let limit = u16::try_from(api::RENEWAL_LIST_MAX_ITEMS).expect("the limit fits u16");
	let mut record = record(amount(u64::MAX, 100));

	let outcomes = [
		record.apply(&on_many(0, limit + 1)),
		record.apply(&on_many(0, limit)),
		record.apply(&on_many(limit, 1)),
		record.apply(&AutoRenewChange::Off { keys: vec![Vec::new(); usize::from(limit) + 1] }),
	];

	assert_eq!(
		(outcomes, record.items.len()),
		(
			[
				Err(api::RemotePreimageSetAutoRenewError::TooManyKeys),
				Ok(()),
				Err(api::RemotePreimageSetAutoRenewError::ListFull),
				Err(api::RemotePreimageSetAutoRenewError::TooManyKeys),
			],
			api::RENEWAL_LIST_MAX_ITEMS
		)
	);
}

#[test]
fn one_claim_measures_the_grant_before_the_target_bounds_the_claims() {
	// The People chain does not say what a claim grants. Until a claim was
	// measured, one claim is all the wallet may make, however large the target.
	let mut record = record(amount(64 * MIB, 100));
	let before_any_claim = record.claims_left(7, None);
	record.count_claim(7);
	let after_an_unmeasured_claim = record.claims_left(7, None);

	assert_eq!((before_any_claim, after_an_unmeasured_claim), (1, 0));
}

#[test]
fn the_claims_of_one_people_period_grant_at_most_the_target() {
	// 64 MiB take sixteen lite claims. Three were made in period 7, so
	// thirteen are left there, and all sixteen in the next period.
	let mut record = record(amount(64 * MIB, 100));
	for _ in 0..3 {
		record.count_claim(7);
	}
	let grant = lite_grant();

	assert_eq!(
		(record.claims_left(7, Some(&grant)), record.claims_left(8, Some(&grant))),
		(13, 16)
	);
}

#[test]
fn a_target_of_zero_stops_the_claims() {
	let idle = record(amount(0, 0));

	assert_eq!((idle.claims_left(7, None), idle.claims_left(7, Some(&lite_grant()))), (0, 0));
}

#[test]
fn a_target_is_missing_what_the_caps_do_not_reach() {
	let need = Need::Caps(amount(10 * MIB, 20));
	let none = api::BulletinState { authorization: None };

	let missing = [
		need.missing(&none),
		need.missing(&authorization(100, amount(4 * MIB, 10), 0, 0)),
		need.missing(&authorization(100, amount(12 * MIB, 30), 0, 0)),
	];

	assert_eq!(missing, [amount(10 * MIB, 20), amount(6 * MIB, 10), amount(0, 0)]);
}

#[test]
fn renewals_are_paid_from_what_earlier_renewals_and_transactions_left() {
	// Submissions count their bytes apart from renewals, so only the renewed
	// bytes reduce the room. Transactions are counted together.
	let need = Need::RenewalRoom(amount(3 * MIB, 2));

	let missing = need.missing(&authorization(100, amount(4 * MIB, 10), 2 * MIB, 9));

	assert_eq!(missing, amount(MIB, 1));
}

#[test]
fn a_claim_on_a_live_authorization_is_measured_by_what_it_added() {
	let before = authorization(100, amount(4 * MIB, 10), 0, 0);
	let after = authorization(100, amount(12 * MIB, 30), 0, 0);

	assert_eq!(measured_grant(&before, &after, 2), Some(lite_grant()));
}

#[test]
fn a_claim_that_replaced_an_expired_authorization_is_measured_from_zero() {
	// A claim after the expiry creates a new authorization with a new expiry.
	// Subtracting the old caps would hide the grant.
	let before = authorization(100, amount(8 * MIB, 20), 0, 0);
	let after = authorization(300, amount(4 * MIB, 10), 0, 0);

	assert_eq!(measured_grant(&before, &after, 1), Some(lite_grant()));
}

#[test]
fn claims_that_have_not_reached_bulletin_measure_nothing() {
	let state = authorization(100, amount(4 * MIB, 10), 0, 0);
	let none = api::BulletinState { authorization: None };

	assert_eq!((measured_grant(&state, &state, 1), measured_grant(&none, &none, 1)), (None, None));
}

#[test]
fn renewals_the_authorization_cannot_pay_are_left_out_and_counted() {
	// The second renewal does not fit the bytes left after the first, the
	// third does, and no transaction is left for the fourth.
	let (paid, unpaid) = payable(vec![due(1, 6), due(2, 5), due(3, 4), due(4, 0)], &amount(10, 2));

	assert_eq!((paid, unpaid), (vec![due(1, 6), due(3, 4)], 2));
}

#[test]
fn the_renewals_of_a_list_cost_their_sizes_and_one_transaction_each() {
	assert_eq!(renewal_cost(&[due(1, 6), due(2, 5)]), amount(11, 2));
}

#[test]
fn targets_need_what_their_budgets_leave_in_the_period() {
	// With a lite grant, photos claimed twice in period 7 of its four claims
	// (16 MiB); notes asks for 8 MiB, two claims; an empty target needs
	// nothing.
	let mut photos = record(amount(16 * MIB, 10));
	photos.count_claim(7);
	photos.count_claim(7);
	let idle = ProductRenewals::new(product("idle.dot"), amount(0, 0));
	let records = BulletinRecords { grant: Some(lite_grant()), products: vec![photos, idle] };
	let notes = ProductRenewals::new(product("notes.dot"), amount(8 * MIB, 10));

	let needed = [records.claims_still_needed(&notes, 7), records.claims_still_needed(&notes, 8)];

	assert_eq!(needed, [2 + 2, 4 + 2]);
}

#[test]
fn a_requested_target_counts_in_place_of_the_active_one() {
	// Raising photos from 4 MiB to 16 MiB must not count the old target too.
	let records =
		BulletinRecords { grant: Some(lite_grant()), products: vec![record(amount(4 * MIB, 10))] };

	assert_eq!(records.claims_still_needed(&record(amount(16 * MIB, 10)), 7), 4);
}

#[test]
fn without_a_measured_grant_each_target_counts_one_claim() {
	let records = BulletinRecords { grant: None, products: vec![record(amount(64 * MIB, 10))] };
	let notes = ProductRenewals::new(product("notes.dot"), amount(1, 1));

	assert_eq!(records.claims_still_needed(&notes, 7), 2);
}
