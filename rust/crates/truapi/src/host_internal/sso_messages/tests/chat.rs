//! Fixed SCALE fixtures from #709's message catalog and payload definitions.

use super::*;
use truapi::{
	latest::{HostNativeChatRoute as Route, HostProductDeviceChatError as Error, HostProductDeviceChatRequest as Operation},
	v01::{PaymentTopUpSource as Source, SignedStatement, StatementProof},
	v02::HostNativeChatDevice,
	versioned::account::{HostProductDeviceChatError as WireError, HostProductDeviceChatResponse as WireResponse},
};

const CALLER: &str = "myapp.dot";
const UPPERCASE_CALLER_HEX: &str = "244d594150502e444f54";
const CALLER_HEX: &str = "246d796170702e646f74";

fn assert_709_request<R: SsoRequest>(request: R, catalog_tag: &str, payload_hex: &str) {
	assert_709_message(
		RemoteMessage::request("q".into(), request),
		&format!("047100{catalog_tag}{payload_hex}"),
	);
}

fn assert_709_response<R: SsoRequest>(payload: R::Response, catalog_tag: &str, payload_hex: &str) {
	assert_709_message(
		RemoteMessage {
			message_id: "r".into(),
			data: RemoteMessageData::V1(R::response_into_message(Response {
				responding_to: "q".into(),
				payload,
			})),
		},
		&format!("047200{catalog_tag}0471{payload_hex}"),
	);
}

fn assert_709_message(message: RemoteMessage, expected: &str) {
	assert_eq!(hex::encode(message.encode()), expected);
	assert_eq!(decode_remote_message(&hex::decode(expected).unwrap()).unwrap(), message);
}

#[test]
fn chat_request_versions_and_all_live_operation_ordinals_match_709() {
	let request = |payload| ProductDeviceChatRequest {
		calling_product_id: "MYAPP.DOT".into(),
		payload,
	};
	assert_709_request(
		request(SsoProductDeviceChatOperation::V2(truapi::v02::HostProductDeviceChatRequest::Initialize)),
		"c8",
		&format!("{UPPERCASE_CALLER_HEX}0600"),
	);
	let peer_identity = [0x11; 32];
	let handle = [0x22; 32];
	let peer = "11".repeat(32);
	let opaque = "22".repeat(32);
	let operations = [
		(Operation::Initialize, "00".to_string()),
		(Operation::Bind { username: "bob".into() }, "010c626f62".to_string()),
		(
			Operation::Prepare { peer_identity, route: Route::Device, plaintext: vec![0xde, 0xad] },
			format!("02{peer}0208dead"),
		),
		(
			Operation::Open {
				statement: SignedStatement {
					proof: StatementProof::Sr25519 { signature: [0x33; 64], signer: peer_identity },
					decryption_key: None,
					expiry: None,
					channel: None,
					topics: Vec::new(),
					data: Some(vec![0x99]),
				},
			},
			format!("0300{}{peer}00000000010499", "33".repeat(64)),
		),
		(
			Operation::SendPayment { peer_identity, request_id: "pay".into(), amount_cents: 0x1234 },
			format!("04{peer}0c7061793412000000000000"),
		),
		(Operation::PaymentStatus { operation_id: handle }, format!("05{opaque}")),
		(Operation::ReconcilePayments, "06".to_string()),
		(
			Operation::PrepareAttachments { peer_identity, request_id: "a".into(), text: Some("cap".into()) },
			format!("07{peer}0461010c636170"),
		),
		(Operation::OpenAttachment { attachment_id: handle }, format!("08{opaque}")),
		(Operation::CommitMigration { migration_id: handle }, format!("09{opaque}")),
		(Operation::ContinueOpen { open_id: handle, cursor: 0x1234 }, format!("0a{opaque}34120000")),
		(Operation::ContinueState { state_id: handle, cursor: 7 }, format!("0b{opaque}07000000")),
		(Operation::PaymentDenomination, "0c".to_string()),
	];
	for (operation, encoded) in operations {
		assert_709_request(
			request(SsoProductDeviceChatOperation::V3(operation)),
			"c8",
			&format!("{UPPERCASE_CALLER_HEX}07{encoded}"),
		);
	}
	for removed_version in 0..=5 {
		let frame = hex::decode(format!("047100c8{UPPERCASE_CALLER_HEX}{removed_version:02x}00")).unwrap();
		assert!(decode_remote_message(&frame).is_err());
	}
}

