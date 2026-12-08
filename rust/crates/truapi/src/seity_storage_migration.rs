//! One-time upgrade of the deployed Seity key tags. Values retain their original
//! SCALE representation, including disclosure revisions and replay tombstones.

use std::collections::HashMap;

use parity_scale_codec::{Decode, DecodeAll, Encode};

use crate::{
	platform::CoreStorageKey,
	runtime::profile::{decode_disclosure_state, validate_received_slot},
	ProductId,
};

/// Raw completion key, excluded when a host transfers bootstrap values between stores.
pub const MARKER: &[u8] = b"seity-profile-storage-keys/v033";
pub(crate) const COMPLETE: &[u8] = &[1];

pub(crate) fn migration_complete(value: Option<&[u8]>) -> Result<bool, String> {
	match value {
		None => Ok(false),
		Some(COMPLETE) => Ok(true),
		Some(_) => Err("invalid Seity profile storage migration marker".into()),
	}
}

pub(crate) fn legacy_profile_key(raw: &[u8]) -> Result<Option<CoreStorageKey>, String> {
	let Some((&tag, mut tail)) = raw.split_first() else {
		return Ok(None);
	};
	match tag {
		// Other lengths cannot be legacy disclosures; in 0.33 this tag also
		// names a stack record. The value resolves the exact-length overlap.
		17 if tail.len() == 64 => {},
		18 | 19 => {},
		_ => return Ok(None),
	}
	let invalid = |_| "invalid legacy Seity profile storage key".to_owned();
	let (root_public_key, genesis_hash) =
		<([u8; 32], [u8; 32])>::decode(&mut tail).map_err(invalid)?;
	let key = match tag {
		17 => CoreStorageKey::ProfileDisclosure { root_public_key, genesis_hash },
		18 => {
			let old = String::decode_all(&mut tail).map_err(invalid)?;
			let product_id: ProductId = old.parse().map_err(|_| {
				"invalid product identifier in legacy Seity profile storage key".to_owned()
			})?;
			// Legacy Chat keys came from authenticated, canonical product IDs.
			// Do not collapse two stored slots into one on normalization.
			if product_id.as_str() != old {
				return Err("noncanonical product identifier in legacy Seity profile storage key".into());
			}
			CoreStorageKey::ProfileReferencesReceived { root_public_key, genesis_hash, product_id }
		},
		_ if tail.is_empty() => {
			CoreStorageKey::ProfilePersonalReferencesReceived { root_public_key, genesis_hash }
		},
		_ => return Err("trailing bytes in legacy Seity profile storage key".into()),
	};
	Ok(Some(key))
}

/// Validate the original value before moving it. `false` means the tag-17
/// candidate is a StackRecord, not a disclosure.
pub(crate) fn validate_legacy_profile_value(
	key: &CoreStorageKey,
	value: &[u8],
) -> Result<bool, String> {
	match key {
		CoreStorageKey::ProfileDisclosure { .. } => {
			// StackReader serializes a JSON object (first byte `{`). A legacy
			// disclosure starts either with ff 50 44 02 or a SCALE String
			// length. 0x7b is big-integer compact mode with a 34-byte payload,
			// impossible for String's Compact<u32> length.
			if value.starts_with(b"{") {
				return Ok(false);
			}
			decode_disclosure_state(value)?;
		},
		CoreStorageKey::ProfileReferencesReceived { .. } => {
			validate_received_slot(value, false)?;
		},
		CoreStorageKey::ProfilePersonalReferencesReceived { .. } => {
			validate_received_slot(value, true)?;
		},
		_ => unreachable!("legacy_profile_key only returns profile slots"),
	}
	Ok(true)
}

pub(crate) const CONFLICT: &str = "conflicting value at the new Seity profile storage key";

/// Upgrade a CLI core store in memory. On error the map is unchanged. The
/// caller holds the store lock and must durably persist a changed map before
/// letting the runtime use it.
pub fn migrate_core_storage_map(storage: &mut HashMap<Vec<u8>, Vec<u8>>) -> Result<bool, String> {
	if migration_complete(storage.get(MARKER).map(Vec::as_slice))? {
		return Ok(false);
	}
	let mut moves = Vec::new();
	for (old, value) in storage.iter() {
		if let Some(key) = legacy_profile_key(old)?
			&& validate_legacy_profile_value(&key, value)?
		{
			let new = key.encode();
			if storage.get(&new).is_some_and(|existing| existing != value) {
				return Err(CONFLICT.into());
			}
			moves.push((old.clone(), new));
		}
	}
	for (old, new) in moves {
		let value = storage.remove(&old).expect("validated legacy row");
		storage.insert(new, value);
	}
	storage.insert(MARKER.to_vec(), COMPLETE.to_vec());
	Ok(true)
}
