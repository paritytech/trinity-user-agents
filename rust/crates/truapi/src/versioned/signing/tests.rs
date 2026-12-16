use super::*;
use crate::versioned::Versioned;

fn chain_unavailable() -> v02::HostCreateTransactionError {
	v02::HostCreateTransactionError::ChainUnavailable {
		reason: "cannot select a metadata block".to_string(),
	}
}

#[test]
fn chain_unavailable_reaches_a_v02_caller_as_itself() {
	// The variant exists so a product can retry on it alone.
	assert_eq!(
		HostCreateTransactionError::from_latest(chain_unavailable(), 2),
		HostCreateTransactionError::V2(chain_unavailable())
	);
}

#[test]
fn chain_unavailable_reaches_a_v03_caller_as_itself() {
	// v0.3 carries the same error shape as v0.2.
	assert_eq!(
		HostCreateTransactionError::from_latest(chain_unavailable(), 3),
		HostCreateTransactionError::V3(chain_unavailable())
	);
}

#[test]
fn chain_unavailable_reaches_a_v01_caller_as_unknown() {
	// A v0.1 product cannot decode the new variant, so it gets `Unknown`
	// with the same reason.
	assert_eq!(
		HostCreateTransactionError::from_latest(chain_unavailable(), 1),
		HostCreateTransactionError::V1(v01::HostCreateTransactionError::Unknown {
			reason: "cannot select a metadata block".to_string(),
		})
	);
}

#[test]
fn a_v01_error_upgrades_without_becoming_chain_unavailable() {
	// v0.1 has no such variant, so an `Unknown` it reports stays `Unknown`.
	let reason = "cannot select a metadata block".to_string();
	assert_eq!(
		HostCreateTransactionError::V1(v01::HostCreateTransactionError::Unknown {
			reason: reason.clone()
		})
		.into_latest(),
		v02::HostCreateTransactionError::Unknown { reason }
	);
}

#[test]
fn create_transaction_moves_to_v03_as_a_whole() {
	// The client sends the newest request, so a request left on V1 or V2 would
	// hide the v0.3 error from every caller, and a response or error left
	// behind would leave the request's version without a matching leg.
	assert_eq!(
		[
			ProductAccountTxPayload::LATEST,
			HostCreateTransactionResponse::LATEST,
			HostCreateTransactionError::LATEST,
		],
		[3; 3]
	);
}

fn v01_payload(contacts: Vec<v01::ContactHandle>) -> v01::ProductAccountTxPayload {
	v01::ProductAccountTxPayload {
		signer: v01::ProductAccountId {
			dot_ns_identifier: crate::ProductId::for_test("myapp.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
		genesis_hash: [1; 32],
		call_data: vec![0x04, 0x00],
		extensions: vec![],
		tx_ext_version: 0,
		contacts,
	}
}

#[test]
fn a_v01_or_v02_request_drops_the_contacts_it_declared() {
	// A caller on an older version still fills the field, and the host ignores
	// it: the handle bytes are signed as they are.
	let handle = v01::ContactHandle { bytes: [0xEE; 32] };
	let expected = v03::ProductAccountTxPayload {
		signer: v01::ProductAccountId {
			dot_ns_identifier: crate::ProductId::for_test("myapp.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
		genesis_hash: [1; 32],
		call_data: vec![0x04, 0x00],
		extensions: vec![],
		tx_ext_version: 0,
	};

	assert_eq!(
		(
			ProductAccountTxPayload::V1(v01_payload(vec![handle])).into_latest(),
			ProductAccountTxPayload::V2(v01_payload(vec![handle])).into_latest(),
		),
		(expected.clone(), expected)
	);
}

#[test]
fn only_an_older_caller_that_fills_contacts_declares_them() {
	// The host warns about exactly these requests, since it ignores the field.
	let handle = v01::ContactHandle { bytes: [0xEE; 32] };
	let latest = ProductAccountTxPayload::V1(v01_payload(vec![])).into_latest();
	assert_eq!(
		[
			ProductAccountTxPayload::V1(v01_payload(vec![handle])).declares_contacts(),
			ProductAccountTxPayload::V2(v01_payload(vec![handle])).declares_contacts(),
			ProductAccountTxPayload::V1(v01_payload(vec![])).declares_contacts(),
			ProductAccountTxPayload::V3(latest).declares_contacts(),
		],
		[true, true, false, false]
	);
}

#[test]
fn create_transaction_with_legacy_account_stays_on_v01() {
	// A V2 request would fail on every host that does not serve one, so a
	// product that calls only this method keeps reaching older hosts.
	assert_eq!(LegacyAccountTxPayload::LATEST, 1);
}

#[test]
fn v1_keeps_codec_index_zero_so_the_new_version_is_additive() {
	// Reordering the variants would renumber V1 and break every deployed
	// v0.1 peer.
	use parity_scale_codec::Encode;

	let v1 = HostCreateTransactionError::V1(v01::HostCreateTransactionError::Rejected);
	assert_eq!(v1.encode()[0], 0);
	assert_eq!(v1.version(), 1);

	let v2 = HostCreateTransactionError::V2(chain_unavailable());
	assert_eq!(v2.encode()[0], 1);
	let v3 = HostCreateTransactionError::V3(chain_unavailable());
	assert_eq!(v3.encode()[0], 2);
}
