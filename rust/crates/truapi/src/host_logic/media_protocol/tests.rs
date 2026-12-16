use super::*;

const NOW: u64 = 1_800_000_000;

fn account(seed: u8) -> schnorrkel::Keypair {
	MiniSecretKey::from_bytes(&[seed; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519)
}

fn fixture(seed: u8, capacity: usize) -> (RuntimeSecrets, VerifiedAdvertisement) {
	let account = account(seed);
	let identity = MediaIdentity {
		network: [0x11; 32],
		product_id: "vox.dot".into(),
		account: account.public.to_bytes(),
	};
	let (encryption_secret, encryption_public) = MediaKem::derive_keypair(&[seed; 32]);
	let keys = RuntimeSecrets {
		identity,
		endpoint_id: [seed; 32],
		encryption_secret,
		encryption_key: encryption_public.to_bytes().into(),
		signing: MiniSecretKey::from_bytes(&[seed.wrapping_add(100); 32])
			.unwrap()
			.expand_to_keypair(ExpansionMode::Ed25519),
		replay: ReplayWindow { capacity, entries: BTreeMap::new(), last_now: 0 },
	};
	let unsigned = keys.unsigned_advertisement(NOW, NOW + 600).unwrap();
	let signature = account
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input())
		.to_bytes();
	let advertisement = unsigned.authenticate(signature, NOW).unwrap();
	(keys, advertisement)
}

fn resign(packet: &mut SealedPacket<'_>, keys: &RuntimeSecrets) {
	packet.signature = keys
		.signing
		.sign_simple(PACKET_SIGNING_CONTEXT, &packet.signing_input())
		.to_bytes();
}

#[test]
fn authority_certification_rejects_unsigned_identity_and_lifetime_substitution() {
	let (keys, advertisement) = fixture(1, 2);
	let fields = &advertisement.0.fields;
	let decoded = decode_unsigned_advertisement(&fields.encode(), &keys.identity, NOW).unwrap();
	let signature = account(1)
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &decoded.account_signing_input())
		.to_bytes();
	let certified = decoded.authenticate(signature, NOW).unwrap();
	assert_eq!(certified.identity(), keys.identity);
	for dimension in 0..3 {
		let mut changed = fields.clone();
		match dimension {
			0 => changed.account = account(2).public.to_bytes(),
			1 => changed.product_id = "other.dot".into(),
			_ => changed.network = [0x22; 32],
		}
		assert_eq!(
			decode_unsigned_advertisement(&changed.encode(), &keys.identity, NOW).unwrap_err(),
			MediaProtocolError::WrongIdentity
		);
	}
	let mut changed = fields.clone();
	changed.expires_at += 1;
	assert_eq!(
		validate_unsigned_advertisement(&changed, &keys.identity, NOW).unwrap_err(),
		MediaProtocolError::InvalidLifetime
	);
	changed.expires_at = NOW + 600;
	changed.encryption_key = [0; 32];
	assert_eq!(
		validate_unsigned_advertisement(&changed, &keys.identity, NOW).unwrap_err(),
		MediaProtocolError::InvalidKey
	);
	let mut trailing = fields.encode();
	trailing.push(0);
	assert_eq!(
		decode_unsigned_advertisement(&trailing, &keys.identity, NOW).unwrap_err(),
		MediaProtocolError::InvalidEncoding
	);
}

#[test]
fn account_certificate_binds_all_identity_dimensions_and_signing_context() {
	let (keys, advertisement) = fixture(1, 2);
	let unsigned = &advertisement.0.fields;
	let signer = account(1);
	let substrate_signature =
		signer.sign_simple(b"substrate", &unsigned.account_signing_input()).to_bytes();
	assert_eq!(
		unsigned.clone().authenticate(substrate_signature, NOW).unwrap_err(),
		MediaProtocolError::InvalidSignature
	);
	let endpoint_signature = keys
		.signing
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input())
		.to_bytes();
	assert_eq!(
		unsigned.clone().authenticate(endpoint_signature, NOW).unwrap_err(),
		MediaProtocolError::InvalidSignature
	);

	for dimension in 0..3 {
		let mut changed = advertisement.0.clone();
		match dimension {
			0 => changed.fields.account = account(2).public.to_bytes(),
			1 => changed.fields.product_id = "other.dot".into(),
			_ => changed.fields.network = [0x22; 32],
		}
		let expected = changed.fields.identity();
		assert_eq!(
			decode_advertisement(&changed.encode(), &expected, NOW).unwrap_err(),
			MediaProtocolError::InvalidSignature
		);
	}
	let mut wrong_expected = keys.identity.clone();
	wrong_expected.account = account(2).public.to_bytes();
	assert_eq!(
		decode_advertisement(&advertisement.0.encode(), &wrong_expected, NOW).unwrap_err(),
		MediaProtocolError::WrongIdentity
	);
}

