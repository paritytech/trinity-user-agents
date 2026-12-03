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

#[test]
fn a_v01_or_v02_request_drops_the_contacts_it_declared() {
	// v0.3 removed contact substitution. A caller on an older version still
	// fills the field, and the host must not act on it: the handle bytes are
	// signed as they are.
	let payload = |contacts| v01::ProductAccountTxPayload {
		signer: v01::ProductAccountId {
			dot_ns_identifier: crate::ProductId::for_test("myapp.dot"),
			derivation_index: v01::DerivationIndex::Index(0),
		},
		genesis_hash: [1; 32],
		call_data: vec![0x04, 0x00],
		extensions: vec![],
		tx_ext_version: 0,
		contacts,
	};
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
			ProductAccountTxPayload::V1(payload(vec![handle])).into_latest(),
			ProductAccountTxPayload::V2(payload(vec![handle])).into_latest(),
		),
		(expected.clone(), expected)
	);
}

#[test]
fn a_v03_request_carries_no_contacts_field() {
	// The one field v0.3 dropped is `contacts`, so the payload is exactly the
	// v0.1 payload with that vector's length byte gone. An empty vector is one
	// byte, so anything else means a field was added, removed, or reordered.
	let signer = v01::ProductAccountId {
		dot_ns_identifier: crate::ProductId::for_test("myapp.dot"),
		derivation_index: v01::DerivationIndex::Index(0),
	};
	let v01_payload = v01::ProductAccountTxPayload {
		signer: signer.clone(),
		genesis_hash: [1; 32],
		call_data: vec![0x04, 0x00],
		extensions: vec![],
		tx_ext_version: 0,
		contacts: vec![],
	};
	let v03_payload = v03::ProductAccountTxPayload {
		signer,
		genesis_hash: [1; 32],
		call_data: vec![0x04, 0x00],
		extensions: vec![],
		tx_ext_version: 0,
	};
	use parity_scale_codec::Encode;

	assert_eq!(
		v01_payload.encode().len() - v03_payload.encode().len(),
		1,
		"the only difference is the empty `contacts` length byte"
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
