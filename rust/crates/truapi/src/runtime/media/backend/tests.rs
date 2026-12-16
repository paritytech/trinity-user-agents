use super::*;

fn buffered_state(peers: u8) -> State {
	let mut state = State::new();
	let mut session = Session::new([1; 32], state.epoch);
	session.visible = true;
	for peer in 1..=peers {
		let mut participant = Participant::new(
			[peer; 32],
			MediaPeer {
				network: MediaNetwork { genesis_hash: [5; 32] },
				product_id: "vox.dot".into(),
				account: MediaAccount::Sr25519([peer; 32]),
			},
		);
		participant.visible = true;
		participant.backend_started = true;
		session.participants.insert([peer; 32], participant);
	}
	state.sessions.insert([1; 32], session);
	state
}

fn candidate_input(candidate: String, mid: Option<String>) -> PeerInput {
	PeerInput::Candidate(crate::platform::MediaIceCandidate {
		candidate,
		mid,
		mline_index: Some(0),
	})
}

#[test]
fn multi_interface_ice_drains_in_order_and_continual_gathering_reuses_capacity() {
	let mut state = buffered_state(1);
	for generation in 0..4 {
		for candidate in multi_interface_candidates(generation) {
			assert!(
				enqueue_input(&mut state, [1; 32], [1; 32], PeerInput::Candidate(candidate))
					.is_empty()
			);
		}
		let participant = state
			.sessions
			.get_mut(&[1; 32])
			.unwrap()
			.participants
			.get_mut(&[1; 32])
			.unwrap();
		assert!(participant.live());
		assert_eq!(participant.pending_input.len(), 64);
		if generation == 0 {
			assert!(dequeue_input(participant).is_none());
			assert!(
				enqueue_input(
					&mut state,
					[1; 32],
					[1; 32],
					PeerInput::Description(crate::platform::MediaDescription {
						kind: crate::platform::MediaDescriptionKind::Offer,
						sdp: "v=0\r\n".into()
					},)
				)
				.is_empty()
			);
			let participant = state
				.sessions
				.get_mut(&[1; 32])
				.unwrap()
				.participants
				.get_mut(&[1; 32])
				.unwrap();
			assert!(matches!(dequeue_input(participant), Some(PeerInput::Description(_))));
			assert!(dequeue_input(participant).is_none());
			participant.remote_description_ready = true;
		}
		let participant = state
			.sessions
			.get_mut(&[1; 32])
			.unwrap()
			.participants
			.get_mut(&[1; 32])
			.unwrap();
		for expected in multi_interface_candidates(generation) {
			let Some(PeerInput::Candidate(actual)) = dequeue_input(participant) else {
				panic!("candidate expected");
			};
			assert_eq!(actual.candidate, expected.candidate);
			assert_eq!(actual.mid, expected.mid);
			assert_eq!(actual.mline_index, expected.mline_index);
		}
		assert!(dequeue_input(participant).is_none());
		assert_eq!(participant.pending_input_bytes, 0);
	}
}

#[test]
fn peer_and_runtime_message_limits_still_fail_closed() {
	for peers in [1, 4] {
		let mut state = buffered_state(peers + 1);
		for peer in 1..=peers {
			for _ in 0..MEDIA_PEER_MESSAGE_LIMIT {
				assert!(
					enqueue_input(
						&mut state,
						[1; 32],
						[peer; 32],
						candidate_input(String::new(), None)
					)
					.is_empty()
				);
			}
			assert!(state.sessions[&[1; 32]].participants[&[peer; 32]].live());
		}
		let overflow_peer = if peers == 1 { 1 } else { 5 };
		let effects = enqueue_input(
			&mut state,
			[1; 32],
			[overflow_peer; 32],
			candidate_input(String::new(), None),
		);
		assert!(
			matches!(effects.as_slice(), [Effect::Command(MediaBackendCommand::RemovePeer { participant_id, .. })]
                if *participant_id == [overflow_peer; 32])
		);
		let participant = &state.sessions[&[1; 32]].participants[&[overflow_peer; 32]];
		assert_eq!(participant.snapshot.outcome, Some(MediaCallOutcome::HostFailed));
		assert!(participant.pending_input.is_empty());
		assert_eq!(participant.pending_input_bytes, 0);
		for peer in 1..=peers {
			if peer != overflow_peer {
				assert!(state.sessions[&[1; 32]].participants[&[peer; 32]].live());
			}
		}
	}
}