#[test]
fn signed_certificates_still_reject_noncanonical_products_and_bad_keys() {
	let (_, advertisement) = fixture(1, 2);
	let signer = account(1);
	for case in 0..5 {
		let mut unsigned = advertisement.0.fields.clone();
		let expected = match case {
			0 => {
				unsigned.product_id = "Vox.dot".into();
				MediaProtocolError::InvalidProduct
			},
			1 => {
				unsigned.signing_key = [0; 32];
				MediaProtocolError::InvalidKey
			},
			2 => {
				unsigned.encryption_key = [0; 32];
				MediaProtocolError::InvalidKey
			},
			3 => {
				unsigned.encryption_key = [0; 32];
				unsigned.encryption_key[0] = 1;
				MediaProtocolError::InvalidKey
			},
			_ => {
				unsigned.encryption_key = [0; 32];
				unsigned.encryption_key[31] = 0x80;
				MediaProtocolError::InvalidKey
			},
		};
		let signature = signer
			.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input())
			.to_bytes();
		assert_eq!(unsigned.authenticate(signature, NOW).unwrap_err(), expected);
	}
}

#[test]
fn packet_signatures_and_aead_cover_the_complete_header_and_ciphertext() {
	let (sender, sender_ad) = fixture(1, 2);
	let (recipient, recipient_ad) = fixture(2, 2);
	let wire =
		seal_packet(&sender, &sender_ad, &recipient_ad, b"private SDP", NOW, NOW + 60).unwrap();
	let opened = open_packet(&recipient, &recipient_ad, &wire, NOW).unwrap();
	assert_eq!(opened.plaintext(), b"private SDP");
	assert_eq!(opened.sender().identity(), sender.identity);

	let mut packet = decode_packet(&wire).unwrap();
	packet.header.message_id[0] ^= 1;
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &packet.encode(), NOW).unwrap_err(),
		MediaProtocolError::InvalidSignature
	);
	// Even a valid endpoint signature cannot transplant an old ciphertext
	// under a newly signed header: the header is also HPKE AAD.
	resign(&mut packet, &sender);
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &packet.encode(), NOW).unwrap_err(),
		MediaProtocolError::Decryption
	);

	let mut packet = decode_packet(&wire).unwrap();
	let mut ciphertext = packet.ciphertext.to_vec();
	ciphertext[0] ^= 1;
	packet.ciphertext = &ciphertext;
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &packet.encode(), NOW).unwrap_err(),
		MediaProtocolError::InvalidSignature
	);
	resign(&mut packet, &sender);
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &packet.encode(), NOW).unwrap_err(),
		MediaProtocolError::Decryption
	);
}

#[test]
fn packets_cannot_cross_product_network_account_or_endpoint_routes() {
	let (sender, sender_ad) = fixture(1, 2);
	let (recipient, recipient_ad) = fixture(2, 2);
	let wire =
		seal_packet(&sender, &sender_ad, &recipient_ad, b"offer", NOW, NOW + 60).unwrap();
	for dimension in 0..4 {
		let mut packet = decode_packet(&wire).unwrap();
		let expected = match dimension {
			0 => {
				packet.header.sender.fields.product_id = "other.dot".into();
				MediaProtocolError::WrongIdentity
			},
			1 => {
				packet.header.sender.fields.network = [0x22; 32];
				MediaProtocolError::WrongIdentity
			},
			2 => {
				packet.header.recipient_account = sender.identity.account;
				MediaProtocolError::WrongIdentity
			},
			_ => {
				packet.header.recipient_endpoint = sender.endpoint_id;
				MediaProtocolError::WrongEndpoint
			},
		};
		resign(&mut packet, &sender);
		assert_eq!(
			open_packet(&recipient, &recipient_ad, &packet.encode(), NOW).unwrap_err(),
			expected
		);
	}
	let mut other_product = recipient_ad.0.fields.clone();
	other_product.product_id = "other.dot".into();
	let signature = account(2)
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &other_product.account_signing_input())
		.to_bytes();
	let other_product = other_product.authenticate(signature, NOW).unwrap();
	assert_eq!(
		seal_packet(&sender, &sender_ad, &other_product, b"offer", NOW, NOW + 60).unwrap_err(),
		MediaProtocolError::WrongIdentity
	);
}

