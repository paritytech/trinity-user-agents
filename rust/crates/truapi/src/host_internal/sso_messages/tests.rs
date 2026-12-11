use super::*;
use crate::{
	host_internal::sso_wire::SsoRequest,
	host_logic::{
		sso::pairing::decrypt_session_statement_data,
		statement_store::{StatementField, build_signed_statement, decode_statement_data},
	},
	test_support::sso_host_and_responder_sessions,
};
use schnorrkel::{ExpansionMode, MiniSecretKey};
use truapi::{
	latest::{
		AutoRenewItem, BulletinAmount, DerivationIndex, HostAccountSignVrfRequest,
		HostSignPayloadData, ProductAccountId, RingLocation,
	},
	v01::{self, RingLocationJunction},
};
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519SecretKey};

fn account() -> ProductAccountId {
	ProductAccountId {
		dot_ns_identifier: ProductId::for_test("myapp.dot"),
		derivation_index: DerivationIndex::Index(7),
	}
}

fn fresh_expiry() -> u64 {
	(current_unix_secs() + 60) << 32
}

fn elapsed_expiry() -> u64 {
	(current_unix_secs() - 60) << 32
}

fn session() -> SsoSessionInfo {
	let mini_secret = MiniSecretKey::from_bytes(&[7; 32]).unwrap();
	let keypair = mini_secret.expand_to_keypair(ExpansionMode::Ed25519);
	let core_secret = X25519SecretKey::from([1; 32]);
	let peer_secret = X25519SecretKey::from([2; 32]);
	SsoSessionInfo {
		ss_secret: keypair.secret.to_bytes(),
		ss_public_key: keypair.public.to_bytes(),
		enc_secret: core_secret.to_bytes(),
		peer_enc_pubkey: X25519PublicKey::from(&peer_secret).to_bytes(),
		identity_account_id: [3; 32],
		session_id_own: [4; 32],
		session_id_peer: [5; 32],
		request_channel: [6; 32],
		response_channel: [7; 32],
		peer_request_channel: [8; 32],
	}
}

