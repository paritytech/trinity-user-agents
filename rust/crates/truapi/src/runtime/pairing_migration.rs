//! Staging for trusted hosts migrating an earlier V2 pairing profile.

use std::collections::BTreeSet;

use parity_scale_codec::Encode;
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use sp_crypto_hashing::blake2_256;
use thiserror::Error;
use zeroize::Zeroizing;

use super::{allowances::stage_bulletin_allowances, authority::BulletinAllowanceKey};
use crate::{
	host_logic::{session::encode_persisted_session, sso::pairing::legacy_session},
	platform::{CoreStorageKey, ProductId, Stack},
};

const MAX_BULLETIN_SLOTS: usize = 128;
const MAX_BULLETIN_SLOTS_BYTES: usize = 64 * 1024;

/// Legacy paired state decrypted and selected by the trusted embedding host.
pub struct LegacyPairing<'a> {
	/// Source Asset Hub, People, then Bulletin genesis hashes from the legacy profile's trusted
	/// configuration.
	pub source_chains: [[u8; 32]; 3],
	/// Opaque bytes of the persisted desktop pairing device.
	pub device: &'a [u8],
	/// Established session when the legacy profile was paired.
	pub session: Option<LegacyPairedSession<'a>>,
}

/// Session and any slots the host proved came from that same session.
pub struct LegacyPairedSession<'a> {
	/// Opaque bytes of the persisted V2 session.
	pub bytes: &'a [u8],
	/// Peer identity from the host's selected encrypted profile.
	pub expected_peer_identity: [u8; 32],
	/// Optional JSON map with a session fingerprint from the same profile read.
	pub bulletin_slots: Option<LegacyBulletinSlots<'a>>,
}

/// The legacy session's Bulletin grants, not an authorization source on their own.
pub struct LegacyBulletinSlots<'a> {
	/// Legacy decrypted product-id to slot-signer map.
	pub bytes: &'a [u8],
	/// BLAKE2b-256 digest of the exact session bytes the trusted host bound to this map.
	pub source_session_digest: [u8; 32],
}

/// A record to commit in the embedding host's encrypted core storage transaction.
/// Bytes are private to the host and are wiped on drop.
pub struct PairingStorageRecord {
	/// Key understood by the canonical core storage callbacks.
	pub key: CoreStorageKey,
	/// Canonical opaque payload; never expose it to products.
	pub value: Zeroizing<Vec<u8>>,
}

/// Migration validation failures. Nothing is written or activated on failure.
#[derive(Debug, Error)]
pub enum PairingMigrationError {
	/// The selected core stack does not own the legacy profile's chain state.
	#[error("legacy pairing belongs to a different chain stack")]
	WrongStack,
	/// Invalid, unsupported or cross-device legacy pairing.
	#[error("{0}")]
	LegacyEncoding(String),
	/// Supplied session is not for the selected wallet identity.
	#[error("legacy session belongs to a different peer")]
	WrongPeer,
	/// The supplied allowance map belongs to a different session.
	#[error("legacy Bulletin allowance map belongs to a different session")]
	WrongSlotSource,
	/// Malformed map, foreign/duplicate products or invalid signer bytes.
	#[error("invalid legacy Bulletin allowance map: {0}")]
	InvalidSlots(String),
}

/// Validate legacy device, session and optional Bulletin allowances without opening a connection.
///
/// The host must keep the old coordinator stopped and commit all records atomically in the selected
/// stack's empty encrypted slots, then use the normal stored-session activation. Do not stage again
/// after the profile's migration marker or disconnect/replacement fence is written.
pub fn stage_legacy_pairing(
	stack: &Stack,
	source: LegacyPairing<'_>,
) -> Result<Vec<PairingStorageRecord>, PairingMigrationError> {
	let chains = stack.chains();
	if source.source_chains != [chains.asset_hub, chains.people, chains.bulletin] {
		return Err(PairingMigrationError::WrongStack);
	}
	let device = legacy_session::decode_device(source.device)
		.map_err(PairingMigrationError::LegacyEncoding)?;
	let Some(paired) = source.session else {
		return Ok(vec![PairingStorageRecord {
			key: CoreStorageKey::PairingDeviceIdentity,
			value: Zeroizing::new(device.encode()),
		}]);
	};
	let session = legacy_session::decode_session(device, paired.bytes)
		.map_err(PairingMigrationError::LegacyEncoding)?;
	if session.identity_account_id != Some(paired.expected_peer_identity) {
		return Err(PairingMigrationError::WrongPeer);
	}
	let mut staged = Vec::with_capacity(if paired.bulletin_slots.is_some() { 2 } else { 1 });
	if let Some(slots) = paired.bulletin_slots {
		if blake2_256(paired.bytes) != slots.source_session_digest {
			return Err(PairingMigrationError::WrongSlotSource);
		}
		let slots = decode_slots(stack, slots.bytes)?;
		let (key, value) = stage_bulletin_allowances(&stack.run(), &session, slots)
			.map_err(|error| PairingMigrationError::InvalidSlots(error.to_string()))?;
		staged.push(PairingStorageRecord { key, value: Zeroizing::new(value) });
	}
	staged.push(PairingStorageRecord {
		key: CoreStorageKey::AuthSession,
		value: Zeroizing::new(encode_persisted_session(&session)),
	});
	Ok(staged)
}

fn decode_slots(
	stack: &Stack,
	bytes: &[u8],
) -> Result<Vec<(ProductId, BulletinAllowanceKey)>, PairingMigrationError> {
	if bytes.len() > MAX_BULLETIN_SLOTS_BYTES {
		return Err(PairingMigrationError::InvalidSlots("map exceeds byte limit".into()));
	}
	let SlotMap(slots) = serde_json::from_slice(bytes).map_err(|_| {
		PairingMigrationError::InvalidSlots("malformed, duplicate or too many entries".into())
	})?;
	for (product, _) in &slots {
		stack.require_served(product).map_err(|_| {
			PairingMigrationError::InvalidSlots("product is not served by this stack".into())
		})?;
	}
	Ok(slots)
}

struct SlotMap(Vec<(ProductId, BulletinAllowanceKey)>);

impl<'de> Deserialize<'de> for SlotMap {
	fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
		struct Slots;
		impl<'de> Visitor<'de> for Slots {
			type Value = SlotMap;

			fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
				formatter.write_str("a map of product IDs to Bulletin slot signers")
			}

			fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<SlotMap, M::Error> {
				use serde::de::Error;
				let mut seen = BTreeSet::new();
				let mut slots = Vec::new();
				while let Some((product, signer)) = map.next_entry::<String, String>()? {
					let signer = Zeroizing::new(signer);
					let product: ProductId =
						product.parse().map_err(|_| M::Error::custom("invalid product ID"))?;
					if slots.len() == MAX_BULLETIN_SLOTS || !seen.insert(product.clone()) {
						return Err(M::Error::custom("too many or duplicate products"));
					}
					let mut secret = Zeroizing::new([0; 64]);
					hex::decode_to_slice(
						signer.strip_prefix("0x").unwrap_or(&signer),
						&mut *secret,
					)
					.map_err(|_| M::Error::custom("invalid slot key encoding"))?;
					let key = BulletinAllowanceKey::from_secret_slice(&*secret)
						.map_err(|_| M::Error::custom("invalid slot key"))?;
					slots.push((product, key));
				}
				Ok(SlotMap(slots))
			}
		}
		decoder.deserialize_map(Slots)
	}
}

#[cfg(test)]
mod tests;
