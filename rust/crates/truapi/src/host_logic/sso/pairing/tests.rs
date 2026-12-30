use trinity_stack::{DEFAULT_LINK_BASE, Pointer};
use x25519_dalek::{PublicKey, StaticSecret};

use super::*;
use crate::{
	PairingCode,
	host_logic::{
		root_entropy::RootEntropy, statement_store::statement_public_key_from_secret,
		x25519_seal::SealedBox,
	},
	stack::MAX_DISPLAY_NAME_CHARS,
	test_support::{self, pairing_deeplink_on},
	versioned::IntoLatest,
};

const SS_PUBLIC: [u8; 32] = [
	0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
	0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f,
];

fn x25519_keypair(seed: u8) -> ([u8; 32], [u8; 32]) {
	let secret_bytes = [seed; 32];
	let secret = StaticSecret::from(secret_bytes);
	(secret_bytes, PublicKey::from(&secret).to_bytes())
}

fn runtime_config() -> PairingHostConfig {
	PairingHostConfig::new(
		HostInfo {
			name: "Polkadot Web".to_string(),
			icon: Some("https://example.invalid/dotli.png".to_string()),
			version: Some("1.2.3".to_string()),
			platform: truapi::latest::HostPlatform::Web,
		},
		PlatformInfo { kind: Some("Firefox".to_string()), version: Some("192.32".to_string()) },
		crate::test_support::dot_test_stack(),
		"polkadotapp".to_string(),
	)
	.expect("test runtime config is valid")
}

fn success(public_key: [u8; 32]) -> v2::HandshakeAnswer {
	v2::HandshakeAnswer::Success(Box::new(v2::Success {
		identity_account_id: [8; 32],
		root_account_id: [7; 32],
		identity_chat_private_key: [6; 32],
		sso_enc_pub_key: public_key,
		device_enc_pub_key: public_key,
		root_entropy_source: [5; 32],
	}))
}

fn bootstrap(secret: [u8; 32], public: [u8; 32]) -> PairingBootstrap {
	PairingBootstrap {
		deeplink: "polkadotapp://pair?handshake=00".to_string(),
		topic: [0x11; 32],
		statement_store_public_key: [0x22; 32],
		statement_store_secret: [0x33; 64],
		encryption_public_key: public,
		encryption_secret_key: secret,
	}
}

#[test]
fn pairing_deeplink_carries_raw_x25519_key() {
	let (_, public) = x25519_keypair(1);
	let deeplink = build_pairing_deeplink("polkadotapp", SS_PUBLIC, public, &runtime_config());
	assert!(deeplink.starts_with("polkadotapp://pair?handshake=01"));

	let proposal = decode_pairing_deeplink(&deeplink).unwrap().into_latest();
	assert_eq!(proposal.device.statement_account_id, SS_PUBLIC);
	assert_eq!(proposal.device.encryption_public_key, public);
	assert_eq!(proposal.device.encryption_public_key.len(), 32);
}

#[test]
fn established_session_carries_the_account_the_deeplink_advertises() {
	let identity = generate_pairing_device_identity().unwrap();
	let bootstrap = create_pairing_bootstrap_from_identity(&runtime_config(), identity).unwrap();
	let proposal = decode_pairing_deeplink(&bootstrap.deeplink).unwrap().into_latest();

	let session = establish_sso_session_info(&bootstrap, [0x77; 32], x25519_keypair(3).1).unwrap();

	// The wallet registers the statement-store allowance for the account in
	// the proposal, so the session has to sign with that same account.
	assert_eq!(session.ss_public_key, proposal.device.statement_account_id);
	assert_eq!(
		statement_public_key_from_secret(session.ss_secret).unwrap(),
		proposal.device.statement_account_id
	);
}

#[test]
fn deeplink_decoder_accepts_bare_hex_and_rejects_trailing_bytes() {
	let (_, public) = x25519_keypair(1);
	let deeplink = build_pairing_deeplink("polkadotapp", SS_PUBLIC, public, &runtime_config());
	let hex_payload = deeplink.split("handshake=").nth(1).unwrap();
	assert_eq!(
		decode_pairing_deeplink(hex_payload).unwrap(),
		decode_pairing_deeplink(&deeplink).unwrap()
	);
	std::assert_matches!(
		decode_pairing_deeplink(&format!("{deeplink}00")).unwrap_err(),
		PairingDeeplinkDecodeError::TrailingBytes
	);
}