#[test]
fn restart_is_fenced_by_both_the_endpoint_and_receiver_secret() {
	let (sender, sender_ad) = fixture(1, 2);
	let (recipient, recipient_ad) = fixture(2, 2);
	let wire =
		seal_packet(&sender, &sender_ad, &recipient_ad, b"offer", NOW, NOW + 60).unwrap();
	let (mut replacement, _) = fixture(3, 2);
	replacement.identity = recipient.identity.clone();
	let unsigned = replacement.unsigned_advertisement(NOW, NOW + 600).unwrap();
	let signature = account(2)
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input())
		.to_bytes();
	let replacement_ad = unsigned.authenticate(signature, NOW).unwrap();
	assert_eq!(
		open_packet(&replacement, &replacement_ad, &wire, NOW).unwrap_err(),
		MediaProtocolError::WrongEndpoint
	);
	let old_opened = open_packet(&recipient, &recipient_ad, &wire, NOW).unwrap();
	assert_eq!(
		replacement.admit_replay(&old_opened, NOW).unwrap_err(),
		MediaProtocolError::WrongEndpoint
	);

	// Fault injection only: even an accidentally reused endpoint ID cannot
	// make the replacement's distinct HPKE secret decrypt captured traffic.
	replacement.endpoint_id = recipient.endpoint_id;
	let unsigned = replacement.unsigned_advertisement(NOW, NOW + 600).unwrap();
	let signature = account(2)
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input())
		.to_bytes();
	let replacement_ad = unsigned.authenticate(signature, NOW).unwrap();
	assert_eq!(
		open_packet(&replacement, &replacement_ad, &wire, NOW).unwrap_err(),
		MediaProtocolError::Decryption
	);
}

#[test]
fn bounded_decoding_rejects_trailing_nonminimal_and_attacker_sized_fields() {
	let (sender, sender_ad) = fixture(1, 2);
	let (recipient, recipient_ad) = fixture(2, 2);
	let mut ad_bytes = sender_ad.0.encode();
	ad_bytes.push(0);
	assert_eq!(
		decode_advertisement(&ad_bytes, &sender.identity, NOW).unwrap_err(),
		MediaProtocolError::InvalidEncoding
	);
	let mut oversized_product = vec![1, 0];
	oversized_product.extend_from_slice(&sender.identity.network);
	Compact(u32::MAX).encode_to(&mut oversized_product);
	assert_eq!(
		decode_advertisement(&oversized_product, &sender.identity, NOW).unwrap_err(),
		MediaProtocolError::SizeLimit
	);
	// Product length 7 must use single-byte compact mode, not two bytes.
	let mut nonminimal = sender_ad.0.encode();
	nonminimal.splice(34..35, [29, 0]);
	assert_eq!(
		decode_advertisement(&nonminimal, &sender.identity, NOW).unwrap_err(),
		MediaProtocolError::InvalidEncoding
	);

	let wire =
		seal_packet(&sender, &sender_ad, &recipient_ad, b"offer", NOW, NOW + 60).unwrap();
	let mut trailing = wire.clone();
	trailing.push(0);
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &trailing, NOW).unwrap_err(),
		MediaProtocolError::InvalidEncoding
	);
	let packet = decode_packet(&wire).unwrap();
	let mut oversized_ciphertext = (&packet.header, &packet.encapsulated_key).encode();
	Compact(u32::MAX).encode_to(&mut oversized_ciphertext);
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &oversized_ciphertext, NOW).unwrap_err(),
		MediaProtocolError::SizeLimit
	);
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &vec![0; MAX_PACKET_BYTES + 1], NOW)
			.unwrap_err(),
		MediaProtocolError::SizeLimit
	);
	assert_eq!(
		seal_packet(
			&sender,
			&sender_ad,
			&recipient_ad,
			&vec![0; MAX_PLAINTEXT_BYTES + 1],
			NOW,
			NOW + 60
		)
		.unwrap_err(),
		MediaProtocolError::SizeLimit
	);
}

