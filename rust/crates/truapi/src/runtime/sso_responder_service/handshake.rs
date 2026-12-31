//! Prepare wallet replies to the host that presented a pairing code.

use parity_scale_codec::Encode;
use thiserror::Error;

use super::PairingCode;
use crate::{
	host_logic::{
		session::SsoSessionInfo,
		sso::pairing::{self, VersionedHandshakeResponse, latest, v2},
		statement_store,
		x25519_seal::SealError,
	},
	runtime::{authority::AuthorityError, sso_remote, versioning::VersionedOutput},
};

/// Encrypt and sign one reply in the version of the pairing code.
///
/// The wallet prepares the statement while its keys are available, before
/// submission can suspend. Fails if encryption or signing fails.
pub fn prepare_handshake_answer(
	transport: &SsoSessionInfo,
	code: &PairingCode,
	answer: latest::HandshakeAnswer,
) -> Result<Vec<u8>, AuthorityError> {
	let peer = code.peer();
	let response = code
		.reply(answer)
		.map_err(|error| AuthorityError::Unknown { reason: error.to_string() })?;
	let topic = pairing::bootstrap_topic(peer.statement_account_id, peer.encryption_public_key);
	statement_store::build_signed_statement(
		transport,
		topic,
		topic,
		response.encode(),
		sso_remote::fresh_statement_expiry(),
	)
	.map_err(|reason| AuthorityError::Unknown { reason })
}

impl PairingCode {
	fn reply(
		&self,
		answer: latest::HandshakeAnswer,
	) -> Result<VersionedHandshakeResponse, ReplyError> {
		self.0.reply((self.peer().encryption_public_key, answer))
	}
}

#[derive(Debug, Error)]
#[must_use]
enum ReplyError {
	#[error("unsupported pairing handshake version {0}")]
	UnsupportedVersion(u8),
	#[error("failed to encrypt SSO handshake response: {0}")]
	Encrypt(#[from] SealError),
}

impl VersionedOutput for Result<VersionedHandshakeResponse, ReplyError> {
	type Latest = ([u8; 32], latest::HandshakeAnswer);

	fn from_latest((peer_key, answer): Self::Latest, version: u8) -> Self {
		use VersionedHandshakeResponse::{V2, V3};

		match version {
			2 => Ok(V2(v2::HandshakeAnswer::encrypt(&answer, peer_key)?)),
			3 => Ok(V3(v2::HandshakeAnswer::encrypt(&answer, peer_key)?)),
			other => Err(ReplyError::UnsupportedVersion(other)),
		}
	}
}