#[test]
fn disconnected_message_matches_host_papp_variant_order() {
	let message = RemoteMessage {
		message_id: String::new(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	};

	assert_eq!(message.encode(), vec![0, 0, 0]);
	assert_eq!(message.name(), "Disconnected");
}

#[test]
fn raw_sign_request_uses_remote_message_variant_indices() {
	let message = RemoteMessage::request(
		"m1".to_string(),
		SignRequest::Raw(truapi::latest::HostSignRawRequest {
			account: account(),
			payload: RawPayload::Bytes { bytes: vec![0xde, 0xad] },
		}),
	);
	let encoded = message.encode();

	assert_eq!(&encoded[..3], &[8, b'm', b'1']);
	assert_eq!(encoded[3], 0);
	assert_eq!(encoded[4], 1);
	assert_eq!(encoded[5], 1);
}

#[test]
fn late_remote_message_variants_match_host_papp_order() {
	let ring_location = RingLocation { chain_id: [0; 32], junctions: vec![] };
	let key_handle = ProductAccountId {
		dot_ns_identifier: ProductId::for_test("peopl.dot"),
		derivation_index: DerivationIndex::Index(0),
	};
	let legacy_tx = RemoteMessage::request(
		String::new(),
		CreateTransactionWithLegacyAccountRequest {
			payload: CreateTransactionLegacyPayload::V1(LegacyAccountTxPayload {
				signer: [1; 32],
				genesis_hash: [2; 32],
				call_data: Vec::new(),
				extensions: Vec::new(),
				tx_ext_version: 0,
			}),
		},
	)
	.encode();
	let legacy_raw = RemoteMessage::request(
		String::new(),
		SignRawWithLegacyAccountRequest {
			account: [1; 32],
			data: RawPayload::Bytes { bytes: vec![] },
		},
	)
	.encode();
	let register = RemoteMessage::request(
		String::new(),
		ProductRequest {
			calling_product_id: ProductId::for_test("caller.dot"),
			payload: truapi::latest::HostAccountRegisterRingVrfKeyRequest {
				index: DerivationIndex::Index(0),
				ring: ring_location.clone(),
			},
		},
	)
	.encode();
	let register_response = RemoteMessage {
		message_id: String::new(),
		data: RemoteMessageData::V1(v1::RemoteMessage::RegisterRingVrfKeyResponse(Response {
			responding_to: String::new(),
			payload: Ok([1; 32]),
		})),
	}
	.encode();
	let list = RemoteMessage::request(
		String::new(),
		ProductRequest {
			calling_product_id: ProductId::for_test("caller.dot"),
			payload: truapi::latest::HostAccountListRingVrfKeysRequest {
				owner: ProductId::for_test("peopl.dot"),
				disclosure: truapi::v01::RingVrfKeyDisclosure::Anonymized,
			},
		},
	)
	.encode();
	let list_response = RemoteMessage {
		message_id: String::new(),
		data: RemoteMessageData::V1(v1::RemoteMessage::ListRingVrfKeysResponse(Response {
			responding_to: String::new(),
			payload: Ok(Vec::new()),
		})),
	}
	.encode();
	let sign = RemoteMessage::request(
		String::new(),
		ProductRequest {
			calling_product_id: ProductId::for_test("caller.dot"),
			payload: truapi::latest::HostAccountRingVrfSignRequest { key_handle, message: vec![] },
		},
	)
	.encode();
	let sign_response = RemoteMessage {
		message_id: String::new(),
		data: RemoteMessageData::V1(v1::RemoteMessage::RingVrfSignResponse(Response {
			responding_to: String::new(),
			payload: Ok(Vec::new()),
		})),
	}
	.encode();

	assert_eq!(legacy_tx[..3], [0, 0, 9]);
	assert_eq!(legacy_raw[..3], [0, 0, 10]);
	assert_eq!(register[..3], [0, 0, 18]);
	assert_eq!(register_response[..3], [0, 0, 19]);
	assert_eq!(list[..3], [0, 0, 20]);
	assert_eq!(list_response[..3], [0, 0, 21]);
	assert_eq!(sign[..3], [0, 0, 22]);
	assert_eq!(sign_response[..3], [0, 0, 23]);
	assert_eq!(RingVrfError::RingNotFound.encode()[0], 0);
	assert_eq!(RingVrfError::NotMember.encode()[0], 1);
	assert_eq!(RingVrfError::KeyNotRegistered.encode()[0], 2);
	assert_eq!(RingVrfError::KeyNotInRing.encode()[0], 3);
	assert_eq!(RingVrfError::NotAllowlisted.encode()[0], 4);
	assert_eq!(RingVrfError::Rejected.encode()[0], 5);
	assert_eq!(RingVrfError::Unknown { reason: String::new() }.encode()[0], 6);
}

/// A paired host and its phone run different builds, so the Honour messages
/// retain their indices and layouts, and each side decodes what the other
/// encodes.
#[test]
fn honour_message_indices_27_to_30() {
	let subject = truapi::latest::HonourSubject::DotNs(ProductId::for_test("chess.dot"));
	let caller = ProductId::for_test("caller.dot");
	let operation = ProductRequest {
		calling_product_id: caller.clone(),
		payload: HonourOperation {
			subject: subject.clone(),
			action: truapi::latest::HonourAction::Vote(truapi::latest::HonourDirection::Up),
		},
	};
	let query =
		ProductRequest { calling_product_id: caller, payload: HonourStatusQuery { subject } };
	let response: HonourResponse = Err(HonourError::ChangeTooSoon { available_at: 7 });
	let status: HonourStatusResponse = Ok(truapi::latest::HostHonourStatusSubscribeItem::InBlock {
		action: truapi::latest::HonourAction::Vote(truapi::latest::HonourDirection::Up),
		block_hash: [0x11; 32],
		block_number: 125,
	});
	let response_message = ProductRequest::<HonourOperation>::response_into_message(Response {
		responding_to: "1".to_owned(),
		payload: response,
	});
	let status_message = ProductRequest::<HonourStatusQuery>::response_into_message(Response {
		responding_to: "2".to_owned(),
		payload: status,
	});
	let encoded = |message: &v1::RemoteMessage| {
		hex::encode(
			RemoteMessage { message_id: String::new(), data: RemoteMessageData::V1(message.clone()) }
				.encode(),
		)
	};
	// Message id "", V1, the message index, then its fields.
	let request_fields = format!("28{}0024{}", hex::encode("caller.dot"), hex::encode("chess.dot"));

	assert_eq!(
		hex::encode(RemoteMessage::request(String::new(), operation).encode()),
		format!("00001b{request_fields}0000")
	);
	// Responding to "1", Err, ChangeTooSoon at 7.
	assert_eq!(encoded(&response_message), "00001c043101040700000000000000");
	assert_eq!(
		hex::encode(RemoteMessage::request(String::new(), query).encode()),
		format!("00001d{request_fields}")
	);
	// Responding to "2", Ok, InBlock, Vote, Up, the block hash, block 125.
	assert_eq!(
		encoded(&status_message),
		format!("00001e043200020000{}7d00000000000000", "11".repeat(32))
	);
}

#[test]
fn rfc_0024_requests_match_android_scale_fixtures() {
	let ring = RingLocation {
		chain_id: [7; 32],
		junctions: vec![
			RingLocationJunction::PalletInstance(9),
			RingLocationJunction::CollectionId(b"pop:polkadot.network/people     ".to_vec()),
		],
	};
	let handle = ProductAccountId {
		dot_ns_identifier: ProductId::for_test("peopl.dot"),
		derivation_index: DerivationIndex::Index(0),
	};
	let messages = [
		v1::RemoteMessage::RegisterRingVrfKeyRequest(ProductRequest {
			calling_product_id: ProductId::for_test("game.dot"),
			payload: truapi::latest::HostAccountRegisterRingVrfKeyRequest {
				index: DerivationIndex::Index(4),
				ring: ring.clone(),
			},
		}),
		v1::RemoteMessage::ListRingVrfKeysRequest(ProductRequest {
			calling_product_id: ProductId::for_test("game.dot"),
			payload: truapi::latest::HostAccountListRingVrfKeysRequest {
				owner: ProductId::for_test("peopl.dot"),
				disclosure: truapi::v01::RingVrfKeyDisclosure::PublicKey,
			},
		}),
		v1::RemoteMessage::RingVrfSignRequest(ProductRequest {
			calling_product_id: ProductId::for_test("game.dot"),
			payload: truapi::latest::HostAccountRingVrfSignRequest {
				key_handle: handle,
				message: (0..16).collect(),
			},
		}),
	];
	let expected = [
		"0x122067616d652e646f74000400000007070707070707070707070707070707070707070707070707070707070707070800090180706f703a706f6c6b61646f742e6e6574776f726b2f70656f706c652020202020",
		"0x142067616d652e646f742470656f706c2e646f7401",
		"0x162067616d652e646f742470656f706c2e646f74000000000040000102030405060708090a0b0c0d0e0f",
	];
	for (message, expected) in messages.into_iter().zip(expected) {
		assert_eq!(format!("0x{}", hex::encode(message.encode())), expected);
	}
}

fn sequential_bytes<const N: usize>(start: u8) -> [u8; N] {
	std::array::from_fn(|index| start.wrapping_add(u8::try_from(index).expect("index fits in u8")))
}

#[test]
fn ring_vrf_messages_wire_shape_pin() {
	let context = truapi::latest::ProductProofContext {
		product_id: ProductId::for_test("voting.dot"),
		suffix: DerivationIndex::Index(0),
	};
	let ring_location = RingLocation {
		chain_id: [0x11; 32],
		junctions: vec![
			RingLocationJunction::PalletInstance(67),
			RingLocationJunction::CollectionId(b"pop".to_vec()),
		],
	};
	let key_handle = ProductAccountId {
		dot_ns_identifier: ProductId::for_test("peopl.dot"),
		derivation_index: DerivationIndex::Index(0),
	};

	let alias = RemoteMessage::request(
		"m-alias".to_string(),
		ProductRequest {
			calling_product_id: ProductId::for_test("caller.dot"),
			payload: truapi::latest::HostAccountGetAliasRequest {
				key_handle: key_handle.clone(),
				context: context.clone(),
				ring_location: ring_location.clone(),
			},
		},
	);
	let proof = RemoteMessage::request(
		"m-proof".to_string(),
		ProductRequest {
			calling_product_id: ProductId::for_test("caller.dot"),
			payload: truapi::latest::HostAccountCreateProofRequest {
				key_handle,
				context,
				ring_location,
				message: b"vote".to_vec(),
			},
		},
	);

	assert_host_papp_fixture(
		alias,
		"0x1c6d2d616c69617300032863616c6c65722e646f742470656f706c2e646f74000000000028766f74696e672e646f7400000000001111111111111111111111111111111111111111111111111111111111111111080043010c706f70",
	);
	assert_host_papp_fixture(
		proof,
		"0x1c6d2d70726f6f66000c2863616c6c65722e646f742470656f706c2e646f74000000000028766f74696e672e646f7400000000001111111111111111111111111111111111111111111111111111111111111111080043010c706f7010766f7465",
	);
}

#[test]
fn ring_vrf_response_messages_match_host_papp_fixtures() {
	let contextual_alias =
		HostAccountGetAliasResponse { context: [0x22; 32], alias: vec![0x33, 0x44] };
	let alias_response = RemoteMessage {
		message_id: "r-alias".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::GetAccountAliasResponse(Response {
			responding_to: "m-alias".to_string(),
			payload: Ok(contextual_alias.clone()),
		})),
	};
	let proof_response = RemoteMessage {
		message_id: "r-proof".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::CreateAccountProofResponse(Response {
			responding_to: "m-proof".to_string(),
			payload: Ok(HostAccountCreateProofResponse {
				proof: vec![0x55, 0x66],
				contextual_alias,
				ring_index: 7,
				ring_revision: 9,
			}),
		})),
	};

	assert_host_papp_fixture(
		alias_response,
		"0x1c722d616c69617300041c6d2d616c696173002222222222222222222222222222222222222222222222222222222222222222083344",
	);
	assert_host_papp_fixture(
		proof_response,
		"0x1c722d70726f6f66000d1c6d2d70726f6f660008556622222222222222222222222222222222222222222222222222222222222222220833440700000009000000",
	);
}