#[test]
fn signed_time_limits_fail_closed_at_future_expiry_and_overflow_boundaries() {
	let (keys, advertisement) = fixture(1, 2);
	assert_eq!(
		keys.unsigned_advertisement(NOW, NOW + 601).unwrap_err(),
		MediaProtocolError::InvalidLifetime
	);
	assert_eq!(
		keys.unsigned_advertisement(NOW, NOW).unwrap_err(),
		MediaProtocolError::InvalidLifetime
	);
	assert_eq!(
		keys.unsigned_advertisement(u64::MAX - 60, u64::MAX).unwrap_err(),
		MediaProtocolError::TimeOverflow
	);
	assert_eq!(
		decode_advertisement(&advertisement.0.encode(), &keys.identity, NOW - 31).unwrap_err(),
		MediaProtocolError::Future
	);
	assert_eq!(
		decode_advertisement(&advertisement.0.encode(), &keys.identity, NOW + 631).unwrap_err(),
		MediaProtocolError::Expired
	);
	assert_eq!(
		decode_advertisement(&advertisement.0.encode(), &keys.identity, u64::MAX).unwrap_err(),
		MediaProtocolError::TimeOverflow
	);
	let (recipient, recipient_ad) = fixture(2, 2);
	let wire =
		seal_packet(&keys, &advertisement, &recipient_ad, b"offer", NOW, NOW + 60).unwrap();
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &wire, NOW - 31).unwrap_err(),
		MediaProtocolError::Future
	);
	assert_eq!(
		open_packet(&recipient, &recipient_ad, &wire, NOW + 91).unwrap_err(),
		MediaProtocolError::Expired
	);
	assert_eq!(
		seal_packet(&keys, &advertisement, &recipient_ad, b"offer", NOW, NOW + 61).unwrap_err(),
		MediaProtocolError::InvalidLifetime
	);
	// Both certificates, not only the packet's own lifetime, bound expiry.
	assert_eq!(
		seal_packet(&keys, &advertisement, &recipient_ad, b"offer", NOW + 590, NOW + 620)
			.unwrap_err(),
		MediaProtocolError::InvalidLifetime
	);
}

#[test]
fn replay_capacity_never_evicts_a_live_message_and_skew_is_retained() {
	let (sender, sender_ad) = fixture(1, 2);
	let (mut recipient, recipient_ad) = fixture(2, 1);
	let first =
		seal_packet(&sender, &sender_ad, &recipient_ad, b"first", NOW, NOW + 10).unwrap();
	let second =
		seal_packet(&sender, &sender_ad, &recipient_ad, b"second", NOW, NOW + 60).unwrap();
	let first = open_packet(&recipient, &recipient_ad, &first, NOW).unwrap();
	let second = open_packet(&recipient, &recipient_ad, &second, NOW).unwrap();
	recipient.admit_replay(&first, NOW).unwrap();
	assert_eq!(recipient.admit_replay(&first, NOW).unwrap_err(), MediaProtocolError::Replay);
	assert_eq!(
		recipient.admit_replay(&second, NOW).unwrap_err(),
		MediaProtocolError::ReplayFull
	);
	assert_eq!(
		recipient.admit_replay(&first, NOW + 40).unwrap_err(),
		MediaProtocolError::Replay
	);
	assert_eq!(
		recipient.admit_replay(&second, NOW + 40).unwrap_err(),
		MediaProtocolError::ReplayFull
	);
	assert_eq!(
		recipient.admit_replay(&first, NOW + 41).unwrap_err(),
		MediaProtocolError::Expired
	);
	recipient.admit_replay(&second, NOW + 41).unwrap();
	assert_eq!(
		recipient.admit_replay(&second, NOW + 40).unwrap_err(),
		MediaProtocolError::ClockRegression
	);
	assert_eq!(
		recipient.admit_replay(&second, NOW + 41).unwrap_err(),
		MediaProtocolError::Replay
	);
}

#[test]
fn effective_clock_preserves_fractional_progress_and_forward_corrections() {
	let mut clock = EffectiveClock::new(100, Duration::ZERO);
	assert_eq!(clock.now(90, Duration::from_millis(900)).unwrap(), 100);
	assert_eq!(clock.now(80, Duration::from_millis(1100)).unwrap(), 101);
	assert_eq!(clock.now(200, Duration::from_millis(1200)).unwrap(), 200);
	assert_eq!(clock.now(70, Duration::from_millis(2300)).unwrap(), 201);
	assert_eq!(
		clock.now(500, Duration::from_millis(2200)).unwrap_err(),
		MediaProtocolError::ClockRegression
	);
	assert_eq!(clock.now(70, Duration::from_millis(3300)).unwrap(), 202);
	let mut overflow = EffectiveClock::new(u64::MAX - 1, Duration::ZERO);
	assert_eq!(
		overflow.now(0, Duration::from_secs(2)).unwrap_err(),
		MediaProtocolError::TimeOverflow
	);
}

