use super::*;

/// A wasm guest returns how its start ended as a number and its host reads the failure
/// back from it. A failure that came back as another would send the core down the wrong
/// path, such as retrying a worker whose entry can never load.
#[test]
fn every_start_failure_survives_the_number_a_wasm_guest_returns() {
	let text = || "failed".to_string();
	let failures =
		[StartError::InvalidEntry, StartError::Engine(text()), StartError::Entry(text())];

	let read_back = failures.each_ref().map(|failure| {
		let number = StartOutcome::from(failure) as u32;
		StartOutcome::try_from(number)
			.expect("the number of an outcome")
			.into_result(text())
	});

	assert_eq!(read_back, failures.map(Err));
}