/// Pin `message` to the bytes host-papp encodes for it, both ways: the core
/// encodes exactly those bytes, and decodes them back to the same message.
/// A pairing host on host-papp and a wallet on this core must agree on
/// every byte, since the SSO decoder rejects short and trailing input.
///
/// The fixtures come from `@novasamatech/host-papp` 0.12.0's own codec,
/// generated with `scripts/host-papp-fixtures.ts`.
fn assert_host_papp_fixture(message: RemoteMessage, expected: &str) {
	let expected = expected.trim_start_matches("0x");
	assert_eq!(hex::encode(message.encode()), expected);
	assert_eq!(decode_remote_message(&hex::decode(expected).expect("fixture is hex")), Ok(message));
}

#[test]
fn resource_allocation_message_wire_shape_pin() {
	let message = RemoteMessage::request(
		"m-resource".to_string(),
		ResourceAllocationRequest {
			calling_product_id: ProductId::for_test("truapi-playground.dot"),
			resources: vec![
				SsoAllocatableResource::StatementStoreAllowance,
				SsoAllocatableResource::BulletinAllowance,
				SsoAllocatableResource::SmartContractAllowance(DerivationIndex::Index(9)),
				SsoAllocatableResource::AutoSigning,
			],
			on_existing: OnExistingAllowancePolicy::Increase,
		},
	);

	assert_host_papp_fixture(
		message,
		"0x286d2d7265736f757263650005547472756170692d706c617967726f756e642e646f741000010200090000000301",
	);
}

#[test]
fn a_request_from_a_caller_that_is_not_a_product_id_does_not_decode() {
	// The signing host answers an undecodable request with a decoding
	// failure, so a caller id dotNS cannot register never reaches a review
	// or a key derivation.
	let valid = RemoteMessage::request(
		"m-resource".to_string(),
		ResourceAllocationRequest {
			calling_product_id: ProductId::for_test("myapp.dot"),
			resources: vec![SsoAllocatableResource::StatementStoreAllowance],
			on_existing: OnExistingAllowancePolicy::Ignore,
		},
	)
	.encode();
	let caller = valid
		.windows(b"myapp.dot".len())
		.position(|window| window == b"myapp.dot")
		.expect("the caller id is encoded");
	let mut invalid = valid.clone();
	invalid[caller..caller + b"myapp.dot".len()].copy_from_slice(b"my_pp.dot");

	assert!(decode_remote_message(&valid).is_ok());
	assert!(decode_remote_message(&invalid).is_err());
}

