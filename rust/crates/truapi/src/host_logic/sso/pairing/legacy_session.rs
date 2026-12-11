//! One-way decoder for the legacy desktop V2 session.

use parity_scale_codec::{Decode, DecodeAll};

use super::{PairingDeviceIdentity, pairing_host_session_info, peer_response_channel};
use crate::host_logic::{session::SessionInfo, x25519_seal::X25519PrivateKey};

const LEGACY_DESKTOP_V2: u8 = 2;
const X25519_CHANNELS: u8 = 0;

// Frozen layout of the legacy useragent-kit SsoSessionV2 export, not the pairing wire protocol.
#[derive(Decode, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
struct LegacySessionV2 {
	device_statement_secret: [u8; 64],
	device_statement_public: [u8; 32],
	device_encryption_secret: [u8; 32],
	peer_statement: [u8; 32],
	peer_root: [u8; 32],
	identity_chat_secret: [u8; 32],
	peer_sso_encryption: [u8; 32],
	peer_device_encryption: [u8; 32],
	product_entropy_source: [u8; 32],
	channel_kind: u8,
	own_topic: [u8; 32],
	peer_topic: [u8; 32],
	request_channel: [u8; 32],
	response_channel: [u8; 32],
	peer_request_channel: [u8; 32],
	peer_response_channel: [u8; 32],
}

/// Parse the legacy desktop bootstrap with exact encoding and matching keypairs.
pub fn decode_device(bytes: &[u8]) -> Result<PairingDeviceIdentity, String> {
	let mut input = bytes;
	let device = PairingDeviceIdentity::decode_all(&mut input)
		.map_err(|_| "invalid legacy pairing device encoding")?;
	let statement = schnorrkel::SecretKey::from_bytes(&device.statement_store_secret)
		.map_err(|_| "invalid legacy pairing statement key")?;
	let encryption = X25519PrivateKey::from(device.encryption_secret_key);
	if statement.to_public().to_bytes() != device.statement_store_public_key ||
		encryption.public_key().0 != device.encryption_public_key
	{
		return Err("legacy device public keys do not match their secrets".into());
	}
	Ok(device)
}

/// Translate the legacy X25519 pairing layout, checking all stored channel identifiers.
pub fn decode_session(device: PairingDeviceIdentity, bytes: &[u8]) -> Result<SessionInfo, String> {
	let Some((&LEGACY_DESKTOP_V2, mut data)) = bytes.split_first() else {
		return Err("unsupported legacy pairing session version".into());
	};
	let legacy = LegacySessionV2::decode_all(&mut data)
		.map_err(|_| "invalid legacy pairing session encoding")?;
	if legacy.channel_kind != X25519_CHANNELS {
		return Err("unsupported legacy pairing channel key format".into());
	}
	if legacy.device_statement_public != device.statement_store_public_key ||
		legacy.device_statement_secret != device.statement_store_secret ||
		legacy.device_encryption_secret != device.encryption_secret_key
	{
		return Err("legacy session belongs to a different pairing device".into());
	}
	schnorrkel::PublicKey::from_bytes(&legacy.peer_statement)
		.map_err(|_| "invalid paired statement signer")?;
	let sso = pairing_host_session_info(device, legacy.peer_statement, legacy.peer_sso_encryption)?;
	if sso.session_id_own != legacy.own_topic ||
		sso.session_id_peer != legacy.peer_topic ||
		sso.request_channel != legacy.request_channel ||
		sso.response_channel != legacy.response_channel ||
		sso.peer_request_channel != legacy.peer_request_channel ||
		peer_response_channel(&sso) != legacy.peer_response_channel
	{
		return Err("legacy session channel identifiers do not match its keys".into());
	}
	// The host authenticates the export. The peer root, product entropy source,
	// and identity chat secret cannot be verified against the V2 channel keys.
	Ok(SessionInfo {
		public_key: legacy.peer_root,
		sso: Some(sso),
		root_entropy_source: Some(legacy.product_entropy_source),
		identity_account_id: Some(legacy.peer_statement),
		identity_chat_private_key: Some(legacy.identity_chat_secret),
		peer_device_enc_public_key: Some(legacy.peer_device_encryption),
		lite_username: None,
		full_username: None,
	})
}
