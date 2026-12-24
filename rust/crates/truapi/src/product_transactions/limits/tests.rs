use truapi::latest::{DurableTransactionName, RetryRules, RetryableFailures};

use super::*;

const NOW: u64 = 1_700_000_000_000;

fn name(group: &str, key: &str) -> DurableTransactionName {
	DurableTransactionName { group: group.into(), key: key.into() }
}

fn rules(max_retries: u8, deadline: Option<u64>) -> RetryRules {
	RetryRules {
		max_retries,
		deadline,
		retry_on: RetryableFailures { expired: true, rejected: true },
	}
}

/// A name of 64 bytes fits, so products can rely on the limit exactly.
#[test]
fn a_name_of_64_bytes_fits() {
	assert_eq!(check_name(&name(&"g".repeat(64), &"k".repeat(64))), Ok(()));
}

/// The RFC limits a group and a key to 64 bytes, so a longer key is refused.
#[test]
fn a_key_of_65_bytes_is_refused() {
	let refused = check_name(&name("group", &"k".repeat(65)));

	assert_eq!(refused, Err(InvalidField::NameTooLong { field: "key", bytes: 65 }));
}

/// "/" is reserved, so a product cannot make two names collide by it.
#[test]
fn a_group_with_a_slash_is_refused() {
	let refused = check_name(&name("a/b", "key"));

	assert_eq!(refused, Err(InvalidField::NameWithSlash { field: "group", value: "a/b".into() }));
}

/// The RFC allows 1 to 4 retries, to protect the user's fees.
#[test]
fn retries_outside_1_to_4_are_refused() {
	let refused: Vec<_> = [0, 1, 4, 5]
		.into_iter()
		.map(|max| check_retry_rules(&rules(max, None), NOW))
		.collect();

	assert_eq!(
		refused,
		vec![Err(InvalidField::MaxRetries(0)), Ok(()), Ok(()), Err(InvalidField::MaxRetries(5))]
	);
}

/// A deadline is at most 6 hours ahead and not in the past.
#[test]
fn a_deadline_lies_within_the_next_6_hours() {
	let six_hours = 6 * 60 * 60 * 1000;
	let checked: Vec<_> = [NOW, NOW + six_hours, NOW + six_hours + 1]
		.into_iter()
		.map(|deadline| check_retry_rules(&rules(1, Some(deadline)), NOW))
		.collect();

	assert_eq!(
		checked,
		vec![
			Err(InvalidField::PastDeadline { deadline: NOW, now: NOW }),
			Ok(()),
			Err(InvalidField::DistantDeadline { deadline: NOW + six_hours + 1, now: NOW }),
		]
	);
}