fn proposal_naming(stacks: &[String]) -> PairingCode {
	PairingCode::from_deeplink(&test_support::deeplink_naming(stacks)).unwrap()
}

/// The deeplink keeps the shape every deployed reader parses, hex after
/// `?handshake=` and nothing after it, and names the stack inside the
/// handshake.
#[test]
fn deeplink_names_the_pairing_host_stack_in_its_handshake() {
	let pointer = test_support::test_stack_pointer(Some(&test_support::TEST_STACK_SECRET));
	let deeplink = pairing_deeplink_on(test_support::signed_test_stack());
	let config = test_support::pairing_config_on(test_support::dot_test_stack());
	let metadata =
		[handshake_metadata(&config), test_support::stack_entries(&[pointer.stack_id()])].concat();
	let proposal = test_support::pairing_proposal(test_support::paired_peer(), metadata);

	assert_eq!(
		deeplink,
		format!("polkadotapp://pair?handshake={}", hex::encode(proposal.encode()))
	);
	assert_eq!(decode_pairing_deeplink(&deeplink).unwrap(), proposal);
}

#[test]
fn the_stack_entry_only_adds_the_stack_id_to_the_prompt() {
	let running = test_support::signed_test_stack();
	let linked = PairingCode::from_deeplink(&pairing_deeplink_on(running.clone())).unwrap();
	let local =
		PairingCode::from_deeplink(&pairing_deeplink_on(test_support::dot_test_stack())).unwrap();
	let mut expected = local.metadata();
	expected.stack = Some(running.id().to_owned());

	assert_eq!(linked.metadata(), expected);
}

#[test]
fn deeplink_of_a_stack_without_a_link_names_no_stack() {
	let VersionedHandshakeProposal::V2(proposal) =
		decode_pairing_deeplink(&pairing_deeplink_on(test_support::dot_test_stack())).unwrap()
	else {
		panic!("a locally generated code must be readable by a V2 host")
	};
	let is_custom = |entry: &v2::MetadataEntry| matches!(entry.0, v2::MetadataKey::Custom(_));

	assert!(
		!proposal.metadata.iter().any(is_custom),
		"another host has no link to compare this stack with: {:?}",
		proposal.metadata
	);
}

fn refusal_from(running: &Stack) -> Result<(), PairingStackRefusal> {
	Err(test_support::test_stack_refusal(running.pointer().unwrap()))
}

#[test]
fn a_signed_stack_matches_by_key_under_any_url() {
	let moved = test_support::test_stack_pointer_at(
		"https://mirror.test.invalid/s",
		Some(&test_support::TEST_STACK_SECRET),
	);

	assert_eq!(
		proposal_naming(&[moved.stack_id()]).require_stack(&test_support::signed_test_stack()),
		Ok(())
	);
}

#[test]
fn signed_stacks_with_different_keys_do_not_match() {
	let running = test_support::signed_test_stack();
	let other = test_support::test_stack_pointer(Some(&test_support::IMPORTED_STACK_SECRET));

	assert_eq!(
		proposal_naming(&[other.stack_id()]).require_stack(&running),
		refusal_from(&running)
	);
}

/// A signed stack opened by its bare URL is named by that URL, so it does not
/// match the key its own link carries. The refusal must not claim the pairing
/// host runs another stack, and opening this host's link there fixes it.
#[test]
fn a_signed_stack_named_by_its_bare_url_is_refused_with_the_link_to_open() {
	let running = test_support::signed_test_stack();
	let refusal = proposal_naming(&[test_support::test_stack_pointer(None).stack_id()])
		.require_stack(&running)
		.unwrap_err();

	assert_eq!(
		refusal.to_string(),
		format!(
			"the pairing host names another stack, or this host's by another link; open {} on it \
			 and scan its new code",
			running.pointer().unwrap().to_link(DEFAULT_LINK_BASE)
		)
	);
}

/// Native hosts show the refusal's name beside their own words, and whoever
/// publishes the descriptor chose it, so it must not break the line, reorder
/// the text around it, reach a terminal as an escape or fill the screen.
#[test]
fn the_refusal_names_this_hosts_stack_by_what_is_safe_to_show() {
	let refused_name = |name: String| {
		let mut descriptor =
			test_support::test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
		descriptor["name"] = name.into();
		let running = test_support::test_stack_reading(
			&descriptor,
			&test_support::test_stack_pointer(Some(&test_support::TEST_STACK_SECRET)),
		);
		let named = test_support::test_stack_pointer(None).stack_id();
		match proposal_naming(&[named]).require_stack(&running) {
			Err(PairingStackRefusal::OtherStack { name, .. }) => name,
			other => panic!("another stack was not refused: {other:?}"),
		}
	};

	assert_eq!(
		refused_name(format!("My\nStack\u{202e}\u{1b}[31m{}", "n".repeat(200))),
		format!("MyStack[31m{}", "n".repeat(MAX_DISPLAY_NAME_CHARS - "MyStack[31m".len()))
	);
	assert_eq!(refused_name("\n\u{202e}\u{1b}".to_owned()), "");
}

