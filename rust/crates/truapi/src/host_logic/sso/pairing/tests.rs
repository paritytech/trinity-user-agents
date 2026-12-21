use trinity_stack::Pointer;
use x25519_dalek::{PublicKey, StaticSecret};

use super::*;
use crate::{
	PairingProposal,
	host_logic::{root_entropy::RootEntropy, statement_store::statement_public_key_from_secret},
	test_support,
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

fn response(public_key: [u8; 32]) -> v2::EncryptedResponse {
	v2::EncryptedResponse::Success(Box::new(v2::Success {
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

	let VersionedHandshakeProposal::V2(proposal) = decode_pairing_deeplink(&deeplink).unwrap();
	assert_eq!(proposal.device.statement_account_id, SS_PUBLIC);
	assert_eq!(proposal.device.encryption_public_key, public);
	assert_eq!(proposal.device.encryption_public_key.len(), 32);
}

#[test]
fn established_session_carries_the_account_the_deeplink_advertises() {
	let identity = generate_pairing_device_identity().unwrap();
	let bootstrap = create_pairing_bootstrap_from_identity(&runtime_config(), identity).unwrap();
	let VersionedHandshakeProposal::V2(proposal) =
		decode_pairing_deeplink(&bootstrap.deeplink).unwrap();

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

fn signed_pointer(secret: &[u8; 32], url: &str) -> Pointer {
	let key = format!("0x{}", hex::encode(trinity_stack::public_key(secret)));
	Pointer::new(url, Some(&key)).unwrap()
}

fn unsigned_pointer(url: &str) -> Pointer {
	Pointer::new(url, None).unwrap()
}

const STACK_URL: &str = "https://stack.test.invalid/stack.json";

fn deeplink_on(stack: Stack) -> String {
	let config = test_support::pairing_config_on(stack);
	build_pairing_deeplink("polkadotapp", SS_PUBLIC, x25519_keypair(1).1, &config)
}

/// The proposal [`deeplink_on`] carries, naming `stacks` after the host's
/// own metadata.
fn proposal_naming(stacks: &[String]) -> VersionedHandshakeProposal {
	let config = test_support::pairing_config_on(test_support::dot_test_stack());
	let stack_entries = stacks.iter().map(|stack| {
		v2::MetadataEntry(v2::MetadataKey::Custom(STACK_METADATA_KEY.to_owned()), stack.clone())
	});
	VersionedHandshakeProposal::V2(v2::Proposal {
		device: v2::Device {
			statement_account_id: SS_PUBLIC,
			encryption_public_key: x25519_keypair(1).1,
		},
		metadata: handshake_metadata(&config).into_iter().chain(stack_entries).collect(),
	})
}

/// The deeplink keeps the shape every deployed reader parses, hex after
/// `?handshake=` and nothing after it, and names the stack inside the
/// handshake.
#[test]
fn deeplink_names_the_pairing_host_stack_in_its_handshake() {
	let pointer = signed_pointer(&test_support::TEST_STACK_SECRET, STACK_URL);
	let deeplink = deeplink_on(test_support::test_stack_read_through(&pointer));
	let proposal = proposal_naming(&[pointer.stack_id()]);

	assert_eq!(
		deeplink,
		format!("polkadotapp://pair?handshake={}", hex::encode(proposal.encode()))
	);
	assert_eq!(decode_pairing_deeplink(&deeplink).unwrap(), proposal);
}

/// A host prompts with the metadata it always showed: the stack entry is not
/// part of it.
#[test]
fn the_stack_entry_leaves_the_prompt_metadata_unchanged() {
	let pointer = signed_pointer(&test_support::TEST_STACK_SECRET, STACK_URL);
	let named = deeplink_on(test_support::test_stack_read_through(&pointer));
	let unnamed = deeplink_on(test_support::dot_test_stack());

	assert_eq!(
		PairingProposal::from_deeplink(&named).unwrap(),
		PairingProposal::from_deeplink(&unnamed).unwrap()
	);
}

#[test]
fn deeplink_of_a_stack_without_a_link_names_no_stack() {
	assert_eq!(
		decode_pairing_deeplink(&deeplink_on(test_support::dot_test_stack())).unwrap(),
		proposal_naming(&[])
	);
}

fn signed_running_stack() -> Stack {
	test_support::test_stack_read_through(&signed_pointer(
		&test_support::TEST_STACK_SECRET,
		STACK_URL,
	))
}

fn refusal_from(running: &Stack) -> Result<(), PairingStackRefusal> {
	Err(PairingStackRefusal::OtherStack {
		name: "Test".to_owned(),
		link: running.pointer().unwrap().to_link(DEFAULT_LINK_BASE),
	})
}

#[test]
fn a_signed_stack_matches_by_key_under_any_url() {
	let moved = signed_pointer(&test_support::TEST_STACK_SECRET, "https://mirror.test.invalid/s");

	assert_eq!(proposal_naming(&[moved.stack_id()]).require_stack(&signed_running_stack()), Ok(()));
}

#[test]
fn signed_stacks_with_different_keys_do_not_match() {
	let running = signed_running_stack();
	let other = signed_pointer(&[0x77; 32], STACK_URL);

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
	let running = signed_running_stack();
	let refusal = proposal_naming(&[unsigned_pointer(STACK_URL).stack_id()])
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
			&signed_pointer(&test_support::TEST_STACK_SECRET, STACK_URL),
		);
		let named = unsigned_pointer(STACK_URL).stack_id();
		match proposal_naming(&[named]).require_stack(&running) {
			Err(PairingStackRefusal::OtherStack { name, .. }) => name,
			other => panic!("another stack was not refused: {other:?}"),
		}
	};

	assert_eq!(
		refused_name(format!("My\nStack\u{202e}\u{1b}[31m{}", "n".repeat(200))),
		format!("MyStack[31m{}", "n".repeat(128 - "MyStack[31m".len()))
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
	let running = test_support::test_stack_read_through(&unsigned_pointer(&url));
	let same = unsigned_pointer(&url.replace("https://stack", "HTTPS://STACK"));
	let elsewhere = unsigned_pointer("https://other.test.invalid/stack.json");
	let other_path = unsigned_pointer(&url.replace("/sss", "/SSS"));
	let signed = signed_pointer(&test_support::TEST_STACK_SECRET, &url);
	let check = |pointer: &Pointer| proposal_naming(&[pointer.stack_id()]).require_stack(&running);

	assert_eq!(check(&same), Ok(()));
	assert_eq!(check(&elsewhere), refusal_from(&running));
	assert_eq!(check(&other_path), refusal_from(&running));
	assert_eq!(check(&signed), refusal_from(&running));
}

#[test]
fn a_handshake_naming_no_stack_pairs_on_any_stack() {
	assert_eq!(proposal_naming(&[]).require_stack(&test_support::dot_test_stack()), Ok(()));
	assert_eq!(proposal_naming(&[]).require_stack(&signed_running_stack()), Ok(()));
}

/// Other custom metadata is not a stack, so it cannot refuse a pairing.
#[test]
fn another_custom_entry_is_not_read_as_a_stack() {
	let VersionedHandshakeProposal::V2(mut proposal) = proposal_naming(&[]);
	proposal
		.metadata
		.push(v2::MetadataEntry(v2::MetadataKey::Custom("seat".to_owned()), "3".to_owned()));

	assert_eq!(
		VersionedHandshakeProposal::V2(proposal).require_stack(&signed_running_stack()),
		Ok(())
	);
}

/// A host whose stack has no link cannot show it runs the stack the handshake
/// names, so it refuses rather than pair two hosts on different chains.
#[test]
fn a_host_without_a_stack_link_refuses_a_handshake_that_names_one() {
	let named = unsigned_pointer(STACK_URL).stack_id();

	assert_eq!(
		proposal_naming(&[named]).require_stack(&test_support::dot_test_stack()),
		Err(PairingStackRefusal::NoLink)
	);
}

/// Another stack cannot hide behind this host's own, whichever comes first.
#[test]
fn every_stack_a_handshake_names_has_to_match() {
	let running = signed_running_stack();
	let own = running.pointer().unwrap().stack_id();
	let other = unsigned_pointer(STACK_URL).stack_id();
	let check = |stack_ids: &[&String]| {
		let stack_ids: Vec<String> = stack_ids.iter().copied().cloned().collect();
		proposal_naming(&stack_ids).require_stack(&running)
	};

	assert_eq!(check(&[&own, &own]), Ok(()));
	assert_eq!(check(&[&own, &other]), refusal_from(&running));
	assert_eq!(check(&[&other, &own]), refusal_from(&running));
}

#[test]
fn app_handshake_codec_uses_32_byte_ephemeral_key() {
	let (_, public) = x25519_keypair(2);
	let answer =
		VersionedHandshakeResponse::V2 { encrypted_message: vec![0xde, 0xad], public_key: public };
	assert_eq!(decode_app_handshake_data(&answer.encode()).unwrap(), answer);
}

#[test]
fn handshake_x25519_chacha_round_trip_and_authentication() {
	let (host_secret, host_public) = x25519_keypair(1);
	let sensitive = response(x25519_keypair(2).1);
	let VersionedHandshakeResponse::V2 { mut encrypted_message, public_key } =
		encrypt_v2_handshake_response(host_public, &sensitive).unwrap();

	assert_eq!(
		decrypt_v2_handshake_response(host_secret, public_key, &encrypted_message).unwrap(),
		sensitive
	);
	let last = encrypted_message.len() - 1;
	encrypted_message[last] ^= 1;
	assert!(decrypt_v2_handshake_response(host_secret, public_key, &encrypted_message).is_err());
}

#[test]
fn rejects_short_handshake_ciphertext_and_small_order_key() {
	assert!(
		decrypt_v2_handshake_response([1; 32], x25519_keypair(2).1, &[0; AEAD_NONCE_LEN + 15],)
			.unwrap_err()
			.contains("too short")
	);
	assert_eq!(
		shared_secret([1; 32], [0; 32]).err().unwrap(),
		format!("invalid X25519 public key {}: a low-order point", hex::encode([0; 32]))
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
