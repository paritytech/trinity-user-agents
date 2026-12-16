use super::*;
use crate::{
	host_logic::media_protocol::{ACCOUNT_SIGNING_CONTEXT, UnsignedAdvertisement},
	runtime::media::tests::multi_interface_candidates,
};
use hpke::{Kem, Serializable, kem::X25519HkdfSha256};
use schnorrkel::{ExpansionMode, MiniSecretKey};

const NOW: u64 = 1_800_000_000;

fn session(seed: u8) -> MediaSessionId {
	MediaSessionId([seed; 32])
}

fn participant(seed: u8) -> MediaParticipantId {
	MediaParticipantId([seed; 32])
}

fn buffered_group(peers: u8) -> GroupEngine {
	let a = advertisement(1, 11);
	let b = advertisement(2, 21);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	for peer_id in 1..=peers {
		caller.create_session(session(peer_id)).unwrap();
		let invite = caller
			.invite(
				session(peer_id),
				participant(peer_id),
				peer(&b),
				vec![b.clone()],
				&tracks(),
				NOW,
			)
			.unwrap();
		let offer = incoming(&relay(&a, &invite, &mut callee));
		callee
			.accept(offer, session(peer_id), participant(peer_id), &tracks(), NOW)
			.unwrap();
	}
	callee
}