#[test]
fn create_transaction_message_wire_shape_pin() {
	let message = RemoteMessage::request(
		"m-product-tx".to_string(),
		CreateTransactionRequest {
			payload: CreateTransactionPayload::V1(SsoProductTxPayload {
				signer: ProductAccountId {
					dot_ns_identifier: ProductId::for_test("truapi-playground.dot"),
					derivation_index: DerivationIndex::Index(0),
				},
				genesis_hash: sequential_bytes(32),
				call_data: vec![0, 0],
				extensions: vec![TxPayloadExtension {
					id: "CheckNonce".to_string(),
					extra: vec![1],
					additional_signed: vec![2, 3],
				}],
				tx_ext_version: 0,
			}),
		},
	);

	assert_host_papp_fixture(
		message,
		"0x306d2d70726f647563742d7478000700547472756170692d706c617967726f756e642e646f740000000000202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f0800000428436865636b4e6f6e6365040108020300",
	);
}

#[test]
fn playground_create_transaction_message_wire_shape_pin() {
	let message = RemoteMessage::request(
		"create-transaction-1".to_string(),
		CreateTransactionRequest {
			payload: CreateTransactionPayload::V1(SsoProductTxPayload {
				signer: ProductAccountId {
					dot_ns_identifier: ProductId::for_test("truapi-playground.dot"),
					derivation_index: DerivationIndex::Index(0),
				},
				genesis_hash: [
					0xbf, 0x04, 0x88, 0xdb, 0xe9, 0xda, 0xa1, 0xde, 0x1c, 0x08, 0xc5, 0xf7, 0x43,
					0xe2, 0x6f, 0xdc, 0x2a, 0x4e, 0xcd, 0x74, 0xcf, 0x87, 0xdd, 0x1b, 0x4b, 0x1e,
					0xeb, 0x99, 0xae, 0x4e, 0xf1, 0x9f,
				],
				call_data: vec![0, 0],
				extensions: vec![],
				tx_ext_version: 0,
			}),
		},
	);

	assert_host_papp_fixture(
		message,
		"0x506372656174652d7472616e73616374696f6e2d31000700547472756170692d706c617967726f756e642e646f740000000000bf0488dbe9daa1de1c08c5f743e26fdc2a4ecd74cf87dd1b4b1eeb99ae4ef19f0800000000",
	);
}

#[test]
fn create_transaction_legacy_message_matches_host_papp_fixture() {
	let message = RemoteMessage::request(
		"m-legacy-tx".to_string(),
		CreateTransactionWithLegacyAccountRequest {
			payload: CreateTransactionLegacyPayload::V1(LegacyAccountTxPayload {
				signer: sequential_bytes(0),
				genesis_hash: sequential_bytes(32),
				call_data: vec![0, 0],
				extensions: vec![TxPayloadExtension {
					id: "CheckNonce".to_string(),
					extra: vec![1],
					additional_signed: vec![2, 3],
				}],
				tx_ext_version: 0,
			}),
		},
	);

	assert_host_papp_fixture(
		message,
		"0x2c6d2d6c65676163792d7478000900000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f0800000428436865636b4e6f6e6365040108020300",
	);
}

#[test]
fn sign_raw_legacy_messages_match_host_papp_fixtures() {
	assert_host_papp_fixture(
		RemoteMessage::request(
			"m-legacy-raw".to_string(),
			SignRawWithLegacyAccountRequest {
				account: sequential_bytes(0),
				data: RawPayload::Bytes { bytes: b"Hi".to_vec() },
			},
		),
		"0x306d2d6c65676163792d726177000a000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f00084869",
	);
	assert_host_papp_fixture(
		RemoteMessage::request(
			"m-legacy-raw-payload".to_string(),
			SignRawWithLegacyAccountRequest {
				account: sequential_bytes(0),
				data: RawPayload::Payload { payload: "<Bytes>Hi</Bytes>".to_string() },
			},
		),
		"0x506d2d6c65676163792d7261772d7061796c6f6164000a000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f01443c42797465733e48693c2f42797465733e",
	);
}

#[test]
fn product_subtree_messages_match_mobile_wire_contract() {
	let request = RemoteMessage::request(
		"request".to_string(),
		ProductSubtreeRequest { product_id: ProductId::for_test("browse.dot") },
	);
	assert_eq!(hex::encode(request.encode()), "1c7265717565737400102862726f7773652e646f74");

	let response = RemoteMessage {
		message_id: "response".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::ProductSubtreeResponse(Response {
			responding_to: "request".to_string(),
			payload: Ok([0xAB; 32]),
		})),
	};
	assert_eq!(
		hex::encode(response.encode()),
		format!("20726573706f6e736500111c7265717565737400{}", "ab".repeat(32))
	);
	let RemoteMessageData::V1(data) = response.data;
	assert_eq!(
		ProductSubtreeRequest::response_from_message(data),
		Some(Response { responding_to: "request".to_string(), payload: Ok([0xAB; 32]) })
	);
}

