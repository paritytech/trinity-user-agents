use futures::executor::block_on;

use super::{
	super::{
		ServedPairing,
		peers::Standing,
		replaced_key_answers::ReplacedKeyAnswers,
		tests::{Pairing, change_request, disconnected, freshly_paired, rotation_reply},
	},
	*,
};
use crate::{
	host_internal::sso_messages::{
		SsoSessionStatement, build_outgoing_request_statement, decode_incoming_sso_request,
		decode_sso_session_statement,
	},
	host_logic::{
		pending_session_rotation::PendingSessionRotation,
		session_times::SESSION_LIFETIME_SECS,
		sso::pairing::{SsoStatementData, decrypt_session_statement_data},
		statement_store::decode_verified_statement_data,
	},
	runtime::sso_remote::fresh_statement_expiry,
};

/// The pairing host's change, as its own core builds it, reaches the signing
/// host, which serves it; the pairing host reads the answer and the
/// disconnect of its old keys, and both sides meet on the new channels.
#[test]
fn a_key_change_runs_end_to_end_between_the_pairing_host_and_the_signing_host() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	let request = pending.request();
	let device = PairedSsoPeer {
		statement_account_id: request.statement_account_id,
		encryption_public_key: request.encryption_public_key,
	};

	let exit = pairing.deliver("rotate-1", change_request(&pending));

	let rotated_host = pending.rotated(&pairing.host).unwrap();
	let rotated_responder = pairing
		.signing_host
		.sso_responder()
		.wallet
		.sso_session(&pairing.wallet_session, device)
		.unwrap();
	assert_eq!(
		(
			exit,
			pairing.published("rotate-1"),
			pairing.observer.rekeyed(),
			(rotated_host.session_id_own, rotated_host.session_id_peer),
			pairing.resume(pairing.peer),
		),
		(
			Ok(Some(ResponderExit::Rekeyed { device })),
			vec![
				SsoSessionStatement::RequestAccepted,
				rotation_reply("rotate-1", Ok(())),
				disconnected(),
			],
			vec![(pairing.peer, device)],
			(rotated_responder.session_id_peer, rotated_responder.session_id_own),
			Ok(ResponderExit::Rekeyed { device }),
		),
		"the old keys are not served again, and resuming them names the keys that replaced them"
	);
}

#[test]
fn a_change_not_signed_by_its_new_keys_is_refused() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	let mut forged = pending.request();
	forged.encryption_public_key = [0x42; 32];

	let exit =
		pairing.deliver("rotate-1", vec![RemoteMessage::request("rotate-1".to_string(), forged)]);

	assert_eq!(
		(exit, pairing.published("rotate-1").pop(), pairing.original_keys_served()),
		(
			Ok(None),
			Some(rotation_reply(
				"rotate-1",
				Err(RotateSessionError::Rejected {
					reason: "the request is not signed by its new keys".to_string(),
				}),
			)),
			true,
		)
	);
}

