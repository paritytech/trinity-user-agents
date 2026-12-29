use uniffi::{Lift, Lower};

use super::*;
use crate::UniFfiTag;

fn lift(bytes: Vec<u8>) -> uniffi::Result<AccountId32> {
	<AccountId32 as Lift<UniFfiTag>>::try_lift(<Vec<u8> as Lower<UniFfiTag>>::lower(bytes))
}

/// The apps pass an exported coin's account on to the payee, so it has to arrive there with the
/// same bytes in the same order.
#[test]
fn an_account_crosses_as_its_bytes() {
	let bytes: [u8; 32] = core::array::from_fn(|index| u8::try_from(index).unwrap());

	let lowered = <AccountId32 as Lower<UniFfiTag>>::lower(AccountId32(bytes));

	assert_eq!(<Vec<u8> as Lift<UniFfiTag>>::try_lift(lowered).unwrap(), bytes);
	assert_eq!(lift(bytes.to_vec()).unwrap(), AccountId32(bytes));
}

#[test]
fn an_account_of_another_length_is_refused() {
	assert!(lift(vec![1; 31]).is_err());
}
