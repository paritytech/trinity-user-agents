//! Wallet and peer lifetimes for externally owned SSO transports.

use parity_scale_codec::Encode;

use super::HostRejection;
use crate::{
	PairedAnswer, PairedSsoPeer, ResponderExit,
	host_internal::sso_messages::{RemoteMessage, decode_remote_message},
	runtime::{SsoAccountHolderService, sso_service::Dispatch},
};

/// What a host running its own SSO transport does with one message a paired
/// host sent, as the runtime's `handle_paired_sso_request` decides it.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum PairedSsoOutcome {
	/// Post these SCALE-encoded `RemoteMessage`s through the peer's
	/// transport, in order.
	Respond {
		/// Messages to post.
		messages: Vec<Vec<u8>>,
	},
	/// The peer ended the session; the caller removes its transport and records.
	Disconnected,
	/// No response to post.
	Ignored,
	/// The pairing ended: post `messages` through the peer's transport, stop
	/// serving the peer, and drop or replace its stored pairing as `exit`
	/// says.
	Ended {
		/// Why, as `resume_pairing` would report it.
		exit: ResponderExit,
		/// What the peer is told: `Disconnected` when the pairing expired.
		messages: Vec<Vec<u8>>,
	},
	/// The peer moved to `device`'s keys: post `messages` through the peer's
	/// current transport, then store `device` in place of the peer and serve
	/// it instead.
	Rekeyed {
		/// The answer, then `Disconnected`, for the replaced keys.
		messages: Vec<Vec<u8>>,
		/// The peer's new keys.
		device: PairedSsoPeer,
	},
}

impl From<PairedAnswer> for PairedSsoOutcome {
	fn from(answer: PairedAnswer) -> Self {
		let encode = |messages: Vec<RemoteMessage>| messages.iter().map(Encode::encode).collect();
		match answer {
			PairedAnswer::Respond(messages) => Self::Respond { messages: encode(messages) },
			PairedAnswer::Disconnected => Self::Disconnected,
			PairedAnswer::Ignored => Self::Ignored,
			PairedAnswer::Ended { exit, messages } => {
				Self::Ended { exit, messages: encode(messages) }
			},
			PairedAnswer::Rekeyed { messages, device } => {
				Self::Rekeyed { messages: encode(messages), device }
			},
		}
	}
}

/// Whether `message`, a SCALE-encoded `RemoteMessage` a paired host sent,
/// asks to change the session's keys. A host passes every delivery of one to
/// `handle_paired_sso_request` or `answer_on_replaced_keys`, whatever its
/// filter of messages it already handled says, since a pairing host whose
/// answer was lost sends the same change again under the same message id.
/// Bytes that do not decode are not a key change.
#[uniffi::export]
pub fn is_session_key_change(message: Vec<u8>) -> bool {
	crate::runtime::is_session_key_change(&message)
}

/// Result for a caller that owns the authenticated SSO transport.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum SsoRequestOutcome {
	/// Response to post through the same peer's transport.
	Response {
		/// SCALE-encoded `RemoteMessage`, forwarded without interpretation.
		message: Vec<u8>,
	},
	/// The peer ended the session; the caller removes its transport and records.
	Disconnected,
	/// No response to post.
	Ignored,
}

#[uniffi::export]
impl SsoAccountHolderService {
	/// Apply Cancel immediately; other messages remain in the transport's request queue.
	pub fn handle_sso_control(
		&self,
		message: Vec<u8>,
	) -> Result<Option<SsoRequestOutcome>, HostRejection> {
		let message = decode_remote_message(&message).map_err(reject)?;
		Ok(self.handle_control(&message).map(outcome))
	}

	/// Answer one decrypted SCALE message using this peer's original wallet activation.
	pub async fn handle_sso_request(
		&self,
		message: Vec<u8>,
	) -> Result<SsoRequestOutcome, HostRejection> {
		let message = decode_remote_message(&message).map_err(reject)?;
		Ok(outcome(self.answer(message).await.map_err(reject)?))
	}
}

fn reject(error: impl core::fmt::Display) -> HostRejection {
	HostRejection::Rejected { reason: error.to_string() }
}

fn outcome(dispatch: Dispatch) -> SsoRequestOutcome {
	match dispatch {
		Dispatch::Response(answer) => {
			SsoRequestOutcome::Response { message: answer.message.encode() }
		},
		Dispatch::Disconnected => SsoRequestOutcome::Disconnected,
		Dispatch::NotARequest(_) | Dispatch::Withdraw(_) | Dispatch::Withdrawn => {
			SsoRequestOutcome::Ignored
		},
	}
}