/// Wallets implement these messages and the signed bytes on their own, so the
/// encodings are pinned here for them to check theirs against.
#[test]
fn session_key_change_messages_match_the_wire_contract() {
	let request = RemoteMessage::request(
		"request".to_string(),
		RotateSessionRequest {
			statement_account_id: [0x11; 32],
			encryption_public_key: [0x22; 32],
			signature: [0x33; 64],
		},
	);
	let answer = |payload: RotateSessionResponse| {
		hex::encode(
			RemoteMessage {
				message_id: "response".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::RotateSessionResponse(Response {
					responding_to: "request".to_string(),
					payload,
				})),
			}
			.encode(),
		)
	};
	let answering = "20726573706f6e7365001a1c72657175657374";

	assert_eq!(
		[
			hex::encode(request.encode()),
			hex::encode(RotateSessionRequest::signed_payload([0xAA; 32], [0x11; 32], [0x22; 32])),
			answer(Ok(())),
			answer(Err(RotateSessionError::Unsupported)),
			answer(Err(RotateSessionError::Replaced)),
			answer(Err(RotateSessionError::Rejected { reason: "no".to_string() })),
		],
		[
			format!(
				"1c726571756573740019{}{}{}",
				"11".repeat(32),
				"22".repeat(32),
				"33".repeat(64)
			),
			format!(
				"547472756170693a726f746174652d73657373696f6e{}{}{}",
				"aa".repeat(32),
				"11".repeat(32),
				"22".repeat(32)
			),
			format!("{answering}00"),
			format!("{answering}0100"),
			format!("{answering}0101"),
			format!("{answering}0102086e6f"),
		]
	);
}

#[test]
fn sign_vrf_messages_match_mobile_wire_contract() {
	let payload = HostAccountSignVrfRequest {
		account: ProductAccountId {
			dot_ns_identifier: ProductId::for_test("browse.dot"),
			derivation_index: DerivationIndex::Index(7),
		},
		transcript_label: b"ctx".to_vec(),
		items: vec![truapi::v01::VrfTranscriptItem {
			label: b"domain".to_vec(),
			value: vec![1, 2],
		}],
	};
	let request = RemoteMessage::request(
		"req".to_string(),
		ProductRequest { calling_product_id: ProductId::for_test("browse.dot"), payload },
	);
	assert_eq!(
		hex::encode(request.encode()),
		"0c726571000e2862726f7773652e646f742862726f7773652e646f7400070000000c6374780418646f6d61696e080102"
	);

	let response = RemoteMessage {
		message_id: "resp".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::SignVrfResponse(Response {
			responding_to: "req".to_string(),
			payload: Ok(VrfSignature { pre_output: [0x11; 32], proof: [0x22; 64] }),
		})),
	};
	assert_eq!(
		hex::encode(response.encode()),
		format!("1072657370000f0c72657100{}{}", "11".repeat(32), "22".repeat(64))
	);
	let RemoteMessageData::V1(data) = response.data;
	std::assert_matches!(
		ProductRequest::<truapi::latest::HostAccountSignVrfRequest>::response_from_message(data),
		Some(Response { payload: Ok(VrfSignature { .. }), .. })
	);
}

#[test]
fn auto_signing_secret_is_fixed_width_on_the_mobile_wire() {
	let message = RemoteMessage {
		message_id: "m".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::ResourceAllocationResponse(Response {
			responding_to: "r".to_string(),
			payload: Ok(vec![SsoAllocationOutcome::Allocated(SsoAllocatedResource::AutoSigning {
				product_root_private_key: sequential_bytes(0),
				ring_vrf_domain_entropy: sequential_bytes(64),
			})]),
		})),
	};
	assert_eq!(
		hex::encode(message.encode()),
		format!(
			"046d0006047200040003{}{}",
			hex::encode(sequential_bytes::<64>(0)),
			hex::encode(sequential_bytes::<32>(64))
		)
	);
}

#[test]
fn remote_message_decoder_rejects_trailing_bytes() {
	let mut encoded = RemoteMessage {
		message_id: "m".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	}
	.encode();
	encoded.push(0);

	assert_eq!(
		decode_remote_message(&encoded),
		Err("invalid SSO remote message: trailing bytes".to_string())
	);
}

#[test]
fn allocated_resource_debug_redacts_private_material_through_all_wrappers() {
	let allowance = SsoAllocatedResource::StatementStoreAllowance {
		slot_account_key: vec![222, 173, 190, 239],
	};
	let allowance_debug = format!("{allowance:?}");
	assert_eq!(allowance_debug, "statement-store-allowance");
	assert!(!allowance_debug.contains("222, 173, 190, 239"));
	assert_eq!(
		allowance.encode(),
		vec![0, 16, 222, 173, 190, 239],
		"custom Debug must not alter the SCALE resource layout",
	);

	let bulletin =
		SsoAllocatedResource::BulletinAllowance { slot_account_key: vec![202, 254, 186, 190] };
	let bulletin_debug = format!("{bulletin:?}");
	assert_eq!(bulletin_debug, "bulletin-allowance");
	assert!(!bulletin_debug.contains("202, 254, 186, 190"));
	assert_eq!(
		bulletin.encode(),
		vec![1, 16, 202, 254, 186, 190],
		"custom Debug must not alter the SCALE resource layout",
	);

	let auto_signing_secret = [0xA5; 64];
	let response = Response {
		responding_to: "secret-test".to_string(),
		payload: Ok(vec![SsoAllocationOutcome::Allocated(SsoAllocatedResource::AutoSigning {
			product_root_private_key: auto_signing_secret,
			ring_vrf_domain_entropy: [0x5A; 32],
		})]),
	};
	let response_debug = format!("{response:?}");
	assert!(response_debug.contains("auto-signing"));
	assert!(!response_debug.contains("165, 165"));

	let session_statement = SsoSessionStatement::RemoteMessages(vec![Ok(
		v1::RemoteMessage::ResourceAllocationResponse(response.clone()),
	)]);
	let statement_debug = format!("{session_statement:?}");
	assert!(statement_debug.contains("ResourceAllocation"));
	assert!(statement_debug.contains("auto-signing"));
	assert!(!statement_debug.contains("165, 165"));

	let remote_message = RemoteMessage {
		message_id: "secret-test".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::ResourceAllocationResponse(response)),
	};
	let message_debug = format!("{remote_message:?}");
	assert!(message_debug.contains("auto-signing"));
	assert!(!message_debug.contains("165, 165"));

	assert!(
		remote_message
			.encode()
			.windows(auto_signing_secret.len())
			.any(|bytes| bytes == &auto_signing_secret[..])
	);
}

