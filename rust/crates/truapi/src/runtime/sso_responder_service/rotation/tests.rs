use std::{sync::Arc, time::Duration};

use futures::executor::block_on;

use super::{
	super::{
		ServedPairing,
		peers::Standing,
		serve_statement,
		tests::{
			RecordingPairingObserver, freshly_paired, signing_fixture, sso_service, submit_answers,
		},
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
		sso::pairing::{
			SsoStatementData, create_pairing_bootstrap_from_identity,
			decrypt_session_statement_data, establish_sso_session_info,
			generate_pairing_device_identity,
		},
		statement_store::{SUBMIT_STATEMENT_METHOD, decode_verified_statement_data},
		x25519_seal::X25519PrivateKey,
	},
	runtime::{signing_host::SigningHost, sso_remote::fresh_statement_expiry},
	test_support::{StubPlatform, finish, runtime_config},
};

/// A signing host whose rotated devices get their allowance as `allowance`
/// says, with a pairing host paired to it: the pairing host's own session and
/// the signing host's side of it, under a pairing that began `paired_ago`
/// seconds ago.
struct Pairing {
	platform: Arc<StubPlatform>,
	signing_host: Arc<SigningHost>,
	observer: Arc<RecordingPairingObserver>,
	wallet_session: AuthoritySession,
	peer: PairedSsoPeer,
	live: LivePeer,
	host: SsoSessionInfo,
	responder: SsoSessionInfo,
}

impl Pairing {
	fn new(allowance: Result<(), String>, paired_ago: u64) -> Self {
		let platform = Arc::new(StubPlatform {
			rpc_method_responses: submit_answers("new", 16),
			..StubPlatform::default()
		});
		let (services, signing_host) = signing_fixture(platform.clone());
		let observer = Arc::new(RecordingPairingObserver::default());
		assert!(services.install_device_pairing_observer(observer.clone()));
		let sso_responder = signing_host.sso_responder();
		*sso_responder.rotation_allowance_for_tests.lock().unwrap() = Some(allowance);
		let wallet_session = sso_responder.wallet_session().unwrap();
		let identity = generate_pairing_device_identity().unwrap();
		let peer = PairedSsoPeer {
			statement_account_id: identity.statement_store_public_key,
			encryption_public_key: identity.encryption_public_key,
		};
		let responder = sso_responder.wallet.sso_session(&wallet_session, peer).unwrap();
		let bootstrap =
			create_pairing_bootstrap_from_identity(&runtime_config("rotation.dot").0, identity)
				.unwrap();
		let host = establish_sso_session_info(
			&bootstrap,
			responder.ss_public_key,
			X25519PrivateKey::from(responder.enc_secret).public_key().0,
		)
		.unwrap();
		let live =
			block_on(sso_responder.update_peers(&wallet_session, |records, now| {
				records.paired(peer, now - paired_ago)
			}))
			.unwrap();
		Self { platform, signing_host, observer, wallet_session, peer, live, host, responder }
	}

	/// Deliver `messages`, sent by the pairing host on `host` under
	/// `request_id`, to the signing host serving this pairing.
	fn deliver(
		&self,
		request_id: &str,
		messages: Vec<RemoteMessage>,
	) -> Result<Option<ResponderExit>, String> {
		let statement = build_outgoing_request_statement(
			&self.host,
			request_id.to_string(),
			messages,
			fresh_statement_expiry(),
		)
		.unwrap();
		let incoming = decode_incoming_sso_request(&self.responder, &statement).unwrap().unwrap();
		let sso_responder = self.signing_host.sso_responder();
		let pairing =
			ServedPairing::new(sso_responder, &self.wallet_session, &self.responder, &self.live);
		block_on(serve_statement(
			sso_responder,
			&sso_service(&self.signing_host),
			&self.responder,
			self.peer.replay_scope(self.wallet_session.public_key),
			&pairing,
			incoming,
		))
	}

	/// The statements the signing host published, as the pairing host reads
	/// them while waiting on `request_id`.
	fn published(&self, request_id: &str) -> Vec<SsoSessionStatement> {
		self.published_statements()
			.iter()
			.filter_map(|statement| {
				decode_sso_session_statement(&self.host, statement, request_id).unwrap()
			})
			.collect()
	}

	fn published_statements(&self) -> Vec<Vec<u8>> {
		self.platform
			.sent_rpc
			.lock()
			.unwrap()
			.iter()
			.map(|request| serde_json::from_str::<serde_json::Value>(request).unwrap())
			.filter(|request| request["method"] == SUBMIT_STATEMENT_METHOD)
			.map(|request| {
				let statement_hex = request["params"][0].as_str().unwrap();
				hex::decode(statement_hex.trim_start_matches("0x")).unwrap()
			})
			.collect()
	}

	/// Resume `peer`, failing the test if it is served instead of refused.
	fn resume(&self, peer: PairedSsoPeer) -> Result<ResponderExit, String> {
		finish(Duration::from_secs(5), self.signing_host.sso_responder().resume_pairing(peer))
			.map_err(|error| error.to_string())
	}
}