#[test]
fn golden_scale_records_and_domain_separated_topics() {
	let unsigned = UnsignedAdvertisement {
		version: 1,
		network: [0x11; 32],
		product_id: "vox.dot".into(),
		account: [0x22; 32],
		endpoint_id: [0x33; 32],
		encryption_key: [0x44; 32],
		signing_key: [0x55; 32],
		issued_at: 0x0102030405060708,
		expires_at: 0x1112131415161718,
	};
	let unsigned_bytes = hex::decode(concat!(
		"0100",
		"1111111111111111111111111111111111111111111111111111111111111111",
		"1c766f782e646f74",
		"2222222222222222222222222222222222222222222222222222222222222222",
		"3333333333333333333333333333333333333333333333333333333333333333",
		"4444444444444444444444444444444444444444444444444444444444444444",
		"5555555555555555555555555555555555555555555555555555555555555555",
		"08070605040302011817161514131211",
	))
	.unwrap();
	let mut signing_bytes = b"truapi/media/advertisement/v1".to_vec();
	signing_bytes.extend_from_slice(&unsigned_bytes);
	assert_eq!(unsigned.account_signing_input(), signing_bytes);
	let advertisement = MediaAdvertisement { fields: unsigned, signature: [0x66; 64] };
	let mut advertisement_bytes = unsigned_bytes;
	advertisement_bytes.extend_from_slice(&[0x66; 64]);
	assert_eq!(advertisement.encode(), advertisement_bytes);
	let header = PacketHeader {
		version: 1,
		sender: advertisement,
		recipient_account: [0x77; 32],
		recipient_endpoint: [0x88; 32],
		message_id: [0x99; 32],
		issued_at: 1,
		expires_at: 2,
	};
	let mut header_bytes = vec![1, 0];
	header_bytes.extend_from_slice(&advertisement_bytes);
	header_bytes.extend_from_slice(&[0x77; 32]);
	header_bytes.extend_from_slice(&[0x88; 32]);
	header_bytes.extend_from_slice(&[0x99; 32]);
	header_bytes.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
	assert_eq!(header.encode(), header_bytes);
	let mut info = b"truapi/media/hpke/v1".to_vec();
	info.extend_from_slice(&[0x11; 32]);
	info.extend_from_slice(b"\x1cvox.dot");
	for field in [0x22, 0x33, 0x77, 0x88] {
		info.extend_from_slice(&[field; 32]);
	}
	assert_eq!(hpke_info(&header), info);
	let packet = SealedPacket {
		header,
		encapsulated_key: [0xaa; 32],
		ciphertext: &[1, 2, 3],
		signature: [0xbb; 64],
	};
	let mut packet_bytes = header_bytes;
	packet_bytes.extend_from_slice(&[0xaa; 32]);
	packet_bytes.extend_from_slice(&[12, 1, 2, 3]);
	let mut packet_signing = b"truapi/media/packet/v1".to_vec();
	packet_signing.extend_from_slice(&packet_bytes);
	assert_eq!(packet.signing_input(), packet_signing);
	packet_bytes.extend_from_slice(&[0xbb; 64]);
	assert_eq!(packet.encode(), packet_bytes);

	let identity = MediaIdentity {
		network: [0x11; 32],
		product_id: "vox.dot".into(),
		account: hex::decode(
			"d43593c715fdd31c61141abd04a99fd6822c8558854ccde39a5684e7a56da27d",
		)
		.unwrap()
		.try_into()
		.unwrap(),
	};
	assert_eq!(
		hex::encode(advertisement_topic(&identity).unwrap()),
		"c6b3f9e3eca8bd18aebfc43c01113bdbba23e32e026e3c6673c74f3aa60dc2f1"
	);
	assert_eq!(
		hex::encode(inbox_topic(&identity, &[0x33; 32]).unwrap()),
		"043744fdaed7c307c5354f1fd99a6ac3e1505cb17391ec7eec205f3f2e4c430a"
	);
}