#[test]
fn chat_response_success_and_typed_errors_match_709() {
	assert_709_response::<ProductDeviceChatRequest>(
		Ok(WireResponse::V2(truapi::latest::HostProductDeviceChatResponse {
			device: HostNativeChatDevice {
				identity_account_id: [0x11; 32],
				identity_chat_public_key: [0x22; 32],
				product_account: ProductAccountId {
					dot_ns_identifier: ProductId::for_test(CALLER),
					derivation_index: DerivationIndex::Index(7),
				},
				account_id: [0x33; 32],
				chat_public_key: [0x44; 32],
			},
			peers: Vec::new(),
			binding: None,
			opened: Vec::new(),
			prepared: Vec::new(),
			payments: Vec::new(),
			rich_messages: Vec::new(),
			migration: None,
			migration_id: None,
			open_page: None,
			migration_invitations: Vec::new(),
			state_page: None,
			coinage_cents_unit: Some(42),
		})),
		"c9",
		&format!(
			"0001{}{}{CALLER_HEX}0007000000{}{}{}012a000000000000000000000000000000",
			"11".repeat(32), "22".repeat(32), "33".repeat(32), "44".repeat(32), "00".repeat(11),
		),
	);
	for (index, error) in [
		Error::NotConnected, Error::AccessNotGranted, Error::UserRejected, Error::AllowanceRequired,
		Error::PeerNotReady, Error::OperationConflict, Error::InvalidRequest, Error::InvalidStatement,
		Error::RecipientNotFound, Error::InsufficientBalance, Error::StorageUnavailable,
		Error::NetworkUnavailable, Error::OperationNotFound, Error::AttachmentsUnavailable,
	]
	.into_iter().enumerate()
	{
		assert_709_response::<ProductDeviceChatRequest>(
			Err(WireError::V1(error)), "c9", &format!("0100{index:02x}"),
		);
	}
}

#[test]
fn chat_statement_signing_and_product_allowance_match_709() {
	assert_709_request(
		StatementStoreProductSignRequest {
			calling_product_id: "MYAPP.DOT".into(),
			account_product_id: CALLER.into(),
			derivation_index: DerivationIndex::Index(7),
			payload: vec![0xde, 0xad],
		},
		"ca",
		&format!("{UPPERCASE_CALLER_HEX}{CALLER_HEX}000700000008dead"),
	);
	assert_709_response::<StatementStoreProductSignRequest>(
		Ok([0xab; 64]), "cb", &format!("00{}", "ab".repeat(64)),
	);
	assert_709_response::<StatementStoreProductSignRequest>(Err("no".into()), "cb", "01086e6f");
	assert_709_request(
		ResourceAllocationRequest {
			calling_product_id: ProductId::for_test(CALLER),
			resources: vec![AllocatableResource::ProductStatementStoreAllowance(DerivationIndex::Index(7))],
			on_existing: OnExistingAllowancePolicy::Ignore,
		},
		"05",
		&format!("{CALLER_HEX}0404000700000000"),
	);
	assert_709_response::<ResourceAllocationRequest>(
		Ok(vec![SsoAllocationOutcome::Allocated(SsoAllocatedResource::ProductStatementStoreAllowance)]),
		"06",
		"00040004",
	);
}

#[test]
fn chat_incoming_payment_keeps_pre_033_payload_and_result() {
	for (source, bytes) in [
		(Source::ProductAccount { derivation_index: DerivationIndex::Index(7) }, "000007000000".to_string()),
		(Source::PrivateKey { sr25519_secret_key: [0xab; 64] }, format!("01{}", "ab".repeat(64))),
		(Source::Coins { sr25519_secret_keys: vec![[0xcd; 64]] }, format!("0204{}", "cd".repeat(64))),
	] {
		assert_709_request(
			PaymentTopUpRequest {
				calling_product_id: CALLER.into(),
				payload: PaymentTopUpPayload::V1 { into: Some(3), amount: 0x1234, source },
			},
			"cc",
			&format!("{CALLER_HEX}00010300000034120000000000000000000000000000{bytes}"),
		);
	}
	for (payload, bytes) in [
		(Ok(()), "00"),
		(Err(PaymentTopUpError::InsufficientFunds), "0100"),
		(Err(PaymentTopUpError::InvalidSource), "0101"),
		(Err(PaymentTopUpError::PartialPayment { credited: 7 }), "010207000000000000000000000000000000"),
		(Err(PaymentTopUpError::Unknown { reason: "no".into() }), "0103086e6f"),
	] {
		assert_709_response::<PaymentTopUpRequest>(payload, "cd", bytes);
	}
}