/// The stack id is compared raw: an unsigned stack's URL can be longer than
/// the metadata a prompt renders, and would never match once cut. Two URLs
/// whose paths differ only in case are two stacks, since a server may serve
/// different files at them.
#[test]
fn an_unsigned_stack_matches_by_its_normalised_url() {
	let url = format!("https://stack.test.invalid/{}.json", "s".repeat(600));
	let running =
		test_support::test_stack_read_through(&test_support::test_stack_pointer_at(&url, None));
	let same =
		test_support::test_stack_pointer_at(&url.replace("https://stack", "HTTPS://STACK"), None);
	let elsewhere =
		test_support::test_stack_pointer_at("https://other.test.invalid/stack.json", None);
	let other_path = test_support::test_stack_pointer_at(&url.replace("/sss", "/SSS"), None);
	let signed = test_support::test_stack_pointer_at(&url, Some(&test_support::TEST_STACK_SECRET));
	let check = |pointer: &Pointer| proposal_naming(&[pointer.stack_id()]).require_stack(&running);

	assert_eq!(check(&same), Ok(()));
	assert_eq!(check(&elsewhere), refusal_from(&running));
	assert_eq!(check(&other_path), refusal_from(&running));
	assert_eq!(check(&signed), refusal_from(&running));
}

#[test]
fn a_handshake_naming_no_stack_pairs_on_any_stack() {
	assert_eq!(proposal_naming(&[]).require_stack(&test_support::dot_test_stack()), Ok(()));
	assert_eq!(proposal_naming(&[]).require_stack(&test_support::signed_test_stack()), Ok(()));
}

/// Other custom metadata is not a stack, so it cannot refuse a pairing.
#[test]
fn another_custom_entry_is_not_read_as_a_stack() {
	let metadata =
		vec![v2::MetadataEntry(v2::MetadataKey::Custom("seat".to_owned()), "3".to_owned())];
	let proposal = test_support::pairing_proposal(test_support::paired_peer(), metadata);

	assert_eq!(
		test_support::pairing_code(proposal).require_stack(&test_support::signed_test_stack()),
		Ok(())
	);
}

/// A host whose stack has no link cannot show it runs the stack the handshake
/// names, so it refuses rather than pair two hosts on different chains.
#[test]
fn a_host_without_a_stack_link_refuses_a_handshake_that_names_one() {
	let named = test_support::test_stack_pointer(None).stack_id();

	assert_eq!(
		proposal_naming(&[named]).require_stack(&test_support::dot_test_stack()),
		Err(PairingStackRefusal::NoLink)
	);
}

/// A handshake that names another stack beside this host's own is refused,
/// whichever comes first.
#[test]
fn every_stack_a_handshake_names_has_to_match() {
	let running = test_support::signed_test_stack();
	let own = running.id().to_owned();
	let other = test_support::test_stack_pointer(None).stack_id();
	let padded = format!(" {own}");
	for (ids, expected) in [
		([&own, &own], Ok(())),
		([&own, &other], refusal_from(&running)),
		([&other, &own], refusal_from(&running)),
		([&padded, &own], refusal_from(&running)),
	] {
		let v2 = proposal_naming(&ids.map(Clone::clone));
		let entries = ids
			.map(|value| v3::MetadataEntry { key: v3::MetadataKey::Stack, value: value.clone() });
		let proposal =
			v3::HandshakeProposal { device: v2.peer(), metadata: v3::Metadata(entries.into()) };
		let v3 = test_support::pairing_code(VersionedHandshakeProposal::V3(proposal));
		assert_eq!([v2, v3].map(|code| code.require_stack(&running)), [expected.clone(), expected]);
	}
}

#[test]
fn app_handshake_codec_uses_32_byte_ephemeral_key() {
	let (_, public) = x25519_keypair(2);
	let answer = VersionedHandshakeResponse::V2(v2::HandshakeResponse {
		encrypted_message: vec![0xde, 0xad],
		public_key: public,
	});
	assert_eq!(decode_app_handshake_data(&answer.encode()).unwrap(), answer);
}