/// The change `rotate-1` of `peer`'s keys. Answering on replaced keys reads
/// only which keys and request it was, not when it was served.
fn first_change_of(peer: PairedSsoPeer) -> Replacement {
	Replacement { peer, request_id: "rotate-1".to_string(), at: 0 }
}

fn change_request(pending: &PendingSessionRotation) -> Vec<RemoteMessage> {
	vec![RemoteMessage::request(pending.message_id().to_string(), pending.request())]
}

fn answer(responding_to: &str, payload: RotateSessionResponse) -> SsoSessionStatement {
	SsoSessionStatement::RemoteMessages(vec![Ok(v1::RemoteMessage::RotateSessionResponse(
		Response { responding_to: responding_to.to_string(), payload },
	))])
}

fn disconnected() -> SsoSessionStatement {
	SsoSessionStatement::RemoteMessages(vec![Ok(v1::RemoteMessage::Disconnected)])
}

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
			vec![SsoSessionStatement::RequestAccepted, answer("rotate-1", Ok(())), disconnected(),],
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
			Some(answer(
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
			Some(answer(
				"rotate-1",
				Err(RotateSessionError::Rejected { reason: NO_ALLOWANCE.to_string() }),
			)),
			Vec::new(),
		)
	);
}

/// The pairing host lost the answer and asks again on its old keys: it gets
/// the same answer, once, even after a copy of the session sent its own keys
/// under the same request id. A copy asking for a change of its own, as a
/// thief that changed keys second would, is refused as replaced, and anything
/// else on those keys gets no answer.
#[test]
fn replaced_keys_get_only_the_same_answer_again() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	let copy = PendingSessionRotation::start(&pairing.host, "rotate-copy".to_string()).unwrap();
	let replacement = first_change_of(pairing.peer);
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

	let mut answered = std::collections::HashSet::new();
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

/// Refusing copies is capped, but the real host's resend is always answered,
/// however many changes a copy sent first.
#[test]
fn the_real_resend_is_answered_past_the_refusal_cap() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	let request = pending.request();
	let new_live = freshly_paired(PairedSsoPeer {
		statement_account_id: request.statement_account_id,
		encryption_public_key: request.encryption_public_key,
	});
	let sso_responder = pairing.signing_host.sso_responder();
	let serving_new_keys =
		ServedPairing::new(sso_responder, &pairing.wallet_session, &pairing.responder, &new_live);
	let mut answered: std::collections::HashSet<AnsweredChange> = (0..MAX_ANSWERED_CHANGES)
		.map(|copy| AnsweredChange {
			request_id: format!("copy-{copy}"),
			expires_at: None,
			same_change: false,
		})
		.collect();
	let statement = build_outgoing_request_statement(
		&pairing.host,
		"rotate-1".to_string(),
		change_request(&pending),
		fresh_statement_expiry(),
	)
	.unwrap();
	let resend = decode_incoming_sso_request(&pairing.responder, &statement).unwrap().unwrap();
	let before = pairing.published("rotate-1").len();

	block_on(serving_new_keys.answer_replaced(
		&pairing.responder,
		&first_change_of(pairing.peer),
		&mut answered,
		resend,
	))
	.unwrap();

	assert_eq!(
		pairing.published("rotate-1")[before..].to_vec(),
		vec![SsoSessionStatement::RequestAccepted, answer("rotate-1", Ok(())), disconnected()]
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
			Some(answer(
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

/// A pairing host that was away when its change was answered sees only the
/// `Disconnected` that followed the answer, and sends the change again in a
/// new statement: it is answered again, while the same statement delivered
/// twice is answered once.
#[test]
fn a_change_sent_again_later_is_answered_again() {
	let pairing = Pairing::new(Ok(()), 0);
	let pending = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string()).unwrap();
	pairing.deliver("rotate-1", change_request(&pending)).unwrap();
	let request = pending.request();
	let new_live = freshly_paired(PairedSsoPeer {
		statement_account_id: request.statement_account_id,
		encryption_public_key: request.encryption_public_key,
	});
	let sso_responder = pairing.signing_host.sso_responder();
	let serving_new_keys =
		ServedPairing::new(sso_responder, &pairing.wallet_session, &pairing.responder, &new_live);
	let sent_with_expiry = |expiry| {
		let statement = build_outgoing_request_statement(
			&pairing.host,
			"rotate-1".to_string(),
			change_request(&pending),
			expiry,
		)
		.unwrap();
		decode_incoming_sso_request(&pairing.responder, &statement).unwrap().unwrap()
	};
	let first = fresh_statement_expiry();
	let a_minute_later = first + (60 << 32);
	let before = pairing.published("rotate-1").len();

	let mut answered = std::collections::HashSet::new();
	for expiry in [first, first, a_minute_later] {
		block_on(serving_new_keys.answer_replaced(
			&pairing.responder,
			&first_change_of(pairing.peer),
			&mut answered,
			sent_with_expiry(expiry),
		))
		.unwrap();
	}

	let answered_once =
		vec![SsoSessionStatement::RequestAccepted, answer("rotate-1", Ok(())), disconnected()];
	assert_eq!(
		pairing.published("rotate-1")[before..].to_vec(),
		[answered_once.clone(), answered_once].concat()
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
