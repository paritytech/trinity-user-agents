use futures::executor::block_on;
use parity_scale_codec::Encode;

use crate::runtime::signing_host::LocalActivation as _;

use super::{
	super::{
		replaced_key_answers::MAX_REFUSED_CHANGES,
		rotation::NO_ALLOWANCE,
		tests::{Pairing, sso_service},
	},
	*,
};
use crate::{
	host_internal::sso_messages::{Response, RotateSessionError, RotateSessionResponse},
	host_logic::pending_session_rotation::PendingSessionRotation,
	runtime::StatementRenewalTarget,
};

/// A host running its own transport, paired as `pairing`, answering `message`.
fn answer(pairing: &Pairing, message: RemoteMessage) -> Result<PairedAnswer, String> {
	block_on(pairing.signing_host.sso_responder().answer_paired_message(
		&sso_service(&pairing.signing_host),
		pairing.peer,
		message,
	))
	.map_err(|error| error.to_string())
}

/// What each of `messages` says, without the message ids a signing host
/// chooses itself.
fn said(messages: &[RemoteMessage]) -> Vec<v1::RemoteMessage> {
	messages
		.iter()
		.map(|message| {
			let RemoteMessageData::V1(data) = message.data.clone();
			data
		})
		.collect()
}

fn rotation_answer_data(responding_to: &str, payload: RotateSessionResponse) -> v1::RemoteMessage {
	v1::RemoteMessage::RotateSessionResponse(Response {
		responding_to: responding_to.to_string(),
		payload,
	})
}

/// A key change of `pairing`, sent as message `rotate-1`, and the keys it
/// asks for.
fn change(pairing: &Pairing) -> (RemoteMessage, PairedSsoPeer) {
	let request = PendingSessionRotation::start(&pairing.host, "rotate-1".to_string())
		.unwrap()
		.request();
	let device = PairedSsoPeer {
		statement_account_id: request.statement_account_id,
		encryption_public_key: request.encryption_public_key,
	};
	(RemoteMessage::request("rotate-1".to_string(), request), device)
}

/// The app's own transport serves a key change like the core's does: the
/// answer and `Disconnected` for the old keys, and the keys to serve next.
#[test]
fn a_key_change_on_the_hosts_own_transport_moves_the_pairing() {
	let pairing = Pairing::new(Ok(()), 0);
	let (message, device) = change(&pairing);

	let answered = answer(&pairing, message).unwrap();

	let PairedAnswer::Rekeyed { messages, device: rekeyed } = answered else {
		panic!("the change is served: {answered:?}");
	};
	assert_eq!(
		(said(&messages), rekeyed, pairing.observer.rekeyed(), pairing.resume(pairing.peer)),
		(
			vec![rotation_answer_data("rotate-1", Ok(())), v1::RemoteMessage::Disconnected],
			device,
			vec![(pairing.peer, device)],
			Ok(ResponderExit::Rekeyed { device }),
		)
	);
}

/// The replaced keys post nothing more, so the wallet stops paying to renew
/// their allowance.
#[test]
fn a_key_change_on_the_hosts_own_transport_stops_renewing_the_old_allowance() {
	let pairing = Pairing::new(Ok(()), 0);
	block_on(pairing.signing_host.track_statement_renewal_targets(vec![
		StatementRenewalTarget::Account {
			account_id: pairing.peer.statement_account_id,
			label: "paired host".to_string(),
		},
	]))
	.unwrap();
	let (message, _) = change(&pairing);

	answer(&pairing, message).unwrap();

	assert_eq!(block_on(pairing.signing_host.statement_renewal_targets()).unwrap(), Vec::new());
}

/// The pairing host is told before it moves to keys that could post nothing.
#[test]
fn a_key_change_without_an_allowance_is_refused_on_the_hosts_own_transport() {
	let pairing = Pairing::new(Err("no free slot".to_string()), 0);
	let (message, _) = change(&pairing);

	let answered = answer(&pairing, message).unwrap();

	let PairedAnswer::Respond(messages) = answered else {
		panic!("the refusal is posted: {answered:?}");
	};
	assert_eq!(
		said(&messages),
		vec![rotation_answer_data(
			"rotate-1",
			Err(RotateSessionError::Rejected { reason: NO_ALLOWANCE.to_string() }),
		)]
	);
}

/// An ended pairing gets nothing served on the app's transport either, and
/// the app learns what to do with its stored peer.
#[test]
fn an_ended_pairing_is_not_served_on_the_hosts_own_transport() {
	let pairing = Pairing::new(Ok(()), 0);
	block_on(pairing.signing_host.sso_responder().disconnect_paired_host(pairing.peer)).unwrap();
	let (message, _) = change(&pairing);

	assert_eq!(
		answer(&pairing, message),
		Ok(PairedAnswer::Ended { exit: ResponderExit::Revoked, messages: Vec::new() })
	);
}

/// A peer's `Disconnected` revokes its keys, as on the core's transport.
#[test]
fn a_peer_disconnect_on_the_hosts_own_transport_revokes_its_keys() {
	let pairing = Pairing::new(Ok(()), 0);
	let disconnect = RemoteMessage {
		message_id: "bye".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	};

	let answered = answer(&pairing, disconnect);

	assert_eq!(
		(answered, pairing.resume(pairing.peer)),
		(Ok(PairedAnswer::Disconnected), Ok(ResponderExit::Revoked))
	);
}