fn device() -> PairedSsoPeer {
	PairedSsoPeer { statement_account_id: SS_PUBLIC, encryption_public_key: [0xee; 32] }
}

/// The bytes of [`device`] on the wire: the two keys, one after the other.
fn device_bytes() -> Vec<u8> {
	[SS_PUBLIC, [0xee; 32]].concat()
}

#[test]
fn v2_proposal_keeps_its_bytes() {
	let proposal = VersionedHandshakeProposal::V2(v2::HandshakeProposal {
		device: device(),
		metadata: vec![
			v2::MetadataEntry(v2::MetadataKey::HostName, "Web".to_string()),
			v2::MetadataEntry(v2::MetadataKey::Custom("seat".to_string()), "3".to_string()),
			v2::MetadataEntry(v2::MetadataKey::PlatformVersion, "1".to_string()),
		],
	});
	let proposal_bytes = [
		&[0x01][..],
		&device_bytes(),
		// Three entries: HostName "Web", Custom("seat") "3", PlatformVersion "1".
		&[0x0c, 0x01, 0x0c, b'W', b'e', b'b'],
		&[0x00, 0x10, b's', b'e', b'a', b't', 0x04, b'3'],
		&[0x05, 0x04, b'1'],
	]
	.concat();

	assert_eq!(proposal.encode(), proposal_bytes);
}

#[test]
fn v3_proposal_is_one_key_byte_and_one_string_per_entry() {
	let proposal = VersionedHandshakeProposal::V3(v3::HandshakeProposal {
		device: device(),
		metadata: v3::Metadata(vec![
			v3::MetadataEntry { key: v3::MetadataKey::HostName, value: "Web".to_string() },
			v3::MetadataEntry { key: v3::MetadataKey::Stack, value: "dot".to_string() },
		]),
	});
	let bytes = [
		&[0x02][..],
		&device_bytes(),
		&[0x08, 0x00, 0x0c, b'W', b'e', b'b'],
		&[0x04, 0x0c, b'd', b'o', b't'],
	]
	.concat();

	assert_eq!(proposal.encode(), bytes);
	assert_eq!(decode_pairing_deeplink(&hex::encode(bytes)).unwrap(), proposal);
}

/// A V3 reader has to take a code written by a newer host that added a key,
/// or every new key would need a new version.
#[test]
fn v3_reader_drops_an_entry_whose_key_it_does_not_know() {
	let bytes = [
		&[0x02][..],
		&device_bytes(),
		&[0x0c, 0x00, 0x0c, b'W', b'e', b'b'],
		// Key 0x2a is not a key of this reader.
		&[0x2a, 0x08, b'h', b'i'],
		&[0x03, 0x04, b'9'],
	]
	.concat();

	assert_eq!(
		decode_pairing_deeplink(&hex::encode(bytes)).unwrap(),
		VersionedHandshakeProposal::V3(v3::HandshakeProposal {
			device: device(),
			metadata: v3::Metadata(vec![
				v3::MetadataEntry { key: v3::MetadataKey::HostName, value: "Web".to_string() },
				v3::MetadataEntry {
					key: v3::MetadataKey::PlatformVersion,
					value: "9".to_string()
				},
			]),
		})
	);
}

/// A host tells its user to update when the code is newer than it reads, so
/// the version has to come back as a value, not as a decode failure.
#[test]
fn a_version_this_host_does_not_read_is_named_in_the_error() {
	let unsupported = |index: u8| {
		let code = hex::encode([&[index][..], &device_bytes(), &[0x00]].concat());
		match decode_pairing_deeplink(&code) {
			Err(PairingDeeplinkDecodeError::UnsupportedVersion { version }) => Some(version),
			Ok(_) | Err(_) => None,
		}
	};

	assert_eq!(
		(unsupported(0x00), unsupported(0x01), unsupported(0x02), unsupported(0x03)),
		(Some(1), None, None, Some(4))
	);
}