#[test]
fn multi_interface_ice_survives_commit_reordering_and_continual_gathering() {
	const IP_SDP: &str = "v=0\r\nc=IN IP4 192.0.2.42\r\n";
	let a = advertisement(1, 11);
	let b = advertisement(2, 21);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	caller.create_session(session(10)).unwrap();
	let invite = caller
		.invite(session(10), participant(11), peer(&b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let offer = incoming(&relay(&a, &invite, &mut callee));
	let accept = callee.accept(offer, session(20), participant(21), &tracks(), NOW).unwrap();
	let commit = relay(&b, &accept, &mut caller);
	let description = caller.local_description(
		session(10),
		participant(11),
		MediaDescription { kind: MediaDescriptionKind::Offer, sdp: IP_SDP.into() },
	);
	assert!(relay(&a, &description, &mut callee).is_empty());
	for generation in 0..4 {
		let mut received = Vec::new();
		for candidate in multi_interface_candidates(generation) {
			// An unpatched V1 peer can still send a full trickled burst.
			let mut sent = Vec::new();
			send(
				&mut sent,
				&b,
				&Wire::IceCandidate {
					group_id: caller.links[0].group,
					link_id: caller.links[0].id,
					candidate: CandidateWire {
						candidate: &candidate.candidate,
						mid: candidate.mid.as_deref(),
						mline_index: candidate.mline_index,
					},
				},
			);
			received.extend(relay(&a, &sent, &mut callee));
		}
		if generation == 0 {
			assert!(received.is_empty());
			assert_eq!(callee.buffered_messages, 65);
			let mut started = relay(&a, &commit, &mut callee).into_iter();
			assert!(matches!(
				started.next(),
				Some(GroupAction::Resolved { resolution: MediaIncomingResolution::Accepted, .. })
			));
			assert!(matches!(started.next(), Some(GroupAction::StartPeer { offerer: false, .. })));
			assert!(
				matches!(started.next(), Some(GroupAction::Description { description, .. }) if description.sdp == IP_SDP)
			);
			received.extend(started);
		}
		assert_eq!(received.len(), 64);
		for (action, expected) in received.iter().zip(multi_interface_candidates(generation)) {
			assert!(
				matches!(action, GroupAction::IceCandidate { session_id, participant_id, candidate }
                    if *session_id == session(20) && *participant_id == participant(21)
                        && candidate.candidate == expected.candidate
                        && candidate.mid == expected.mid && candidate.mline_index == expected.mline_index)
			);
		}
		assert_eq!(callee.buffered_messages, 0);
		assert_eq!(callee.buffered_bytes, 0);
		assert!(!callee.links[0].ended);
	}
}

#[test]
fn multi_candidate_call_uses_at_most_ten_statements_per_side() {
	fn statements(actions: &[GroupAction]) -> usize {
		actions
			.iter()
			.filter(|action| matches!(action, GroupAction::Send { .. }))
			.count()
	}
	let a = advertisement(1, 11);
	let b = advertisement(2, 21);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	caller.create_session(session(10)).unwrap();
	let invite = caller
		.invite(session(10), participant(11), peer(&b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let offer = incoming(&relay(&a, &invite, &mut callee));
	let accept = callee.accept(offer, session(20), participant(21), &tracks(), NOW).unwrap();
	let commit = relay(&b, &accept, &mut caller);
	relay(&a, &commit, &mut callee);
	let mut caller_count = statements(&invite) + statements(&commit);
	let mut callee_count = statements(&accept);
	for (engine, session, participant, kind, count) in [
		(&mut caller, session(10), participant(11), MediaDescriptionKind::Offer, &mut caller_count),
		(
			&mut callee,
			session(20),
			participant(21),
			MediaDescriptionKind::Answer,
			&mut callee_count,
		),
	] {
		*count += statements(&engine.local_description(
			session,
			participant,
			MediaDescription { kind, sdp: "v=0\r\n".into() },
		));
		for candidate in multi_interface_candidates(0) {
			*count += statements(&engine.local_candidate(session, participant, candidate, NOW));
		}
		*count += statements(&engine.end_session(session));
	}
	// Each Send is one sealed packet and one statement submission, including
	// setup and independent teardown from each side, even under a late burst.
	assert_eq!(caller_count, 10);
	assert_eq!(callee_count, 9);
}

#[test]
fn description_and_call_bytes_fit_statement_allowance() {
	let mut sdp = IP_SDP.to_owned();
	for index in 0..79 {
		sdp.push_str(&format!(
			"a=candidate:{index} 1 udp 2122260223 2001:db8:1234:5678:abcd:ef01:2345:6789 49152 typ relay raddr 2001:db8:1234:5678:abcd:ef01:2345:6788 rport 49153 generation 0\r\n"
		));
	}
	sdp.push_str("m=video 9 UDP/TLS/RTP/SAVPF 96\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n");
	assert!(sdp.len() < MAX_DESCRIPTION / 4);
	let description_bytes = (
		VERSION,
		Wire::Description {
			group_id: GroupId([1; 32]),
			link_id: LinkId([2; 32]),
			description: DescriptionWire { kind: MediaDescriptionKind::Offer, sdp: &sdp },
		},
	)
		.encoded_size();
	let candidate_bytes = (
		VERSION,
		Wire::IceCandidate {
			group_id: GroupId([1; 32]),
			link_id: LinkId([2; 32]),
			candidate: CandidateWire {
				candidate: &"x".repeat(MAX_CANDIDATE),
				mid: Some(&"x".repeat(MAX_MID)),
				mline_index: Some(0),
			},
		},
	)
		.encoded_size();
	// A conservative 2 KiB per statement covers the maximum endpoint
	// certificate, packet header, HPKE tag, signatures and statement fields.
	// Four 128-byte controls also overcount the answerer's three controls.
	let call_bytes = 2 * (description_bytes + 6 * candidate_bytes + 4 * 128 + 10 * 2048);
	assert!(call_bytes < 512_000 / 4);
	let maximum_sdp_call_bytes = call_bytes + 2 * (MAX_DESCRIPTION - sdp.len());
	assert!(maximum_sdp_call_bytes < 512_000 / 2);
	println!(
		"79-candidate SDP: {} bytes; two-sided call bound: {call_bytes} bytes; maximum-SDP call bound: {maximum_sdp_call_bytes} bytes",
		sdp.len()
	);
}

#[test]
fn frozen_v1_vectors_are_shared_by_025_and_030() {
	let group_id = GroupId([1; 32]);
	let link_id = LinkId([2; 32]);
	let vectors = [
		(
			Wire::Invite { group_id, link_id, expires_at: 60, tracks: off_remote() },
			0,
			"3c00000000000000000000",
		),
		(Wire::Accept { group_id, link_id, tracks: off_remote() }, 1, "000000"),
		(Wire::Commit { group_id, link_id }, 2, ""),
		(Wire::Resolve { group_id, link_id, reason: Reason::Busy }, 3, "01"),
		(
			Wire::Introduce {
				group_id,
				introduction_id: link_id,
				expires_at: 60,
				peer_advertisement: &[3],
			},
			4,
			"3c000000000000000403",
		),
		(
			Wire::Propose {
				group_id,
				introduction_id: link_id,
				expires_at: 60,
				tracks: off_remote(),
			},
			5,
			"3c00000000000000000000",
		),
		(
			Wire::Description {
				group_id,
				link_id,
				description: DescriptionWire { kind: MediaDescriptionKind::Offer, sdp: "v=0\r\n" },
			},
			6,
			"0014763d300d0a",
		),
		(
			Wire::Description {
				group_id,
				link_id,
				description: DescriptionWire { kind: MediaDescriptionKind::Answer, sdp: "v=0\r\n" },
			},
			6,
			"0114763d300d0a",
		),
		(
			Wire::IceCandidate {
				group_id,
				link_id,
				candidate: CandidateWire {
					candidate: "candidate:x",
					mid: Some("0"),
					mline_index: Some(0),
				},
			},
			7,
			"2c63616e6469646174653a78010430010000",
		),
		(Wire::Leave { group_id, link_id }, 8, ""),
		(Wire::Refresh { group_id, link_id }, 9, ""),
	];
	for (wire, ordinal, suffix) in vectors {
		// Explicit V1 fixture bytes, independent of the encoder. Both host
		// lines pin this same profile; embedded SDP needs no new variant.
		let mut golden = vec![1, 0, ordinal];
		golden.extend_from_slice(&[1; 32]);
		golden.extend_from_slice(&[2; 32]);
		golden.extend(hex::decode(suffix).unwrap());
		assert_eq!((VERSION, &wire).encode(), golden);
		let decoded = decode_wire(&golden).expect("frozen V1 fixture");
		assert_eq!((VERSION, decoded).encode(), golden);
	}
}

#[test]
fn trickle_budget_is_per_link_and_slides_across_restarts() {
	let a = advertisement(1, 11);
	let b = advertisement(2, 21);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	for id in [10, 20] {
		caller.create_session(session(id)).unwrap();
		let invite = caller
			.invite(session(id), participant(id), peer(&b), vec![b.clone()], &tracks(), NOW)
			.unwrap();
		let offer = incoming(&relay(&a, &invite, &mut callee));
		let accept = callee.accept(offer, session(id), participant(id), &tracks(), NOW).unwrap();
		let commit = relay(&b, &accept, &mut caller);
		relay(&a, &commit, &mut callee);
		let mut sent = 0;
		for generation in 0..4 {
			let description = sends(&caller.local_description(
				session(id),
				participant(id),
				MediaDescription { kind: MediaDescriptionKind::Offer, sdp: "v=0\r\n".into() },
			));
			assert_eq!(description.len(), 1);
			assert!(caller.description_sent(&description[0].1, Ok(())).is_empty());
			for candidate in multi_interface_candidates(generation) {
				sent += caller.local_candidate(session(id), participant(id), candidate, NOW).len();
			}
			assert_eq!(sent, MAX_TRICKLED_CANDIDATES);
		}
		// A new independent link gets its own budget.
		caller.end_session(session(id));
		callee.end_session(session(id));
	}
	// Each slot expires independently, including across backward ticks.
	let mut group = buffered_group(1);
	let link = &mut group.links[0];
	link.started = true;
	link.trickle_expiries = [NOW + MAX_PACKET_LIFETIME; MAX_TRICKLED_CANDIDATES];
	link.trickle_expiries[0] += 10;
	let session = link.session.unwrap();
	let participant = link.participant.unwrap();
	for (now, expected) in [
		(NOW + MAX_PACKET_LIFETIME - 1, 0),
		(NOW + MAX_PACKET_LIFETIME, 5),
		(NOW, 0),
		(NOW + MAX_PACKET_LIFETIME + 10, 1),
	] {
		let sent: usize = multi_interface_candidates(4)
			.map(|candidate| group.local_candidate(session, participant, candidate, now).len())
			.sum();
		assert_eq!(sent, expected);
	}
}

#[test]
fn late_relay_keeps_reserved_slots_after_host_and_srflx_bursts() {
	let mut group = buffered_group(1);
	let link = &mut group.links[0];
	link.started = true;
	let session = link.session.unwrap();
	let participant = link.participant.unwrap();
	for (kind, count) in [("host", 6), ("srflx", 6), ("relay", 3)] {
		let mut sent = 0;
		for index in 0..count {
			sent += group
				.local_candidate(
					session,
					participant,
					MediaIceCandidate {
						candidate: format!("candidate:{index} 1 udp 100 192.0.2.1 5000 typ {kind}"),
						mid: Some("0".into()),
						mline_index: Some(0),
					},
					NOW,
				)
				.len();
		}
		assert_eq!(
			sent,
			match kind {
				"host" => 4,
				"srflx" => 0,
				_ => 2,
			}
		);
	}
}

#[test]
fn precommit_peer_and_runtime_message_limits_still_fail_closed() {
	for peers in [1, 4] {
		let mut group = buffered_group(peers + 1);
		let mut actions = Vec::new();
		for index in 0..usize::from(peers) {
			for _ in 0..MEDIA_PEER_MESSAGE_LIMIT {
				group.receive_media(
					index,
					group.links[index].peer,
					BufferedValue::Candidate(MediaIceCandidate {
						candidate: String::new(),
						mid: None,
						mline_index: Some(0),
					}),
					&mut actions,
				);
			}
			assert!(!group.links[index].ended);
		}
		assert!(actions.is_empty());
		assert_eq!(group.buffered_messages, usize::from(peers) * MEDIA_PEER_MESSAGE_LIMIT);
		let overflow = if peers == 1 { 0 } else { 4 };
		group.receive_media(
			overflow,
			group.links[overflow].peer,
			BufferedValue::Candidate(MediaIceCandidate {
				candidate: String::new(),
				mid: None,
				mline_index: Some(0),
			}),
			&mut actions,
		);
		assert!(group.links[overflow].ended);
		assert!(group.links[overflow].buffered.is_empty());
		assert!(actions.iter().any(|action| matches!(
			action,
			GroupAction::EndPeer { outcome: MediaCallOutcome::HostFailed, .. }
		)));
		assert_eq!(group.buffered_messages, if peers == 1 { 0 } else { MEDIA_MESSAGE_LIMIT });
		assert_eq!(group.buffered_bytes, 0);
		for (index, link) in group.links.iter().enumerate() {
			assert!(index == overflow || !link.ended);
		}
	}
}

#[test]
fn precommit_peer_and_runtime_byte_limits_remain_independent() {
	for peers in [1, 4] {
		let mut group = buffered_group(peers + 1);
		let mut actions = Vec::new();
		for index in 0..usize::from(peers) {
			for _ in 0..MAX_PEER_BYTES / MAX_DESCRIPTION {
				group.receive_media(
					index,
					group.links[index].peer,
					BufferedValue::Description(MediaDescription {
						kind: MediaDescriptionKind::Offer,
						sdp: "s".repeat(MAX_DESCRIPTION),
					}),
					&mut actions,
				);
			}
			assert_eq!(group.links[index].buffered_bytes, MAX_PEER_BYTES);
		}
		assert!(actions.is_empty());
		let overflow = if peers == 1 { 0 } else { 4 };
		group.receive_media(
			overflow,
			group.links[overflow].peer,
			BufferedValue::Candidate(MediaIceCandidate {
				candidate: "x".into(),
				mid: None,
				mline_index: Some(0),
			}),
			&mut actions,
		);
		assert!(group.links[overflow].ended);
		assert!(group.links[overflow].buffered.is_empty());
		assert_eq!(group.links[overflow].buffered_bytes, 0);
		assert_eq!(group.buffered_bytes, if peers == 1 { 0 } else { MAX_BYTES });
		assert!(actions.iter().any(|action| matches!(
			action,
			GroupAction::EndPeer { outcome: MediaCallOutcome::HostFailed, .. }
		)));
	}
}

fn advertisement(account_seed: u8, endpoint_seed: u8) -> VerifiedAdvertisement {
	let account = MiniSecretKey::from_bytes(&[account_seed; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519);
	let signing = MiniSecretKey::from_bytes(&[endpoint_seed; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519);
	let (_, encryption) = X25519HkdfSha256::derive_keypair(&[endpoint_seed; 32]);
	let fields = UnsignedAdvertisement {
		version: 1,
		network: [7; 32],
		product_id: "vox.dot".into(),
		account: account.public.to_bytes(),
		endpoint_id: [endpoint_seed; 32],
		encryption_key: encryption.to_bytes().into(),
		signing_key: signing.public.to_bytes(),
		issued_at: NOW,
		expires_at: NOW + 600,
	};
	let signature = account
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &fields.account_signing_input())
		.to_bytes();
	fields.authenticate(signature, NOW).unwrap()
}

fn tracks() -> MediaLocalTracks {
	MediaLocalTracks {
		microphone: false,
		camera: false,
		screen: false,
		camera_preference: None,
		audio_preference: None,
	}
}

// This is the already-authenticated group boundary, not a replacement for
// the transport/HPKE tests. Only messages addressed to this endpoint arrive.
fn relay(
	sender: &VerifiedAdvertisement,
	actions: &[GroupAction],
	receiver: &mut GroupEngine,
) -> Vec<GroupAction> {
	let mut output = Vec::new();
	for action in actions {
		if let GroupAction::Send { recipient, payload } = action &&
			key(recipient) == key(&receiver.local)
		{
			output.extend(receiver.receive(
				AuthenticatedMediaMessage {
					sender: sender.clone(),
					expires_at: NOW + 60,
					plaintext: payload.clone(),
				},
				NOW,
			));
		}
	}
	output
}

fn incoming(actions: &[GroupAction]) -> MediaIncomingId {
	actions
		.iter()
		.find_map(|action| match action {
			GroupAction::Incoming(offer) => Some(offer.incoming_id),
			_ => None,
		})
		.expect("an authenticated incoming offer")
}

fn starts(
	actions: &[GroupAction],
	session: MediaSessionId,
	participant: MediaParticipantId,
	offerer: bool,
) -> bool {
	actions.iter().any(|action| {
		matches!(action, GroupAction::StartPeer {
            session_id, participant_id, offerer: actual,
        } if *session_id == session && *participant_id == participant && *actual == offerer)
	})
}

fn no_start(actions: &[GroupAction]) {
	assert!(!actions.iter().any(|action| matches!(action, GroupAction::StartPeer { .. })));
}

#[test]
fn only_first_answering_endpoint_receives_commit_and_media() {
	let a = advertisement(1, 11);
	let b1 = advertisement(2, 21);
	let b2 = advertisement(2, 22);
	let mut caller = GroupEngine::new(a.clone());
	let mut first_device = GroupEngine::new(b1.clone());
	let mut second_device = GroupEngine::new(b2.clone());
	caller.create_session(session(10)).unwrap();
	let invitations = caller
		.invite(
			session(10),
			participant(11),
			peer(&b1),
			vec![b1.clone(), b2.clone()],
			&tracks(),
			NOW,
		)
		.unwrap();
	let first_offer = incoming(&relay(&a, &invitations, &mut first_device));
	let second_offer = incoming(&relay(&a, &invitations, &mut second_device));
	let first_answer = first_device
		.accept(first_offer, session(20), participant(21), &tracks(), NOW)
		.unwrap();
	let second_answer = second_device
		.accept(second_offer, session(30), participant(31), &tracks(), NOW)
		.unwrap();
	no_start(&first_answer);
	no_start(&second_answer);

	let commit = relay(&b2, &second_answer, &mut caller);
	assert!(starts(&commit, session(10), participant(11), true));
	no_start(&relay(&b1, &first_answer, &mut caller));
	let loser = relay(&a, &commit, &mut first_device);
	assert!(loser.iter().any(|action| matches!(action, GroupAction::Resolved {
            incoming_id, resolution: MediaIncomingResolution::AnsweredElsewhere,
        } if *incoming_id == first_offer)));
	assert!(loser.iter().any(|action| matches!(action,
            GroupAction::EndUnusedAcceptedSession { session_id } if *session_id == session(20))));
	no_start(&loser);
	assert!(starts(&relay(&a, &commit, &mut second_device), session(30), participant(31), false));

	let description = caller.local_description(
		session(10),
		participant(11),
		MediaDescription { kind: MediaDescriptionKind::Offer, sdp: "private-offer".into() },
	);
	assert!(
		!relay(&a, &description, &mut first_device)
			.iter()
			.any(|action| matches!(action, GroupAction::Description { .. }))
	);
	assert!(relay(&a, &description, &mut second_device).iter().any(|action|
            matches!(action, GroupAction::Description { participant_id, .. } if *participant_id == participant(31))));
}

#[test]
fn crossed_invitations_keep_one_direction_without_implicit_acceptance() {
	let mut low = advertisement(3, 31);
	let mut high = advertisement(4, 41);
	if key(&low) > key(&high) {
		std::mem::swap(&mut low, &mut high);
	}
	let mut lower = GroupEngine::new(low.clone());
	let mut higher = GroupEngine::new(high.clone());
	lower.create_session(session(10)).unwrap();
	higher.create_session(session(20)).unwrap();
	let lower_invite = lower
		.invite(session(10), participant(11), peer(&high), vec![high.clone()], &tracks(), NOW)
		.unwrap();
	let higher_invite = higher
		.invite(session(20), participant(21), peer(&low), vec![low.clone()], &tracks(), NOW)
		.unwrap();
	let rejection = relay(&high, &higher_invite, &mut lower);
	assert!(!rejection.iter().any(|action| matches!(action, GroupAction::Incoming(_))));
	let offer = relay(&low, &lower_invite, &mut higher);
	let offer_id = incoming(&offer);
	assert!(offer.iter().any(|action| matches!(action, GroupAction::EndPeer {
            participant_id, outcome: MediaCallOutcome::Busy, ..
        } if *participant_id == participant(21))));
	no_start(&offer);
	no_start(&relay(&low, &rejection, &mut higher));
	no_start(&relay(&high, &offer, &mut lower));

	let accept = higher.accept(offer_id, session(30), participant(31), &tracks(), NOW).unwrap();
	no_start(&accept);
	let commit = relay(&high, &accept, &mut lower);
	assert!(starts(&commit, session(10), participant(11), true));
	assert!(starts(&relay(&low, &commit, &mut higher), session(30), participant(31), false));
}

#[test]
fn introduced_edge_requires_both_decisions_and_refusal_preserves_existing_links() {
	let a = advertisement(5, 51);
	let b = advertisement(6, 61);
	let c = advertisement(7, 71);
	let mut hub = GroupEngine::new(a.clone());
	let mut left = GroupEngine::new(b.clone());
	let mut right = GroupEngine::new(c.clone());
	hub.create_session(session(10)).unwrap();
	let invite_b = hub
		.invite(session(10), participant(11), peer(&b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let offer_b = incoming(&relay(&a, &invite_b, &mut left));
	let accept_b = left.accept(offer_b, session(20), participant(21), &tracks(), NOW).unwrap();
	let commit_b = relay(&b, &accept_b, &mut hub);
	assert!(starts(&relay(&a, &commit_b, &mut left), session(20), participant(21), false));
	let invite_c = hub
		.invite(session(10), participant(12), peer(&c), vec![c.clone()], &tracks(), NOW)
		.unwrap();
	let offer_c = incoming(&relay(&a, &invite_c, &mut right));
	let accept_c = right.accept(offer_c, session(30), participant(31), &tracks(), NOW).unwrap();
	let introductions = relay(&c, &accept_c, &mut hub);
	let proposal_b = relay(&a, &introductions, &mut left);
	let proposal_c = relay(&a, &introductions, &mut right);
	let question_b = relay(&c, &proposal_c, &mut left);
	let question_c = relay(&b, &proposal_b, &mut right);
	no_start(&question_b);
	no_start(&question_c);
	assert!(question_b.iter().any(|action| matches!(action, GroupAction::Incoming(offer)
            if offer.existing_session == Some(session(20)) && offer.peer == peer(&c))));
	assert!(question_c.iter().any(|action| matches!(action, GroupAction::Incoming(offer)
            if offer.existing_session == Some(session(30)) && offer.peer == peer(&b))));

	let edge_b = incoming(&question_b);
	let edge_c = incoming(&question_c);
	let one_answer = left.accept(edge_b, session(20), participant(22), &tracks(), NOW).unwrap();
	no_start(&one_answer);
	no_start(&relay(&b, &one_answer, &mut right));
	let refusal = right.decline(edge_c, GroupDecline::Refused);
	let resolved = relay(&c, &refusal, &mut left);
	no_start(&resolved);
	assert!(resolved.iter().any(|action| matches!(action, GroupAction::Resolved {
            incoming_id, resolution: MediaIncomingResolution::Refused,
        } if *incoming_id == edge_b)));
	let still_b = hub.local_description(
		session(10),
		participant(11),
		MediaDescription { kind: MediaDescriptionKind::Offer, sdp: "private-b".into() },
	);
	let still_c = hub.local_description(
		session(10),
		participant(12),
		MediaDescription { kind: MediaDescriptionKind::Offer, sdp: "private-c".into() },
	);
	assert!(relay(&a, &still_b, &mut left).iter().any(|action|
            matches!(action, GroupAction::Description { participant_id, .. } if *participant_id == participant(21))));
	assert!(relay(&a, &still_c, &mut right).iter().any(|action|
            matches!(action, GroupAction::Description { participant_id, .. } if *participant_id == participant(31))));
}

fn sends(actions: &[GroupAction]) -> Vec<(VerifiedAdvertisement, Vec<u8>)> {
	actions
		.iter()
		.filter_map(|action| match action {
			GroupAction::Send { recipient, payload } => Some((recipient.clone(), payload.to_vec())),
			_ => None,
		})
		.collect()
}

// Live Epoca run: the caller's Invite submit outlived its budget while
// smoldot stalled, yet the store accepted it. The callee rang and accepted,
// but send_failed had already ended the caller's link, so the Accept was
// dropped (caller ConnectivityLost, callee Unanswered, no peer connection).
#[test]
fn an_ambiguous_invite_failure_keeps_the_link_for_a_late_accept() {
	let a = advertisement(8, 81);
	let b = advertisement(9, 91);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	caller.create_session(session(10)).unwrap();
	let invite = caller
		.invite(session(10), participant(11), peer(&b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let (recipient, payload) = sends(&invite).pop().unwrap();
	assert!(caller.retries_send(&recipient, &payload));

	// The failure is retried, not reported: the link stays open.
	let offer = incoming(&relay(&a, &invite, &mut callee));
	let accept = callee.accept(offer, session(20), participant(21), &tracks(), NOW).unwrap();
	let (accept_to, accept_payload) = sends(&accept).pop().unwrap();
	assert!(callee.retries_send(&accept_to, &accept_payload));
	let commit = relay(&b, &accept, &mut caller);
	assert!(starts(&commit, session(10), participant(11), true));
	// A retried Invite after the start is fenced, and a duplicate is ignored.
	assert!(!caller.retries_send(&recipient, &payload));
	assert!(relay(&a, &invite, &mut callee).is_empty());
	let (commit_to, commit_payload) = sends(&commit).pop().unwrap();
	assert!(caller.retries_send(&commit_to, &commit_payload));
	assert!(starts(&relay(&a, &commit, &mut callee), session(20), participant(21), false));
	no_start(&relay(&a, &commit, &mut callee));

	// A description is no handshake: its link sends it again after a pause.
	let description = caller.local_description(
		session(10),
		participant(11),
		MediaDescription { kind: MediaDescriptionKind::Offer, sdp: "private-offer".into() },
	);
	let (to, description_payload) = sends(&description).pop().unwrap();
	assert!(!caller.retries_send(&to, &description_payload));
}

const IP_SDP: &str = "v=0\r\no=- 1 1 IN IP4 192.0.2.10\r\ns=-\r\nt=0 0\r\nc=IN IP4 192.0.2.10\r\nm=audio 49170 UDP/TLS/RTP/SAVPF 111\r\n";
const IP_CANDIDATES: [&str; 3] = [
	"candidate:1 1 udp 2130706431 192.168.1.10 49170 typ host",
	"candidate:2 1 udp 1694498815 198.51.100.10 49171 typ srflx raddr 192.168.1.10 rport 49170",
	"candidate:3 1 udp 16777215 203.0.113.10 49172 typ relay raddr 198.51.100.10 rport 49171",
];

fn ip_signaling(caller: &mut GroupEngine) -> Vec<Vec<GroupAction>> {
	let mut messages = vec![caller.local_description(
		session(10),
		participant(11),
		MediaDescription { kind: MediaDescriptionKind::Offer, sdp: IP_SDP.into() },
	)];
	for candidate in IP_CANDIDATES {
		messages.push(caller.local_candidate(
			session(10),
			participant(11),
			MediaIceCandidate {
				candidate: candidate.into(),
				mid: Some("audio".into()),
				mline_index: Some(0),
			},
			NOW,
		));
	}
	for message in &messages {
		// Outbound transport remains private, with no product notification.
		assert!(matches!(message.as_slice(), [GroupAction::Send { .. }]));
	}
	messages
}

fn assert_private_ip_signaling(actions: &[GroupAction]) {
	// Exact action lists deliberately reject extra product-facing actions,
	// not just check that a private action happens to be present.
	assert_eq!(actions.len(), 4);
	assert!(matches!(&actions[0], GroupAction::Description {
            session_id, participant_id, description,
        } if *session_id == session(20) && *participant_id == participant(21)
            && matches!(description.kind, MediaDescriptionKind::Offer)
            && description.sdp == IP_SDP));
	for (action, expected) in actions[1..].iter().zip(IP_CANDIDATES) {
		assert!(matches!(action, GroupAction::IceCandidate {
                session_id, participant_id, candidate,
            } if *session_id == session(20) && *participant_id == participant(21)
                && candidate.candidate == expected && candidate.mid.as_deref() == Some("audio")
                && candidate.mline_index == Some(0)));
	}
}

#[test]
fn direct_and_relay_signaling_stays_private_before_and_after_commit() {
	let a = advertisement(12, 121);
	let b = advertisement(13, 131);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	caller.create_session(session(10)).unwrap();
	let invite = caller
		.invite(session(10), participant(11), peer(&b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let offer = incoming(&relay(&a, &invite, &mut callee));
	let accept = callee.accept(offer, session(20), participant(21), &tracks(), NOW).unwrap();
	let commit = relay(&b, &accept, &mut caller);
	assert!(starts(&commit, session(10), participant(11), true));
	let messages = ip_signaling(&mut caller);

	// Signaling can overtake Commit: no transport data or public event
	// escapes while the accepted endpoint waits for winner selection.
	for message in &messages {
		assert!(relay(&a, message, &mut callee).is_empty());
	}
	assert_eq!(callee.buffered_messages, 4);
	let started = relay(&a, &commit, &mut callee);
	assert_eq!(started.len(), 6);
	assert!(matches!(&started[0], GroupAction::Resolved {
            incoming_id, resolution: MediaIncomingResolution::Accepted,
        } if *incoming_id == offer));
	assert!(matches!(&started[1], GroupAction::StartPeer {
            session_id, participant_id, offerer: false,
        } if *session_id == session(20) && *participant_id == participant(21)));
	assert_private_ip_signaling(&started[2..]);
	assert_eq!(callee.buffered_messages, 0);
	assert_eq!(callee.buffered_bytes, 0);

	let mut started_before = GroupEngine::new(b);
	let offer = incoming(&relay(&a, &invite, &mut started_before));
	started_before
		.accept(offer, session(20), participant(21), &tracks(), NOW)
		.unwrap();
	relay(&a, &commit, &mut started_before);
	let mut live = Vec::new();
	for message in &messages {
		live.extend(relay(&a, message, &mut started_before));
	}
	assert_private_ip_signaling(&live);
}

#[test]
fn failed_ip_signaling_exposes_only_fixed_call_outcomes() {
	let a = advertisement(14, 141);
	let b = advertisement(15, 151);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	caller.create_session(session(10)).unwrap();
	let invite = caller
		.invite(session(10), participant(11), peer(&b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let offer = incoming(&relay(&a, &invite, &mut callee));
	let accept = callee.accept(offer, session(20), participant(21), &tracks(), NOW).unwrap();
	let commit = relay(&b, &accept, &mut caller);
	assert!(starts(&relay(&a, &commit, &mut callee), session(20), participant(21), false));
	let messages = ip_signaling(&mut caller);

	// The call goes on without a candidate, whose fate says nothing about the
	// description still being sent.
	for (recipient, payload) in messages[1..].iter().flat_map(|message| sends(message)) {
		let lost = caller.send_failed(&recipient, &payload, MediaSignalingError::Unavailable);
		assert!(lost.is_empty(), "neither the product nor the peer learns of a lost candidate");
		assert!(caller.description_sent(&payload, Ok(())).is_empty());
	}
	let (recipient, description) = sends(&messages[0]).pop().unwrap();
	let lost = caller.send_failed(&recipient, &description, MediaSignalingError::Overflow);
	assert!(lost.is_empty(), "sending it again at once would meet the same full queue");
	assert!(caller.tick(NOW).is_empty(), "the pause is not over");
	assert_eq!(descriptions(&caller.tick(NOW + 1)), [IP_SDP]);

	let (recipient, commit) = sends(&commit).pop().unwrap();
	let failed = caller.send_failed(&recipient, &commit, MediaSignalingError::Overflow);
	assert_eq!(failed.len(), 2);
	let GroupAction::Send { payload: leave, .. } = &failed[0] else {
		panic!("private leave expected")
	};
	assert!(matches!(decode_wire(leave), Some(Wire::Leave { .. })));
	assert!(matches!(&failed[1], GroupAction::EndPeer {
            session_id, participant_id, outcome: MediaCallOutcome::ConnectivityLost,
        } if *session_id == session(10) && *participant_id == participant(11)));
	let remote = relay(&a, &failed, &mut callee);
	assert!(matches!(remote.as_slice(), [GroupAction::EndPeer {
            session_id, participant_id, outcome: MediaCallOutcome::RemoteEnded,
        }] if *session_id == session(20) && *participant_id == participant(21)));
	for message in &messages {
		assert!(relay(&a, message, &mut callee).is_empty());
	}
}

#[test]
fn the_old_failure_path_drops_a_late_accept_and_retries_stop_after_the_link_ends() {
	let a = advertisement(10, 101);
	let b = advertisement(11, 111);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	caller.create_session(session(10)).unwrap();
	let invite = caller
		.invite(session(10), participant(11), peer(&b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let (recipient, payload) = sends(&invite).pop().unwrap();
	let offer = incoming(&relay(&a, &invite, &mut callee));
	let failed = caller.send_failed(&recipient, &payload, MediaSignalingError::TimedOut);
	assert!(failed.iter().any(|action| matches!(
		action,
		GroupAction::EndPeer { outcome: MediaCallOutcome::ConnectivityLost, .. }
	)));
	assert!(!caller.retries_send(&recipient, &payload));
	let accept = callee.accept(offer, session(20), participant(21), &tracks(), NOW).unwrap();
	no_start(&relay(&b, &accept, &mut caller));
}

/// The caller's clock may be ahead by the skew a packet is allowed, and the
/// callee still rings no longer than a minute.
#[test]
fn an_invitation_from_a_caller_whose_clock_is_ahead_rings_for_a_minute() {
	let a = advertisement(16, 161);
	let b = advertisement(17, 171);
	let rings_until = |caller_clock| {
		let mut caller = GroupEngine::new(a.clone());
		let mut callee = GroupEngine::new(b.clone());
		caller.create_session(session(10)).unwrap();
		let invite = caller
			.invite(
				session(10),
				participant(11),
				peer(&b),
				vec![b.clone()],
				&tracks(),
				caller_clock,
			)
			.unwrap();
		relay(&a, &invite, &mut callee).iter().find_map(|action| match action {
			GroupAction::Incoming(offer) => Some(offer.expires_at),
			_ => None,
		})
	};

	assert_eq!(
		[NOW - 20, NOW, NOW + CLOCK_SKEW, NOW + CLOCK_SKEW + 1].map(rings_until),
		[Some(NOW + 40), Some(NOW + 60), Some(NOW + 60), None]
	);
}

/// Otherwise one account could use up the budget with short invitations, and
/// the product would never receive a call again.
#[test]
fn a_full_offer_budget_forgets_finished_offers_that_can_no_longer_ring() {
	let a = advertisement(18, 181);
	let b = advertisement(19, 191);
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	let mut invitation = |id: u8, now| {
		caller.create_session(session(id)).unwrap();
		let invite = caller
			.invite(session(id), participant(id), peer(&b), vec![b.clone()], &tracks(), now)
			.unwrap();
		(invite, caller.end_session(session(id)))
	};
	let rings = |callee: &mut GroupEngine, actions: &[GroupAction], now| {
		let mut rang = false;
		for (_, payload) in sends(actions) {
			let message = AuthenticatedMediaMessage {
				sender: a.clone(),
				expires_at: now + 60,
				plaintext: payload.into(),
			};
			let received = callee.receive(message, now);
			rang |= received.iter().any(|action| matches!(action, GroupAction::Incoming(_)));
		}
		rang
	};
	let (first, first_end) = invitation(1, NOW + CLOCK_SKEW);
	let lapsed = NOW + INVITATION_SECONDS + CLOCK_SKEW;
	let (second, _) = invitation(2, lapsed - 1);
	let (third, _) = invitation(3, lapsed);

	assert!(rings(&mut callee, &first, NOW), "the first invitation is a live one");
	assert!(!rings(&mut callee, &first_end, NOW), "its end is no offer");
	for index in 1..INCOMING_BUDGET {
		let mut id = [0; 32];
		id[..2].copy_from_slice(&index.to_le_bytes());
		callee.remember_early_end(&a, GroupId(id), LinkId(id));
	}

	assert!(!rings(&mut callee, &second, lapsed - 1), "no offer can be forgotten yet");
	assert!(!rings(&mut callee, &first, lapsed - 1), "a repeated invitation never rings twice");
	assert!(rings(&mut callee, &third, lapsed), "a lapsed offer makes room");
	assert!(!rings(&mut callee, &first, lapsed), "the forgotten invitation has expired");
}

/// A call between `a` and `b`, with what each side runs it on.
fn started_call(
	a: &VerifiedAdvertisement,
	b: &VerifiedAdvertisement,
) -> (GroupEngine, GroupEngine) {
	let mut caller = GroupEngine::new(a.clone());
	let mut callee = GroupEngine::new(b.clone());
	caller.create_session(session(10)).unwrap();
	let invite = caller
		.invite(session(10), participant(11), peer(b), vec![b.clone()], &tracks(), NOW)
		.unwrap();
	let offer = incoming(&relay(a, &invite, &mut callee));
	let accept = callee.accept(offer, session(20), participant(21), &tracks(), NOW).unwrap();
	let commit = relay(b, &accept, &mut caller);
	relay(a, &commit, &mut callee);
	(caller, callee)
}

fn describe(caller: &mut GroupEngine, kind: MediaDescriptionKind, sdp: &str) -> Vec<GroupAction> {
	caller.local_description(
		session(10),
		participant(11),
		MediaDescription { kind, sdp: sdp.into() },
	)
}

/// The SDP of each description in `actions`, handed to the host or sent.
fn descriptions(actions: &[GroupAction]) -> Vec<String> {
	actions
		.iter()
		.filter_map(|action| match action {
			GroupAction::Description { description, .. } => Some(description.sdp.clone()),
			GroupAction::Send { payload, .. } => match decode_wire(payload) {
				Some(Wire::Description { description, .. }) => Some(description.sdp.to_owned()),
				_ => None,
			},
			_ => None,
		})
		.collect()
}

/// The second copy of an answer would fail the peer connection.
#[test]
fn a_description_that_arrived_although_its_send_timed_out_is_applied_once() {
	let (a, b) = (advertisement(1, 11), advertisement(2, 21));
	let (mut caller, mut callee) = started_call(&a, &b);

	let first = describe(&mut caller, MediaDescriptionKind::Answer, "answer");
	let timed_out =
		caller.description_sent(&sends(&first)[0].1, Err(MediaSignalingError::TimedOut));
	let second = caller.tick(NOW + 1);

	assert!(timed_out.is_empty());
	assert_eq!(descriptions(&second), ["answer"]);
	assert_eq!(descriptions(&relay(&a, &first, &mut callee)), ["answer"]);
	assert!(descriptions(&relay(&a, &second, &mut callee)).is_empty());
}

#[test]
fn descriptions_wait_out_an_outage_without_being_given_up() {
	let (a, b) = (advertisement(1, 11), advertisement(2, 21));
	let (mut caller, _) = started_call(&a, &b);
	let answer = sends(&describe(&mut caller, MediaDescriptionKind::Answer, "answer"));

	caller.set_signaling_ready(false);
	caller.description_sent(&answer[0].1, Err(MediaSignalingError::NotConnected));
	let offer = describe(&mut caller, MediaDescriptionKind::Offer, "offer");
	let during = caller.tick(NOW + 3600);
	caller.set_signaling_ready(true);
	let after = caller.tick(NOW + 3600);
	let next = caller.description_sent(&sends(&after)[0].1, Ok(()));

	assert!(sends(&offer).is_empty() && sends(&during).is_empty());
	assert_eq!(
		(descriptions(&after), descriptions(&next)),
		(vec!["answer".into()], vec!["offer".into()])
	);
}

#[test]
fn a_description_waits_for_a_new_certificate_without_being_given_up() {
	let (a, b) = (advertisement(1, 11), advertisement(2, 21));
	let (mut caller, _) = started_call(&a, &b);
	let mut sent = describe(&mut caller, MediaDescriptionKind::Offer, "offer");

	let mut now = NOW;
	for _ in 0..=DESCRIPTION_ATTEMPTS {
		caller.description_sent(&sends(&sent)[0].1, Err(MediaSignalingError::CertificateExpired));
		let early = caller.tick(now + 29);
		now += 30;
		sent = caller.tick(now);
		assert_eq!((descriptions(&early), descriptions(&sent)), (vec![], vec!["offer".into()]));
	}
}

#[test]
fn a_description_the_store_keeps_refusing_is_given_up_once_a_full_allowance_had_time_to_empty() {
	let (a, b) = (advertisement(1, 11), advertisement(2, 21));
	let (mut caller, _) = started_call(&a, &b);
	let mut sent = describe(&mut caller, MediaDescriptionKind::Offer, "refused");
	describe(&mut caller, MediaDescriptionKind::Offer, "next");

	let mut now = NOW;
	let mut sent_at = Vec::new();
	while descriptions(&sent) == ["refused"] {
		sent_at.push(now - NOW);
		sent = caller.description_sent(&sends(&sent)[0].1, Err(MediaSignalingError::Unavailable));
		while sent.is_empty() {
			now += 1;
			sent = caller.tick(now);
		}
	}

	assert_eq!(sent_at, [0, 1, 3, 7, 15, 31, 63]);
	assert_eq!(descriptions(&sent), ["next"]);
	caller.end_session(session(10));
	assert_eq!((caller.buffered_bytes, caller.buffered_messages), (0, 0));
}
