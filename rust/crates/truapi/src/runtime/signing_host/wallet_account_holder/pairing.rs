//! Pairing answers and SSO transport keys under the active wallet.

use super::WalletAccountHolder;
use crate::{
	host_logic::{
		session::SsoSessionInfo,
		sso::pairing::{establish_responder_session_info, latest},
	},
	platform::PairedSsoPeer,
	runtime::{
		authority::{AuthorityError, AuthoritySession},
		sso_responder_service::{PairingCode, prepare_handshake_answer},
	},
};

impl WalletAccountHolder {
	/// Verify both keys of an externally owned SSO transport.
	pub fn require_sso_identity(
		&self,
		session: &AuthoritySession,
		statement_public_key: [u8; 32],
		encryption_public_key: [u8; 32],
	) -> Result<(), AuthorityError> {
		self.with_keys(session, |keys| {
			let (identity, _) = keys.responder_identity()?;
			if identity.statement_public_key != statement_public_key ||
				identity.encryption_public_key != encryption_public_key
			{
				return Err(AuthorityError::Unavailable {
					reason: "SSO transport identity does not match the active wallet".to_string(),
				});
			}
			Ok(())
		})
	}

	/// Derive transport material for a peer under the selected activation.
	pub fn sso_session(
		&self,
		session: &AuthoritySession,
		peer: PairedSsoPeer,
	) -> Result<SsoSessionInfo, AuthorityError> {
		self.with_keys(session, |keys| {
			let (identity, _) = keys.responder_identity()?;
			establish_responder_session_info(
				&identity,
				peer.statement_account_id,
				peer.encryption_public_key,
			)
			.map_err(|reason| AuthorityError::Unknown { reason })
		})
	}

	/// Encrypt delegated derivation material before it leaves the wallet.
	pub fn pairing_answer(
		&self,
		session: &AuthoritySession,
		code: &PairingCode,
		device_enc_pub_key: [u8; 32],
	) -> Result<Vec<u8>, AuthorityError> {
		self.with_keys(session, |keys| {
			let peer = code.peer();
			let (identity, chat_private_key) = keys.responder_identity()?;
			let transport = establish_responder_session_info(
				&identity,
				peer.statement_account_id,
				peer.encryption_public_key,
			)
			.map_err(|reason| AuthorityError::Unknown { reason })?;
			let answer = latest::HandshakeAnswer::Success(Box::new(latest::Success {
				identity_account_id: identity.statement_public_key,
				root_account_id: session.public_key,
				identity_chat_private_key: chat_private_key,
				sso_enc_pub_key: identity.encryption_public_key,
				device_enc_pub_key,
				root_entropy_source: keys.root_entropy_source(),
			}));
			prepare_handshake_answer(&transport, code, answer)
				.map_err(|reason| AuthorityError::Unknown { reason })
		})
	}
}