#[test]
fn v2_proposal_upgrades_to_v3_without_its_icon_and_custom_keys() {
	let entry = |key, value: &str| v2::MetadataEntry(key, value.to_string());
	let proposal = VersionedHandshakeProposal::V2(v2::HandshakeProposal {
		device: device(),
		metadata: vec![
			entry(v2::MetadataKey::HostName, "Web"),
			entry(v2::MetadataKey::HostVersion, "1.2.3"),
			entry(v2::MetadataKey::HostIcon, "https://example.invalid/icon.png"),
			entry(v2::MetadataKey::Custom("seat".to_string()), "3"),
			entry(v2::MetadataKey::PlatformType, "Firefox"),
			entry(v2::MetadataKey::PlatformVersion, "192"),
		],
	});
	let entry = |key, value: &str| v3::MetadataEntry { key, value: value.to_string() };

	assert_eq!(
		proposal.into_latest(),
		v3::HandshakeProposal {
			device: device(),
			metadata: v3::Metadata(vec![
				entry(v3::MetadataKey::HostName, "Web"),
				entry(v3::MetadataKey::HostVersion, "1.2.3"),
				entry(v3::MetadataKey::PlatformType, "Firefox"),
				entry(v3::MetadataKey::PlatformVersion, "192"),
			]),
		}
	);
}

#[test]
fn both_reply_versions_carry_the_same_ciphertext_layout() {
	let body =
		v2::HandshakeResponse { encrypted_message: vec![0xde, 0xad], public_key: [0x0a; 32] };
	let replies =
		[VersionedHandshakeResponse::V2(body.clone()), VersionedHandshakeResponse::V3(body)];

	assert_eq!(
		replies.map(|reply| reply.encode()),
		[0x01, 0x02].map(|tag| [&[tag, 0x08, 0xde, 0xad][..], &[0x0a; 32]].concat())
	);
}

#[test]
fn handshake_x25519_chacha_round_trip_and_authentication() {
	let (host_secret, host_public) = x25519_keypair(1);
	let answer = success(x25519_keypair(2).1);
	let mut sealed = answer.encrypt(host_public).unwrap();
	let response = VersionedHandshakeResponse::V2(sealed.clone());

	assert_eq!(response.decrypt(host_secret).unwrap(), answer);
	let last = sealed.encrypted_message.len() - 1;
	sealed.encrypted_message[last] ^= 1;
	assert!(VersionedHandshakeResponse::V2(sealed).decrypt(host_secret).is_err());
}

#[test]
fn pairing_hosts_read_one_plaintext_answer_without_an_inner_version_tag() {
	let (secret, public) = x25519_keypair(1);
	let answer = v2::HandshakeAnswer::Pending(v2::Status::AllowanceAllocation);
	let response = answer.encrypt(public).unwrap();
	let sealed = SealedBox {
		ephemeral_public: X25519PublicKey(response.public_key),
		encrypted: response.encrypted_message,
	};
	assert_eq!(sealed.open(&X25519PrivateKey::from(secret)).unwrap(), [0x00, 0x00]);

	let trailing = SealedBox::seal(X25519PublicKey(public), &[0x00, 0x00, 0xff]).unwrap();
	let response = VersionedHandshakeResponse::V3(v2::HandshakeResponse {
		public_key: trailing.ephemeral_public.0,
		encrypted_message: trailing.encrypted,
	});
	std::assert_matches!(response.decrypt(secret), Err(HandshakeDecryptionError::Decode(_)));
}

#[test]
fn rejects_short_handshake_ciphertext_and_small_order_key() {
	let reply = VersionedHandshakeResponse::V2(v2::HandshakeResponse {
		encrypted_message: vec![0; AEAD_NONCE_LEN + 15],
		public_key: x25519_keypair(2).1,
	});
	std::assert_matches!(reply.decrypt([1; 32]), Err(HandshakeDecryptionError::TooShort));
	let invalid_key = VersionedHandshakeResponse::V3(v2::HandshakeResponse {
		encrypted_message: vec![0; AEAD_NONCE_LEN + 16],
		public_key: [0; 32],
	});
	std::assert_matches!(
		invalid_key.decrypt([1; 32]),
		Err(HandshakeDecryptionError::Decrypt(SealError::LowOrderKey(_)))
	);
}

