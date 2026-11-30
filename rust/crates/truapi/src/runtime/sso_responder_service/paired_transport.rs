//! A paired host served on a transport the host runs itself.
//!
//! The host reads and posts the session's statements; the core decides what
//! each message gets, with the same rules [`SsoResponderService::resume_pairing`]
//! applies on its own transport: an ended pairing is not served, a key change
//! is answered and recorded, a peer's `Disconnected` revokes its keys, and the
//! keys a change replaced get only that change's answer again, as
//! [`ReplacedKeyAnswers`] bounds it.
//!
//! [`ReplacedKeyAnswers`]: super::replaced_key_answers::ReplacedKeyAnswers

use tracing::warn;

use super::{
	PairedSsoPeer, ResponderExit, SsoResponderService,
	peers::{PairingEnd, PeerRecordsError, Replacement, Standing},
	rotation::{requested_rotation_message, rotation_answer},
};
use crate::{
	host_internal::sso_messages::{
		RemoteMessage, RemoteMessageData, RotateSessionRequest, RotateSessionResponse, v1,
	},
	runtime::{
		SsoAccountHolderService,
		authority::{AuthorityError, AuthoritySession},
		sso_remote::sso_message_id,
		sso_service::Dispatch,
	},
	unix_time::current_unix_secs,
};

/// What a host running its own transport does with one message a paired
/// host sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairedAnswer {
	/// Post these messages through the peer's transport, in order.
	Respond(Vec<RemoteMessage>),
	/// The peer ended the session: remove its transport and records.
	Disconnected,
	/// Nothing to post.
	Ignored,
	/// The pairing ended: post `messages` through the peer's transport, stop
	/// serving the peer, and drop or replace its stored pairing as `exit`
	/// says.
	Ended {
		/// Why the pairing ended, as `resume_pairing` reports it.
		exit: ResponderExit,
		/// What the peer is told: `Disconnected` when the pairing expired,
		/// nothing when it was told already.
		messages: Vec<RemoteMessage>,
	},
	/// The peer moved to `device`'s keys: post these messages through the
	/// peer's current transport, then store `device` in place of the peer and
	/// serve it instead.
	Rekeyed {
		/// Messages for the replaced keys: the answer, then `Disconnected`.
		messages: Vec<RemoteMessage>,
		/// The peer's new keys.
		device: PairedSsoPeer,
	},
}

/// Why a message on a host-owned transport got no answer.
#[derive(Debug, derive_more::Display)]
#[must_use]
pub enum PairedAnswerError {
	/// The peer records could not be used.
	#[display("{_0}")]
	Records(PeerRecordsError),
	/// The account holder could not answer.
	#[display("{_0}")]
	Service(AuthorityError),
	/// No wallet is active, so no pairing can be checked.
	#[display("signing host has no active local session")]
	NoWallet,
	/// The wallet the transport was opened for is no longer the active one.
	#[display("the SSO transport belongs to a wallet that is no longer active")]
	WalletChanged,
}

impl From<PeerRecordsError> for PairedAnswerError {
	fn from(error: PeerRecordsError) -> Self {
		Self::Records(error)
	}
}

impl From<AuthorityError> for PairedAnswerError {
	fn from(error: AuthorityError) -> Self {
		Self::Service(error)
	}
}

/// Whether `message`, SCALE-encoded, asks to change the session's keys.
/// Bytes that do not decode are not.
#[cfg(not(target_arch = "wasm32"))]
pub fn is_session_key_change(message: &[u8]) -> bool {
	crate::host_internal::sso_messages::decode_remote_message(message)
		.is_ok_and(|message| requested_rotation_message(&message).is_some())
}

impl SsoResponderService {
	/// What `peer`'s `message`, read from the host's own transport, gets.
	/// `service` answers its ordinary requests, as it does for
	/// [`SsoAccountHolderService::answer`], and names the wallet the pairing
	/// is checked under, which has to be the active one.
	///
	/// A peer `Disconnected` revokes its keys; when that cannot be stored the
	/// session still ends, since the transport goes either way.
	pub async fn answer_paired_message(
		&self,
		service: &SsoAccountHolderService,
		peer: PairedSsoPeer,
		message: RemoteMessage,
	) -> Result<PairedAnswer, PairedAnswerError> {
		service
			.require_current_session()
			.map_err(|_| PairedAnswerError::WalletChanged)?;
		let wallet_session = service.wallet_session();
		let standing = self
			.update_peers(wallet_session, |records, now| records.standing(peer, now))
			.await?;
		let request = requested_rotation_message(&message);
		if let Standing::Ended(ended) = standing {
			return Ok(self.ended(peer, ended, &message, request.as_ref()));
		}
		if let Some(request) = request {
			return Ok(self.key_change(wallet_session, peer, &message, &request).await);
		}
		let answer = match service.answer(message).await? {
			Dispatch::Response(answer) => PairedAnswer::Respond(vec![answer.message]),
			Dispatch::Disconnected => PairedAnswer::Disconnected,
			Dispatch::NotARequest(_) | Dispatch::Withdraw(_) | Dispatch::Withdrawn => {
				PairedAnswer::Ignored
			},
		};
		if answer == PairedAnswer::Disconnected &&
			let Err(error) = self
				.update_peers(wallet_session, |records, _| {
					records.retire(peer, PairingEnd::Revoked)
				})
				.await
		{
			warn!(%error, "could not record that the paired host disconnected");
		}
		Ok(answer)
	}