#[test]
fn option_bool_matches_host_papp_option_bool_encoding() {
	let mut request = truapi::latest::HostSignPayloadRequest {
		account: account(),
		payload: HostSignPayloadData {
			block_hash: vec![],
			block_number: vec![],
			era: vec![],
			genesis_hash: vec![],
			method: vec![],
			nonce: vec![],
			spec_version: vec![],
			tip: vec![],
			transaction_version: vec![],
			signed_extensions: vec![],
			version: 4,
			asset_id: None,
			metadata_hash: None,
			mode: None,
			with_signed_transaction: parity_scale_codec::OptionBool(Some(true)),
		},
	};
	for (flag, byte) in [(None, 0), (Some(true), 1), (Some(false), 2)] {
		request.payload.with_signed_transaction = parity_scale_codec::OptionBool(flag);
		let expected = hex::decode(format!(
			"246d796170702e646f7400070000000000000000000000000004000000000000{byte:02x}"
		))
		.unwrap();
		assert_eq!(request.encode(), expected);
		assert_eq!(HostSignPayloadRequest::decode(&mut expected.as_slice()).unwrap(), request);
	}
}

#[test]
fn builds_signed_encrypted_outgoing_request_statement() {
	let session = session();
	let remote_message = RemoteMessage::request(
		"remote-1".to_string(),
		SignRequest::Raw(truapi::latest::HostSignRawRequest {
			account: account(),
			payload: RawPayload::Payload { payload: "<Bytes>hello</Bytes>".to_string() },
		}),
	);

	let statement = build_outgoing_request_statement_with_nonce(
		&session,
		"statement-1".to_string(),
		vec![remote_message.clone()],
		99,
		[9; AEAD_NONCE_LEN],
	)
	.unwrap();
	let encrypted = decode_statement_data(&statement).unwrap();
	let decrypted = decrypt_session_statement_data(&session, &encrypted).unwrap();

	let SsoStatementData::Request { request_id, data } = decrypted else {
		panic!("expected request statement data");
	};
	assert_eq!(request_id, "statement-1");
	assert_eq!(data.len(), 1);
	assert_eq!(RemoteMessage::decode(&mut data[0].as_slice()).unwrap(), remote_message);

	let fields = Vec::<StatementField>::decode(&mut statement.as_slice()).unwrap();
	assert_eq!(fields[1], StatementField::Expiry(99));
	assert_eq!(fields[2], StatementField::Channel(session.request_channel));
	assert_eq!(fields[3], StatementField::Topic1(session.session_id_own));
}

#[test]
fn ignores_own_echoed_session_request_statement() {
	let session = session();
	let remote_message = RemoteMessage::request(
		"remote-1".to_string(),
		SignRequest::Raw(truapi::latest::HostSignRawRequest {
			account: account(),
			payload: RawPayload::Payload { payload: "<Bytes>hello</Bytes>".to_string() },
		}),
	);
	let statement = build_outgoing_request_statement_with_nonce(
		&session,
		"statement-1".to_string(),
		vec![remote_message],
		fresh_expiry(),
		[9; AEAD_NONCE_LEN],
	)
	.unwrap();

	let decoded = decode_sso_session_statement(&session, &statement, "statement-1").unwrap();

	assert_eq!(decoded, None);
}

/// A host-built request statement decodes on the responder side into the
/// batched remote messages, and the responder's ack plus response
/// statements resolve the host's pending wait.
#[test]
fn host_request_round_trips_through_responder_statements() {
	let (host_session, responder_session) = sso_host_and_responder_sessions();
	let request = RemoteMessage::request(
		"remote-1".to_string(),
		SignRequest::Raw(truapi::latest::HostSignRawRequest {
			account: account(),
			payload: RawPayload::Payload { payload: "<Bytes>hello</Bytes>".to_string() },
		}),
	);
	let expiry = fresh_expiry();
	let host_statement = build_outgoing_request_statement(
		&host_session,
		"statement-1".to_string(),
		vec![request.clone()],
		expiry,
	)
	.unwrap();

	let incoming = decode_incoming_sso_request(&responder_session, &host_statement)
		.unwrap()
		.expect("responder should surface the host request");
	assert_eq!(
		incoming,
		IncomingSsoRequest {
			request_id: "statement-1".to_string(),
			expires_at_unix_secs: Some(expiry >> 32),
			messages: vec![request],
		}
	);

	let ack = build_signed_session_response_statement(
		&responder_session,
		incoming.request_id.clone(),
		0,
		fresh_expiry(),
	)
	.unwrap();
	assert_eq!(
		decode_sso_session_statement(&host_session, &ack, "statement-1").unwrap(),
		Some(SsoSessionStatement::RequestAccepted)
	);

	let response = RemoteMessage {
		message_id: "resp-1".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::SignResponse(Response {
			responding_to: "remote-1".to_string(),
			payload: Ok(HostSignPayloadResponse {
				signature: vec![9; 64],
				signed_transaction: None,
			}),
		})),
	};
	let response_statement = build_outgoing_request_statement(
		&responder_session,
		"resp-statement-1".to_string(),
		vec![response],
		fresh_expiry(),
	)
	.unwrap();
	let decoded =
		decode_sso_session_statement(&host_session, &response_statement, "statement-1").unwrap();
	assert_eq!(
		decoded,
		Some(SsoSessionStatement::RemoteMessages(vec![Ok(v1::RemoteMessage::SignResponse(
			Response {
				responding_to: "remote-1".to_string(),
				payload: Ok(HostSignPayloadResponse {
					signature: vec![9; 64],
					signed_transaction: None,
				}),
			}
		))]))
	);
}

