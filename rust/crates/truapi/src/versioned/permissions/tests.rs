use super::*;
use crate::v02::HostDevicePermissionResponse::{Granted, NotGranted, Restricted};
use parity_scale_codec::Encode;

// A product reads the system block from the discriminant, so each one is part
// of the wire contract.
#[test]
fn a_version_2_answer_keeps_its_discriminants() {
	let answers = [Granted, NotGranted, Restricted]
		.map(|answer| hex::encode(HostDevicePermissionResponse::V2(answer).encode()));

	assert_eq!(answers, ["0100".to_string(), "0101".to_string(), "0102".to_string()]);
}

// Deployed version 1 products decode these bytes.
#[test]
fn a_version_1_answer_keeps_its_bytes() {
	let answers = [false, true].map(|granted| {
		hex::encode(
			HostDevicePermissionResponse::V1(v01::HostDevicePermissionResponse { granted })
				.encode(),
		)
	});

	assert_eq!(answers, ["0000".to_string(), "0001".to_string()]);
}

#[test]
fn a_version_1_caller_reads_a_system_block_as_a_refusal() {
	let answers = [Granted, NotGranted, Restricted]
		.map(|latest| HostDevicePermissionResponse::from_latest(latest, 1));

	assert_eq!(
		answers,
		[true, false, false].map(|granted| HostDevicePermissionResponse::V1(
			v01::HostDevicePermissionResponse { granted }
		))
	);
}

// The error has one shape in both versions, so only its tag tells a version 1
// caller that it can decode it.
#[test]
fn an_error_answers_in_the_version_of_its_caller() {
	let error = v01::GenericError { reason: "storage failed".to_string() };

	let answers =
		[1, 2].map(|target| HostDevicePermissionError::from_latest(error.clone(), target));

	assert_eq!(
		answers,
		[HostDevicePermissionError::V1(error.clone()), HostDevicePermissionError::V2(error)]
	);
}

// A product that sends version 2 asks with the same capability as version 1,
// so the deployed version 1 shape decodes under the new tag.
#[test]
fn a_version_2_request_keeps_the_version_1_payload() {
	let camera = v01::HostDevicePermissionRequest::Camera;

	assert_eq!(
		HostDevicePermissionRequest::V2(camera).encode(),
		[vec![1], camera.encode()].concat()
	);
}
