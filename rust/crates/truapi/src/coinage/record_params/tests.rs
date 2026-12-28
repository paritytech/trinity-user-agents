use super::*;

#[test]
fn record_params_carry_their_layout_version() {
	let transfer = RecordParams::unbuilt(Call::Transfer, Retry::Until(9));
	let params = transfer.to_params();
	assert_eq!(params.0[0], PARAMS_VERSION);
	assert_eq!(RecordParams::from_params(&params), Some(transfer));

	let mut unknown = params;
	unknown.0[0] = PARAMS_VERSION + 1;
	assert_eq!(RecordParams::from_params(&unknown), None);
}

/// A payment that waits while the app updates is built from its stored parameters. The
/// bytes are the version, the call with the 32 bytes of the account, the retry rule and the
/// token.
#[test]
fn a_stored_payment_to_an_external_account_still_decodes() {
	let account = AccountId32([0xaa; 32]);
	let payment = RecordParams::unbuilt(Call::UnloadToExternal(account), Retry::Until(9));

	let stored = [&[1, 4][..], &[0xaa; 32], &[0], &9u64.to_le_bytes(), &[0]].concat();

	assert_eq!(payment.to_params().0, stored);
	assert_eq!(RecordParams::from_params(&PolicyParams(stored)), Some(payment));
}