/// The pairing host is told the change cannot be served before it moves to
/// keys that could not post a single statement, with a fixed reason: the
/// local failure's text stays on this device.
#[test]
fn a_change_whose_keys_get_no_allowance_is_refused() {
	let pairing = Pairing::new(Err("no free slot on wss://people.local".to_string()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();

	let exit = pairing.deliver("rotate-1", change_request(&pending));

	assert_eq!(
		(exit, pairing.published("rotate-1").pop(), pairing.observer.rekeyed()),
		(
			Ok(None),
			Some(rotation_reply(
				"rotate-1",
				Err(RotateSessionError::Rejected { reason: NO_ALLOWANCE.to_string() }),
			)),
			Vec::new(),
		)
	);
}

/// The pairing host lost the answer and asks again on its old keys: it gets
/// the same answer on each resend, even after a copy of the session sent its
/// own keys under the same request id. A copy asking for a change of its own, as a
/// thief that changed keys second would, is refused as replaced, and anything
/// else on those keys gets no answer.
#[test]
fn replaced_keys_get_only_the_same_answer_again() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	let copy = PendingSessionRotation::start(&pairing.host, "rotate-copy".to_string()).unwrap();
	let replacement = Replacement { peer: pairing.peer, request_id: "rotate-1".to_string(), at: 0 };
	let device = pending.request();
	let new_live = freshly_paired(PairedSsoPeer {
		statement_account_id: device.statement_account_id,
		encryption_public_key: device.encryption_public_key,
	});
	let sso_responder = pairing.signing_host.sso_responder();
	let serving_new_keys =
		ServedPairing::new(sso_responder, &pairing.wallet_session, &pairing.responder, &new_live);
	let incoming = |request_id: &str, messages| {
		let statement = build_outgoing_request_statement(
			&pairing.host,
			request_id.to_string(),
			messages,
			fresh_statement_expiry(),
		)
		.unwrap();
		decode_incoming_sso_request(&pairing.responder, &statement).unwrap().unwrap()
	};
	let sent_before = pairing.published_statements().len();

	let mut answered = ReplacedKeyAnswers::default();
	let forged = vec![RemoteMessage::request(pending.message_id().to_string(), copy.request())];
	for (request_id, messages) in [
		("rotate-1", forged),
		("rotate-1", change_request(&pending)),
		("rotate-1", change_request(&pending)),
		("rotate-copy", change_request(&copy)),
		(
			"sign-1",
			vec![RemoteMessage {
				message_id: "sign-1".to_string(),
				data: RemoteMessageData::V1(v1::RemoteMessage::ProductSubtreeRequest(
					crate::host_internal::sso_messages::ProductSubtreeRequest {
						product_id: crate::platform::ProductId::for_test("browse.dot"),
					},
				)),
			}],
		),
	] {
		block_on(serving_new_keys.answer_replaced(
			&pairing.responder,
			&replacement,
			&mut answered,
			incoming(request_id, messages),
		))
		.unwrap();
	}

	let answers = pairing.published_statements()[sent_before..]
		.iter()
		.map(|statement| {
			let data = decode_verified_statement_data(statement, None).unwrap().data;
			match decrypt_session_statement_data(&pairing.responder, &data).unwrap() {
				SsoStatementData::Response { request_id, .. } => format!("ack {request_id}"),
				SsoStatementData::Request { data, .. } => {
					let message =
						crate::host_internal::sso_messages::decode_remote_message(&data[0])
							.unwrap();
					let RemoteMessageData::V1(message) = message.data;
					format!("{message:?}")
				},
			}
		})
		.collect::<Vec<_>>();
	assert_eq!(
		answers,
		vec![
			"ack rotate-1".to_string(),
			format!(
				"{:?}",
				v1::RemoteMessage::RotateSessionResponse(Response {
					responding_to: "rotate-1".to_string(),
					payload: Err(RotateSessionError::Replaced)
				})
			),
			"ack rotate-1".to_string(),
			format!(
				"{:?}",
				v1::RemoteMessage::RotateSessionResponse(Response {
					responding_to: "rotate-1".to_string(),
					payload: Ok(())
				})
			),
			format!("{:?}", v1::RemoteMessage::Disconnected),
			"ack rotate-1".to_string(),
			format!(
				"{:?}",
				v1::RemoteMessage::RotateSessionResponse(Response {
					responding_to: "rotate-1".to_string(),
					payload: Ok(())
				})
			),
			format!("{:?}", v1::RemoteMessage::Disconnected),
			"ack rotate-copy".to_string(),
			format!(
				"{:?}",
				v1::RemoteMessage::RotateSessionResponse(Response {
					responding_to: "rotate-copy".to_string(),
					payload: Err(RotateSessionError::Replaced)
				})
			),
		]
	);
}

/// A pairing ends 30 days after it began however often its keys changed, so
/// a copy that keeps changing keys still has to pair again.
#[test]
fn a_pairing_past_its_lifetime_is_ended_and_told() {
	let pairing = Pairing::new(Ok(()), SESSION_LIFETIME_SECS);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();

	let exit = pairing.deliver("rotate-1", change_request(&pending));

	assert_eq!(
		(exit, pairing.published("rotate-1"), pairing.resume(pairing.peer)),
		(Ok(Some(ResponderExit::Expired)), vec![disconnected()], Ok(ResponderExit::Expired))
	);
}

/// After either side ends a pairing, its keys are refused on resume.
#[test]
fn ended_pairings_are_not_resumed() {
	let disconnected_by_peer = Pairing::new(Ok(()), 0);
	let disconnect = vec![RemoteMessage {
		message_id: "bye".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	}];
	let exit = disconnected_by_peer.deliver("bye", disconnect);
	let disconnected_here = Pairing::new(Ok(()), 0);
	block_on(
		disconnected_here
			.signing_host
			.sso_responder()
			.disconnect_paired_host(disconnected_here.peer),
	)
	.unwrap();

	let served = Pairing::new(Ok(()), 0);
	let standing = |pairing: &Pairing| {
		block_on(pairing.signing_host.sso_responder().peer_standing(pairing.peer))
			.map_err(|error| error.to_string())
	};

	assert_eq!(
		(
			exit,
			disconnected_by_peer.resume(disconnected_by_peer.peer),
			disconnected_here.resume(disconnected_here.peer),
			standing(&disconnected_here),
			standing(&served),
		),
		(
			Ok(Some(ResponderExit::PeerDisconnected)),
			Ok(ResponderExit::Revoked),
			Ok(ResponderExit::Revoked),
			Ok(Some(ResponderExit::Revoked)),
			Ok(None),
		),
		"a host serving the peer on its own transport learns the same"
	);
}

impl Pairing {
	/// Whether the pairing's original keys are still served.
	fn original_keys_served(&self) -> bool {
		let peer = self.peer;
		matches!(
			block_on(
				self.signing_host
					.sso_responder()
					.update_peers(&self.wallet_session, |records, now| records.standing(peer, now))
			),
			Ok(Standing::Serve(_))
		)
	}
}

/// A pairing revoked while its loop runs is not served past its next request.
#[test]
fn a_pairing_revoked_while_served_stops_at_its_next_request() {
	let pairing = Pairing::new(Ok(()), 0);
	block_on(pairing.signing_host.sso_responder().disconnect_paired_host(pairing.peer)).unwrap();

	let exit = pairing.deliver(
		"subtree-1",
		vec![RemoteMessage::request(
			"subtree-1".to_string(),
			crate::host_internal::sso_messages::ProductSubtreeRequest {
				product_id: crate::platform::ProductId::for_test("browse.dot"),
			},
		)],
	);

	assert_eq!(exit, Ok(Some(ResponderExit::Revoked)));
}

/// The same change delivered again on the replaced keys ends their loop
/// instead of refusing it, which would sign the pairing host out.
#[test]
fn a_change_delivered_again_is_not_refused() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	let request = pending.request();
	let device = PairedSsoPeer {
		statement_account_id: request.statement_account_id,
		encryption_public_key: request.encryption_public_key,
	};
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	let published = pairing.published_statements().len();

	let again = pairing.deliver("rotate-1", change_request(&pending));

	assert_eq!(
		(again, pairing.published_statements().len()),
		(Ok(Some(ResponderExit::Rekeyed { device })), published)
	);
}