#[test]
fn peer_and_runtime_byte_limits_remain_independent_of_message_limits() {
	for peers in [1, 4] {
		let mut state = buffered_state(peers + 1);
		for peer in 1..=peers {
			for _ in 0..MAX_PEER_BYTES / MAX_DESCRIPTION {
				assert!(
					enqueue_input(
						&mut state,
						[1; 32],
						[peer; 32],
						PeerInput::Description(crate::platform::MediaDescription {
							kind: crate::platform::MediaDescriptionKind::Offer,
							sdp: "s".repeat(MAX_DESCRIPTION)
						},)
					)
					.is_empty()
				);
			}
			assert_eq!(
				state.sessions[&[1; 32]].participants[&[peer; 32]].pending_input_bytes,
				MAX_PEER_BYTES
			);
		}
		let overflow_peer = if peers == 1 { 1 } else { 5 };
		assert!(
			!enqueue_input(
				&mut state,
				[1; 32],
				[overflow_peer; 32],
				candidate_input("x".into(), None)
			)
			.is_empty()
		);
		let participant = &state.sessions[&[1; 32]].participants[&[overflow_peer; 32]];
		assert_eq!(participant.snapshot.outcome, Some(MediaCallOutcome::HostFailed));
		assert_eq!(participant.pending_input_bytes, 0);
	}
}

#[test]
fn oversized_media_fields_still_fail_closed() {
	for input in [
		candidate_input("x".repeat(MAX_CANDIDATE + 1), None),
		candidate_input(String::new(), Some("m".repeat(MAX_MID + 1))),
		PeerInput::Description(crate::platform::MediaDescription {
			kind: crate::platform::MediaDescriptionKind::Offer,
			sdp: "s".repeat(MAX_DESCRIPTION + 1),
		}),
	] {
		let mut state = buffered_state(1);
		assert!(!enqueue_input(&mut state, [1; 32], [1; 32], input).is_empty());
		assert_eq!(
			state.sessions[&[1; 32]].participants[&[1; 32]].snapshot.outcome,
			Some(MediaCallOutcome::HostFailed)
		);
	}
}

#[test]
fn capture_denial_preserves_receive_and_fences_only_affected_capture() {
	let mut state = State::new();
	let receiving_id = [1; 32];
	let capturing_id = [2; 32];
	let operation_id = [3; 32];
	let mut receiving = Session::new(receiving_id, 0);
	receiving.visible = true;
	let mut participant = Participant::new(
		[4; 32],
		MediaPeer {
			network: MediaNetwork { genesis_hash: [5; 32] },
			product_id: "vox.dot".into(),
			account: MediaAccount::Sr25519([6; 32]),
		},
	);
	participant.visible = true;
	participant.snapshot.state = MediaParticipantState::Connected;
	participant.snapshot.media.camera = MediaTrackState::Live;
	receiving.participants.insert([4; 32], participant);
	receiving.snapshot.state = MediaSessionState::Connected;
	let before = receiving.current();
	state.sessions.insert(receiving_id, receiving);
	let mut capturing = Session::new(capturing_id, 0);
	capturing.visible = true;
	capturing.snapshot.requested.camera = true;
	capturing.snapshot.actual.camera = MediaTrackState::Live;
	state.sessions.insert(capturing_id, capturing);
	let mut tracks = off_tracks();
	tracks.camera = true;
	let mut operation = Operation::new(
		&Mutation::Tracks(HostMediaSetLocalTracksRequest {
			operation_id,
			session_id: receiving_id,
			tracks: tracks.clone(),
		}),
		0,
	);
	operation.session = Some(receiving_id);
	operation.requested = Some(tracks);
	state.operations.insert(operation_id, operation);

	revoke_permission_locked(&mut state, MediaRevokedPermission::Camera);

	assert_eq!(state.session(&receiving_id).unwrap().current(), before);
	let ended = state.session(&capturing_id).unwrap().current();
	assert_eq!(ended.state, MediaSessionState::Ended);
	assert_eq!(ended.outcome, Some(MediaCallOutcome::PermissionRevoked));
	assert_eq!(
		state.operations[&operation_id].snapshot.state,
		MediaOperationState::Failed { failure: MediaOperationFailure::Denied }
	);

	revoke_permission_locked(&mut state, MediaRevokedPermission::Calling);
	assert_eq!(
		state.session(&receiving_id).unwrap().current().outcome,
		Some(MediaCallOutcome::PermissionRevoked)
	);
}