/// On the keys a change replaced, the same change sent again gets its answer
/// again, any other change is refused, and nothing else is answered; and the
/// app learns which keys to keep telling they are disconnected.
#[test]
fn replaced_keys_on_the_hosts_own_transport_get_only_the_same_answer_again() {
	let pairing = Pairing::new(Ok(()), 0);
	let (message, device) = change(&pairing);
	answer(&pairing, message.clone()).unwrap();
	let other = PendingSessionRotation::start(&pairing.host, "rotate-2".to_string()).unwrap();
	let other = RemoteMessage::request("rotate-2".to_string(), other.request());
	let ordinary = RemoteMessage {
		message_id: "bye".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	};
	let sso_responder = pairing.signing_host.sso_responder();
	let on_replaced =
		|message| said(&block_on(sso_responder.answer_on_replaced_keys(device, message)).unwrap());

	assert_eq!(
		(
			on_replaced(message),
			on_replaced(other),
			on_replaced(ordinary),
			block_on(sso_responder.replaced_peers(device)).unwrap(),
		),
		(
			vec![rotation_answer_data("rotate-1", Ok(())), v1::RemoteMessage::Disconnected],
			vec![rotation_answer_data("rotate-2", Err(RotateSessionError::Replaced))],
			Vec::new(),
			vec![pairing.peer],
		)
	);
}

/// Ordinary messages on the keys a change replaced spend none of the refusals
/// those keys give, so a different change still learns the keys were replaced.
#[test]
fn ordinary_messages_on_replaced_keys_leave_the_refusals_for_changes() {
	let pairing = Pairing::new(Ok(()), 0);
	let (message, device) = change(&pairing);
	answer(&pairing, message).unwrap();
	for sent in 0..=MAX_REFUSED_CHANGES {
		let ordinary = RemoteMessage {
			message_id: format!("ordinary-{sent}"),
			data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
		};
		answer(&pairing, ordinary).unwrap();
	}
	let other = PendingSessionRotation::start(&pairing.host, "rotate-2".to_string()).unwrap();
	let other = RemoteMessage::request("rotate-2".to_string(), other.request());

	assert_eq!(
		said(
			&block_on(pairing.signing_host.sso_responder().answer_on_replaced_keys(device, other))
				.unwrap()
		),
		vec![rotation_answer_data("rotate-2", Err(RotateSessionError::Replaced))]
	);
}

/// A host that lost its record of a served change, say by crashing before it
/// stored the new keys, gets the change's answer again when the pairing host
/// sends it again on the old keys, instead of an end it cannot recover from.
#[test]
fn the_same_key_change_sent_again_on_the_old_keys_gets_the_same_answer() {
	let pairing = Pairing::new(Ok(()), 0);
	let (message, device) = change(&pairing);

	let first = answer(&pairing, message.clone()).unwrap();
	let again = answer(&pairing, message).unwrap();

	let rekeyed = |answer: PairedAnswer| match answer {
		PairedAnswer::Rekeyed { messages, device } => Some((said(&messages), device)),
		_ => None,
	};
	assert_eq!(
		(rekeyed(first), rekeyed(again), pairing.observer.rekeyed().len()),
		(
			Some((
				vec![rotation_answer_data("rotate-1", Ok(())), v1::RemoteMessage::Disconnected],
				device,
			)),
			Some((
				vec![rotation_answer_data("rotate-1", Ok(())), v1::RemoteMessage::Disconnected],
				device,
			)),
			1,
		),
		"the change is recorded and reported once"
	);
}

/// A pairing past its lifetime is told so, as on the core's own transport.
#[test]
fn an_expired_pairing_is_told_on_the_hosts_own_transport() {
	let pairing = Pairing::new(Ok(()), crate::host_logic::session_times::SESSION_LIFETIME_SECS);
	let (message, _) = change(&pairing);

	let PairedAnswer::Ended { exit, messages } = answer(&pairing, message).unwrap() else {
		panic!("the pairing ended");
	};
	assert_eq!(
		(exit, said(&messages)),
		(ResponderExit::Expired, vec![v1::RemoteMessage::Disconnected])
	);
}

/// A transport opened for a wallet that is no longer active serves nothing,
/// rather than checking its peer against another wallet's records.
#[test]
fn a_transport_of_a_replaced_wallet_is_refused() {
	let pairing = Pairing::new(Ok(()), 0);
	let stale = sso_service(&pairing.signing_host);
	block_on(
		pairing
			.signing_host
			.activate_local_session(crate::host_logic::root_entropy::RootEntropy::new([0xcd; 16])),
	)
	.unwrap();
	let (message, _) = change(&pairing);

	let answered = block_on(pairing.signing_host.sso_responder().answer_paired_message(
		&stale,
		pairing.peer,
		message,
	));

	assert!(matches!(answered, Err(PairedAnswerError::WalletChanged)), "{answered:?}");
}

#[test]
fn only_a_key_change_is_reported_as_one() {
	let pairing = Pairing::new(Ok(()), 0);
	let (message, _) = change(&pairing);
	let disconnect = RemoteMessage {
		message_id: "bye".to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	};

	assert_eq!(
		[
			is_session_key_change(&message.encode()),
			is_session_key_change(&disconnect.encode()),
			is_session_key_change(&[0xff, 0x01]),
		],
		[true, false, false]
	);
}
