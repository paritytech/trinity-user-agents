//! Handshake wire envelopes and conversions between their payloads.

use parity_scale_codec::{DecodeAll, Encode};
use thiserror::Error;
use zeroize::Zeroizing;

use super::{v2, v3};
use crate::{
	host_logic::x25519_seal::{SealError, SealedBox, X25519PrivateKey},
	latest::X25519PublicKey,
	versioned::IntoLatest,
};

truapi_macros::versioned_type! {
	/// Versioned SCALE payload embedded in the pairing deeplink.
	///
	/// Host-spec B.1.1 defines the deeplink as lowercase hex of this SCALE payload:
	/// <https://github.com/paritytech/host-spec/blob/adb3989208ae1c2107dbf0159611353e6989422c/spec/B-inter-host.md?plain=1#L12-L22>
	pub enum HandshakeProposal {
		/// v2 proposal carrying the host device keys and display metadata.
		V2 => v2::HandshakeProposal,
		/// v3 proposal, whose metadata a reader takes with keys it does not know.
		V3 => v3::HandshakeProposal,
	}
	/// Versioned encrypted response posted by the wallet to the pairing topic,
	/// in the version of the proposal it answers.
	pub enum HandshakeResponse {
		/// Answer to a v2 proposal, encrypted to the host's advertised X25519 key.
		V2 => v2::HandshakeResponse,
		/// Answer to a v3 proposal. Its payload is the v2 one.
		V3 => v2::HandshakeResponse,
	}
}

impl IntoLatest for HandshakeProposal {
	fn into_latest(self) -> Self::Latest {
		let (device, entries) = match self {
			Self::V2(v2::HandshakeProposal { device, metadata }) => (device, metadata),
			Self::V3(latest) => return latest,
		};
		let entries: Vec<v3::MetadataEntry> = entries
			.into_iter()
			.filter_map(|v2::MetadataEntry(key, value)| {
				let key = match key {
					v2::MetadataKey::HostName => v3::MetadataKey::HostName,
					v2::MetadataKey::HostVersion => v3::MetadataKey::HostVersion,
					v2::MetadataKey::PlatformType => v3::MetadataKey::PlatformType,
					v2::MetadataKey::PlatformVersion => v3::MetadataKey::PlatformVersion,
					v2::MetadataKey::Custom(key) if key == super::STACK_METADATA_KEY => {
						v3::MetadataKey::Stack
					},
					v2::MetadataKey::Custom(_) | v2::MetadataKey::HostIcon => return None,
				};
				Some(v3::MetadataEntry { key, value })
			})
			.collect();
		v3::HandshakeProposal { device, metadata: v3::Metadata(entries) }
	}
}

/// Why a pairing host could not read the wallet's answer.
#[derive(Debug, Error)]
#[must_use]
pub enum HandshakeDecryptionError {
	/// The ciphertext cannot hold a nonce and an authentication tag.
	#[error("encrypted SSO handshake answer is too short")]
	TooShort,
	/// The ephemeral key is invalid or the ciphertext failed authentication.
	#[error("failed to decrypt SSO handshake answer: {0}")]
	Decrypt(#[source] SealError),
	/// The decrypted bytes do not encode one complete answer.
	#[error("invalid SSO handshake answer: {0}")]
	Decode(#[from] parity_scale_codec::Error),
}

impl HandshakeResponse {
	/// Read the wallet's answer with the private key for this pairing code.
	///
	/// Rejects unauthenticated messages and malformed or trailing plaintext.
	pub fn decrypt(
		self,
		secret: [u8; 32],
	) -> Result<super::latest::HandshakeAnswer, HandshakeDecryptionError> {
		match self {
			Self::V2(response) | Self::V3(response) => response.open::<v2::HandshakeAnswer>(secret),
		}
	}
}

impl v2::HandshakeAnswer {
	/// Encrypt this answer for the peer that presented the pairing code.
	///
	/// Each reply uses a fresh ephemeral key. Fails if randomness is unavailable
	/// or the peer's key cannot be used for key agreement.
	pub fn encrypt(&self, peer_key: [u8; 32]) -> Result<v2::HandshakeResponse, SealError> {
		v2::HandshakeResponse::seal(self, peer_key)
	}
}

impl v2::HandshakeResponse {
	fn seal(answer: &impl Encode, peer_key: [u8; 32]) -> Result<Self, SealError> {
		let plaintext = Zeroizing::new(answer.encode());
		let sealed = SealedBox::seal(X25519PublicKey(peer_key), &plaintext)?;
		Ok(Self { encrypted_message: sealed.encrypted, public_key: sealed.ephemeral_public.0 })
	}

	fn open<Answer: DecodeAll>(self, secret: [u8; 32]) -> Result<Answer, HandshakeDecryptionError> {
		let sealed = SealedBox {
			ephemeral_public: X25519PublicKey(self.public_key),
			encrypted: self.encrypted_message,
		};
		let plaintext =
			sealed.open(&X25519PrivateKey::from(secret)).map_err(|error| match error {
				SealError::TooShort(_) => HandshakeDecryptionError::TooShort,
				other => HandshakeDecryptionError::Decrypt(other),
			})?;
		let plaintext = Zeroizing::new(plaintext);
		Ok(Answer::decode_all(&mut plaintext.as_slice())?)
	}
}
