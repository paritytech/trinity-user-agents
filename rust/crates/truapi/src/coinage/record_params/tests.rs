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