#[test]
fn responder_ignores_own_echo_and_transport_acks() {
	let (host_session, responder_session) = sso_host_and_responder_sessions();
	let own_statement = build_outgoing_request_statement(
		&responder_session,
		"resp-statement-1".to_string(),
		vec![RemoteMessage {
			message_id: "resp-1".to_string(),
			data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
		}],
		fresh_expiry(),
	)
	.unwrap();
	assert_eq!(decode_incoming_sso_request(&responder_session, &own_statement).unwrap(), None);

	let host_ack = build_signed_session_response_statement(
		&host_session,
		"resp-statement-1".to_string(),
		0,
		fresh_expiry(),
	)
	.unwrap();
	assert_eq!(decode_incoming_sso_request(&responder_session, &host_ack).unwrap(), None);
}

#[test]
fn responder_ignores_expired_host_request() {
	let (host_session, responder_session) = sso_host_and_responder_sessions();
	let stale_statement = build_outgoing_request_statement(
		&host_session,
		"statement-1".to_string(),
		vec![RemoteMessage {
			message_id: "remote-1".to_string(),
			data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
		}],
		elapsed_expiry(),
	)
	.unwrap();

	assert_eq!(decode_incoming_sso_request(&responder_session, &stale_statement).unwrap(), None);
}

#[test]
fn responder_recovers_request_id_from_undecodable_messages() {
	let (host_session, responder_session) = sso_host_and_responder_sessions();
	let encrypted = encrypt_session_statement_data(
		&host_session,
		&SsoStatementData::Request {
			request_id: "statement-1".to_string(),
			data: vec![vec![0xFF, 0xFF, 0xFF]],
		},
	)
	.unwrap();
	let statement =
		build_signed_session_request_statement(&host_session, encrypted, fresh_expiry()).unwrap();

	let error = decode_incoming_sso_request(&responder_session, &statement).unwrap_err();
	assert_eq!(error.request_id.as_deref(), Some("statement-1"));
	assert!(error.reason.contains("invalid SSO remote message"));
}

fn response_ack_statement(session: &SsoSessionInfo, expiry: u64) -> Vec<u8> {
	let encrypted = encrypt_session_statement_data_with_nonce(
		session,
		&SsoStatementData::Response { request_id: "statement-1".to_string(), response_code: 0 },
		[9; AEAD_NONCE_LEN],
	)
	.unwrap();
	build_signed_statement(
		session,
		session.response_channel,
		session.session_id_own,
		encrypted,
		expiry,
	)
	.unwrap()
}

#[test]
fn accepts_own_echoed_session_response_ack() {
	let session = session();
	let statement = response_ack_statement(&session, fresh_expiry());

	let decoded = decode_sso_session_statement(&session, &statement, "statement-1").unwrap();

	assert_eq!(decoded, Some(SsoSessionStatement::RequestAccepted));
}

/// A statement whose expiry is in the past must be ignored even when it
/// would otherwise match the pending request (replay protection).
#[test]
fn ignores_expired_session_response_ack() {
	let session = session();
	let statement = response_ack_statement(&session, elapsed_expiry());

	let decoded = decode_sso_session_statement(&session, &statement, "statement-1").unwrap();

	assert_eq!(decoded, None);
}

#[test]
fn the_resources_every_account_holder_knows_keep_their_v01_encoding() {
	// An Account Holder that predates targets decodes v0.1's
	// `AllocatableResource`, so the four resources it names must encode the
	// same on the inter-host channel.
	let pairs = [
		(
			SsoAllocatableResource::StatementStoreAllowance,
			v01::AllocatableResource::StatementStoreAllowance,
		),
		(SsoAllocatableResource::BulletinAllowance, v01::AllocatableResource::BulletinAllowance),
		(
			SsoAllocatableResource::SmartContractAllowance(DerivationIndex::Index(9)),
			v01::AllocatableResource::SmartContractAllowance(DerivationIndex::Index(9)),
		),
		(SsoAllocatableResource::AutoSigning, v01::AllocatableResource::AutoSigning),
	];
	let (encoded, expected): (Vec<Vec<u8>>, Vec<Vec<u8>>) =
		pairs.into_iter().map(|(sso, v01)| (sso.encode(), v01.encode())).unzip();

	assert_eq!(encoded, expected);
}

#[test]
fn an_account_holder_that_predates_targets_cannot_read_one() {
	// It acknowledges the request with `DecodingFailed`, so the call fails as a
	// whole instead of reading the target as another resource.
	let target = SsoAllocatableResource::BulletinAllowanceTarget(BulletinAmount {
		bytes: 1,
		transactions: 1,
	})
	.encode();

	assert!(
		v01::AllocatableResource::decode(&mut &target[..]).is_err(),
		"a target must not decode as a resource an older Account Holder knows"
	);
}