/// Keys a change replaced are told again that they are disconnected, so a
/// pairing host that was away when the first notice expired still learns it,
/// at most once per interval whatever restarts in between.
#[test]
fn replaced_keys_are_told_again_once_per_interval() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	let request = pending.request();
	let sso_responder = pairing.signing_host.sso_responder();
	let new_keys = block_on(sso_responder.update_peers(&pairing.wallet_session, |records, now| {
		records.standing(
			PairedSsoPeer {
				statement_account_id: request.statement_account_id,
				encryption_public_key: request.encryption_public_key,
			},
			now,
		)
	}))
	.unwrap();
	let Standing::Serve(new_live) = new_keys else {
		panic!("the new keys are served");
	};
	let rotated = pending.rotated(&pairing.host).unwrap();
	let serving_new_keys =
		ServedPairing::new(sso_responder, &pairing.wallet_session, &rotated, &new_live);
	let published = || pairing.published("rotate-1").len();
	let at_change = published();

	block_on(serving_new_keys.retell_replaced_keys());
	let right_after = published();
	sso_responder
		.replaced_keys_told(pairing.peer, current_unix_secs() - REPLACED_KEYS_RETOLD_AFTER_SECS);
	block_on(serving_new_keys.retell_replaced_keys());
	let once_due = published();
	block_on(serving_new_keys.retell_replaced_keys());

	assert_eq!(
		(
			right_after - at_change,
			once_due - right_after,
			published() - once_due,
			pairing.published("rotate-1").last().cloned(),
		),
		(0, 1, 0, Some(disconnected())),
		"the change itself told the old keys, and once that notice is due to expire it is \
		 published again, once"
	);
}

/// The pairing host gives a refused change up and stays on its keys, so the
/// same request delivered again once the new keys could get an allowance is
/// refused again, rather than moving the pairing to keys nobody holds.
#[test]
fn a_refused_change_is_refused_again_when_delivered_again() {
	let pairing = Pairing::new(Err("no free slot on wss://people.local".to_string()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	*pairing.signing_host.sso_responder().rotation_allowance_for_tests.lock().unwrap() =
		Some(Ok(()));

	let again = pairing.deliver("rotate-1", change_request(&pending));

	assert_eq!(
		(
			again,
			pairing.published("rotate-1").pop(),
			pairing.observer.rekeyed(),
			pairing.original_keys_served(),
		),
		(
			Ok(None),
			Some(rotation_reply(
				"rotate-1",
				Err(RotateSessionError::Rejected {
					reason: RotationRefusal::RefusedBefore.to_string(),
				}),
			)),
			Vec::new(),
			true,
		)
	);
}

/// A host that missed a key change still holds the pairing's old keys.
/// Disconnecting them ends the pairing on its new keys, and tells the
/// pairing host there.
#[test]
fn disconnecting_replaced_keys_ends_the_pairing_on_its_new_keys() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	let request = pending.request();
	let device = PairedSsoPeer {
		statement_account_id: request.statement_account_id,
		encryption_public_key: request.encryption_public_key,
	};
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	let rotated = pending.rotated(&pairing.host).unwrap();

	block_on(pairing.signing_host.sso_responder().disconnect_paired_host(pairing.peer)).unwrap();

	let told_on_new_keys: Vec<_> = pairing
		.published_statements()
		.iter()
		.filter_map(|statement| decode_sso_session_statement(&rotated, statement, "").ok()?)
		.collect();
	assert_eq!(
		(pairing.resume(device), told_on_new_keys),
		(Ok(ResponderExit::Revoked), vec![disconnected()])
	);
}