#[test]
fn rfc0022_entropy_domains_produce_stable_distinct_keys() {
	let entropy = RootEntropy::new([0xAB; 16]);
	let sso = entropy.derive_x25519_keypair(b"sso");
	let chat = entropy.derive_x25519_keypair(b"chat");
	assert_eq!(sso, entropy.derive_x25519_keypair(b"sso"));
	assert_ne!(sso, chat);
	assert_eq!(PublicKey::from(&StaticSecret::from(sso.0)).to_bytes(), sso.1);
	let cross_platform_entropy: [u8; 32] =
		std::array::from_fn(|index| u8::try_from(index + 1).expect("index fits in u8"));
	let cross_platform_entropy = RootEntropy::new(cross_platform_entropy);
	let (sso_secret, _) = cross_platform_entropy.derive_x25519_keypair(b"sso");
	let (chat_secret, _) = cross_platform_entropy.derive_x25519_keypair(b"chat");
	assert_eq!(
		hex::encode(sso_secret),
		"c2c0f3112da0aa390a7d7b644a7f073b80782e49a3240685bc071046d6cc8ad3"
	);
	assert_eq!(
		hex::encode(chat_secret),
		"88705746a9788fb8bc232cc463b243a2828e470b932ce60a16426cc79b4618b1"
	);
}

#[test]
fn generated_bootstrap_uses_matching_x25519_keypair() {
	let generated = create_pairing_bootstrap(&runtime_config()).unwrap();
	assert_eq!(
		PublicKey::from(&StaticSecret::from(generated.encryption_secret_key)).to_bytes(),
		generated.encryption_public_key
	);
	assert_eq!(
		generated.topic,
		bootstrap_topic(generated.statement_store_public_key, generated.encryption_public_key,)
	);
}

#[test]
fn responder_session_mirrors_pairing_session() {
	let host = create_pairing_bootstrap(&runtime_config()).unwrap();
	let (responder_secret, responder_public) =
		RootEntropy::new([0xAB; 16]).derive_x25519_keypair(b"sso");
	let responder = ResponderIdentity {
		statement_secret: [0x44; 64],
		statement_public_key: [0x55; 32],
		encryption_secret_key: responder_secret,
		encryption_public_key: responder_public,
	};
	let responder_session = establish_responder_session_info(
		&responder,
		host.statement_store_public_key,
		host.encryption_public_key,
	)
	.unwrap();
	let host_session =
		establish_sso_session_info(&host, responder.statement_public_key, responder_public)
			.unwrap();

	assert_eq!(responder_session.session_id_own, host_session.session_id_peer);
	assert_eq!(responder_session.session_id_peer, host_session.session_id_own);
	assert_eq!(responder_session.request_channel, host_session.peer_request_channel);
	assert_eq!(peer_response_channel(&responder_session), host_session.response_channel);

	let data =
		SsoStatementData::Request { request_id: "req-1".to_string(), data: vec![vec![0xde, 0xad]] };
	let encrypted = encrypt_session_statement_data(&responder_session, &data).unwrap();
	assert_eq!(decrypt_session_statement_data(&host_session, &encrypted).unwrap(), data);
}

#[test]
fn session_statement_uses_nonce_ciphertext_tag_framing() {
	let (host_secret, host_public) = x25519_keypair(1);
	let (_, peer_public) = x25519_keypair(2);
	let session =
		establish_sso_session_info(&bootstrap(host_secret, host_public), [0x55; 32], peer_public)
			.unwrap();
	let data =
		SsoStatementData::Request { request_id: "req-1".to_string(), data: vec![vec![0xde, 0xad]] };
	let nonce = [9u8; AEAD_NONCE_LEN];
	let encrypted = encrypt_session_statement_data_with_nonce(&session, &data, nonce).unwrap();

	assert_eq!(&encrypted[..AEAD_NONCE_LEN], nonce);
	assert_eq!(encrypted.len(), AEAD_NONCE_LEN + data.encode().len() + 16);
	assert_eq!(decrypt_session_statement_data(&session, &encrypted).unwrap(), data);
}

/// The wallet derives the pairing topic and session channels on its own, so a
/// change on this side alone strands the session. The topic is the mobile
/// vector; the session values were derived from RFC 7748 X25519 and
/// `hashlib.blake2b(digest_size=32)` in Python.
#[test]
fn topic_and_session_channels_match_independent_derivation() {
	let (secret, public) = x25519_keypair(1);
	let session =
		establish_sso_session_info(&bootstrap(secret, public), [0x77; 32], x25519_keypair(2).1)
			.unwrap();

	assert_eq!(
		[bootstrap_topic(SS_PUBLIC, public), session.session_id_own, session.request_channel]
			.map(hex::encode),
		[
			"ec8c8d7993ef1b367a704f34cec0fa1fe01d0a060a918688f26b23e88452a6af",
			"4f88e3f5774d5c3cdf3001f47d3cb1b9553fbfd8275ba04f6efd65bc02eec8d9",
			"2ce4608f63874506b94e61007c1159caec39797e6d0506cd5f17d2d517106cce",
		]
	);
}