#[test]
fn a_target_request_and_its_allocation_match_the_wire_contract() {
	let request = RemoteMessage::request(
		"request".to_string(),
		ResourceAllocationRequest {
			calling_product_id: ProductId::for_test("photos.dot"),
			resources: vec![SsoAllocatableResource::BulletinAllowanceTarget(BulletinAmount {
				bytes: 4096,
				transactions: 2,
			})],
			on_existing: OnExistingAllowancePolicy::Ignore,
		},
	);
	assert_eq!(
		hex::encode(request.encode()),
		concat!(
			"1c72657175657374",       // message id
			"00",                     // V1
			"05",                     // ResourceAllocationRequest
			"2870686f746f732e646f74", // product id
			"04",                     // one resource
			"04",                     // BulletinAllowanceTarget
			"0010000000000000",       // bytes
			"02000000",               // transactions
			"00",                     // Ignore
		)
	);

	let response = RemoteMessage {
		message_id: "response".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::ResourceAllocationResponse(Response {
			responding_to: "request".to_string(),
			payload: Ok(vec![SsoAllocationOutcome::Allocated(
				SsoAllocatedResource::BulletinAllowanceTarget { slot_account_key: vec![0xAB; 64] },
			)]),
		})),
	};
	let header = concat!(
		"20726573706f6e7365", // message id
		"00",                 // V1
		"06",                 // ResourceAllocationResponse
		"1c72657175657374",   // responding to
		"00",                 // Ok
		"04",                 // one outcome
		"00",                 // Allocated
		"04",                 // BulletinAllowanceTarget
		"0101",               // a 64-byte key
	);
	assert_eq!(hex::encode(response.encode()), format!("{header}{}", "ab".repeat(64)));
}

#[test]
fn renewal_list_messages_match_the_wire_contract() {
	let set = RemoteMessage::request(
		"request".to_string(),
		ProductRequest {
			calling_product_id: ProductId::for_test("photos.dot"),
			payload: AutoRenewChange::On {
				items: vec![AutoRenewItem { key: vec![0x22; 32], size: 4096 }],
			},
		},
	);
	let header = concat!(
		"1c72657175657374",       // message id
		"00",                     // V1
		"1f",                     // SetAutoRenewRequest
		"2870686f746f732e646f74", // product id
		"00",                     // On
		"04",                     // one item
		"80",                     // a 32-byte key
	);
	assert_eq!(
		hex::encode(set.encode()),
		format!("{header}{}{}", "22".repeat(32), "0010000000000000")
	);

	let outcome = RemoteMessage {
		message_id: "response".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::SetAutoRenewResponse(Response {
			responding_to: "request".to_string(),
			payload: Err(truapi::latest::RemotePreimageSetAutoRenewError::TargetExceeded),
		})),
	};
	assert_eq!(
		hex::encode(outcome.encode()),
		concat!(
			"20726573706f6e7365", // message id
			"00",                 // V1
			"20",                 // SetAutoRenewResponse
			"1c72657175657374",   // responding to
			"01",                 // Err
			"01",                 // TargetExceeded
		)
	);

	let list = RemoteMessage::request(
		"request".to_string(),
		ProductRequest { calling_product_id: ProductId::for_test("photos.dot"), payload: () },
	);
	assert_eq!(
		hex::encode(list.encode()),
		concat!(
			"1c72657175657374",       // message id
			"00",                     // V1
			"21",                     // RenewalListRequest
			"2870686f746f732e646f74", // product id
		)
	);

	let items = Response {
		responding_to: "request".to_string(),
		payload: Ok(vec![AutoRenewItem { key: vec![0x22; 32], size: 4096 }]),
	};
	let answer = RemoteMessage {
		message_id: "response".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::RenewalListResponse(items.clone())),
	};
	let header = concat!(
		"20726573706f6e7365", // message id
		"00",                 // V1
		"22",                 // RenewalListResponse
		"1c72657175657374",   // responding to
		"00",                 // Ok
		"04",                 // one item
		"80",                 // a 32-byte key
	);
	assert_eq!(
		hex::encode(answer.encode()),
		format!("{header}{}{}", "22".repeat(32), "0010000000000000")
	);
	let RemoteMessageData::V1(data) = answer.data;
	assert_eq!(ProductRequest::<()>::response_from_message(data), Some(items));
}

/// A refused acknowledgement reads as a statement of its own, so a reader
/// that waits for something else, such as a disconnect, skips it instead of
/// stopping, while the request it answers learns why it was refused.
#[test]
fn a_refused_acknowledgement_decodes_as_the_refusal() {
	let (host_session, responder_session) = sso_host_and_responder_sessions();
	let refusal = |code: SsoResponseCode| {
		let ack = build_signed_session_response_statement(
			&responder_session,
			"statement-1".to_string(),
			code as u8,
			fresh_expiry(),
		)
		.unwrap();
		decode_sso_session_statement(&host_session, &ack, "statement-1")
	};

	assert_eq!(
		[refusal(SsoResponseCode::DecryptionFailed), refusal(SsoResponseCode::DecodingFailed)],
		[
			Ok(Some(SsoSessionStatement::RequestRefused(SsoResponseCode::DecryptionFailed))),
			Ok(Some(SsoSessionStatement::RequestRefused(SsoResponseCode::DecodingFailed))),
		]
	);
}