	/// What `message` gets from `peer`, whose pairing ended for `ended`. The
	/// change that moved the pairing, sent again on the keys it replaced, is
	/// answered again, so a host that lost its record of the change before
	/// posting the answer recovers it.
	fn ended(
		&self,
		peer: PairedSsoPeer,
		ended: PairingEnd,
		message: &RemoteMessage,
		request: Option<&RotateSessionRequest>,
	) -> PairedAnswer {
		match ended {
			PairingEnd::Expired => {
				PairedAnswer::Ended { exit: ResponderExit::Expired, messages: vec![disconnected()] }
			},
			PairingEnd::Revoked => {
				PairedAnswer::Ended { exit: ResponderExit::Revoked, messages: Vec::new() }
			},
			PairingEnd::Replaced { by, request_id } => {
				let change = Replacement { peer, request_id };
				let answer = request.and_then(|request| {
					let same_change = change.is_same_change(by, &message.message_id, request);
					self.replaced_key_answer(peer, &message.message_id, same_change)
				});
				match answer {
					Some(Ok(())) => PairedAnswer::Rekeyed {
						messages: vec![
							rotation_answer(&message.message_id, Ok(())),
							disconnected(),
						],
						device: by,
					},
					Some(Err(_)) | None => PairedAnswer::Ended {
						exit: ResponderExit::Rekeyed { device: by },
						messages: Vec::new(),
					},
				}
			},
		}
	}

	/// Answer `peer`'s key change `request`, sent as `message`.
	async fn key_change(
		&self,
		wallet_session: &AuthoritySession,
		peer: PairedSsoPeer,
		message: &RemoteMessage,
		request: &RotateSessionRequest,
	) -> PairedAnswer {
		let device = PairedSsoPeer {
			statement_account_id: request.statement_account_id,
			encryption_public_key: request.encryption_public_key,
		};
		let answer = self
			.answer_key_change(wallet_session, peer, device, request, &message.message_id)
			.await;
		let served = answer.is_ok();
		let reply = rotation_answer(&message.message_id, answer);
		if !served {
			return PairedAnswer::Respond(vec![reply]);
		}
		self.forget_device_allowance(peer).await;
		PairedAnswer::Rekeyed { messages: vec![reply, disconnected()], device }
	}

	/// What `message`, read on keys `peer`'s pairing replaced, gets, as
	/// [`ReplacedKeyAnswers`] bounds it: the change that made `peer`'s keys,
	/// sent again, gets its answer and `Disconnected` again, any other change
	/// is refused as replaced, and nothing else is answered. The host posts
	/// exactly what this returns.
	///
	/// [`ReplacedKeyAnswers`]: super::replaced_key_answers::ReplacedKeyAnswers
	pub async fn answer_on_replaced_keys(
		&self,
		peer: PairedSsoPeer,
		message: RemoteMessage,
	) -> Result<Vec<RemoteMessage>, PairedAnswerError> {
		let Some(request) = requested_rotation_message(&message) else {
			return Ok(Vec::new());
		};
		let wallet_session = self.wallet_session().map_err(|_| PairedAnswerError::NoWallet)?;
		let replacement = self
			.update_peers(&wallet_session, |records, now| records.replacement(peer, now).cloned())
			.await?;
		let Some(replacement) = replacement else {
			return Ok(Vec::new());
		};
		let same_change = replacement.is_same_change(peer, &message.message_id, &request);
		let Some(answer) =
			self.replaced_key_answer(replacement.peer, &message.message_id, same_change)
		else {
			return Ok(Vec::new());
		};
		let reply = rotation_answer(&message.message_id, answer);
		Ok(if same_change { vec![reply, disconnected()] } else { vec![reply] })
	}

	/// The answer the replaced keys `replaced` give to a change sent under
	/// `request_id`, if they still give one.
	fn replaced_key_answer(
		&self,
		replaced: PairedSsoPeer,
		request_id: &str,
		same_change: bool,
	) -> Option<RotateSessionResponse> {
		self.replaced_key_answers
			.lock()
			.expect("replaced key answers mutex poisoned")
			.entry(replaced.statement_account_id)
			.or_default()
			.answer(request_id, same_change, current_unix_secs())
	}

	/// Every key `peer`'s pairing moved away from, newest first, on which a
	/// host running its own transport keeps a `Disconnected` published, so a
	/// pairing host that was away learns its keys were replaced.
	pub async fn replaced_peers(
		&self,
		peer: PairedSsoPeer,
	) -> Result<Vec<PairedSsoPeer>, PairedAnswerError> {
		let wallet_session = self.wallet_session().map_err(|_| PairedAnswerError::NoWallet)?;
		Ok(self
			.update_peers(&wallet_session, |records, _| records.replaced_keys(peer))
			.await?)
	}
}

/// The `Disconnected` a signing host posts on keys it no longer serves.
fn disconnected() -> RemoteMessage {
	RemoteMessage {
		message_id: sso_message_id(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	}
}

#[cfg(test)]
mod tests;
