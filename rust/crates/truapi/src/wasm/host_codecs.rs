//! Stateless codecs for host adapters.

use crate::host_internal::bulletin::BulletinCid;
use wasm_bindgen::prelude::*;

const ACCOUNT_ID_LEN: usize = 32;
const CHECKSUM_LEN: usize = 2;
const MAX_ADDRESS_BYTES: usize = 2 + ACCOUNT_ID_LEN + CHECKSUM_LEN;
// 36 bytes can use at most 50 Base58 symbols.
const MAX_ADDRESS_CHARS: usize = 50;

/// Convert an exact 32-byte Bulletin preimage key into its CIDv1 string.
/// The key is already a digest; this does not hash it again.
#[wasm_bindgen(js_name = bulletinCidFromPreimageKey)]
pub fn bulletin_cid_from_preimage_key(key: &[u8]) -> Result<String, JsValue> {
	let key = <[u8; 32]>::try_from(key)
		.map_err(|_| JsValue::from_str("Bulletin preimage key must be 32 bytes"))?;
	Ok(BulletinCid::from(key).to_string())
}

/// Encode a 32-byte account ID under a specific SS58 prefix.
#[wasm_bindgen(js_name = encodeSs58Address)]
pub fn encode_ss58_address(account_id: &[u8], prefix: f64) -> Result<String, JsValue> {
	if account_id.len() != ACCOUNT_ID_LEN {
		return Err(JsValue::from_str("SS58 account ID must be 32 bytes"));
	}
	let prefix = ss58_prefix(prefix)?;
	let mut encoded = [0; MAX_ADDRESS_BYTES];
	let header_len = if prefix < 64 {
		encoded[0] = prefix as u8;
		1
	} else {
		encoded[0] = 0x40 | ((prefix & 0xfc) >> 2) as u8;
		encoded[1] = ((prefix >> 8) | ((prefix & 3) << 6)) as u8;
		2
	};
	let body_len = header_len + ACCOUNT_ID_LEN;
	encoded[header_len..body_len].copy_from_slice(account_id);
	let checksum = ss58_checksum(&encoded[..body_len]);
	encoded[body_len..body_len + CHECKSUM_LEN].copy_from_slice(&checksum);
	Ok(bs58::encode(&encoded[..body_len + CHECKSUM_LEN]).into_string())
}

/// Decode a canonical SS58 address with a 32-byte account ID. When supplied,
/// `expectedPrefix` must match the address's prefix.
#[wasm_bindgen(js_name = decodeSs58Address)]
pub fn decode_ss58_address(
	address: &str,
	expected_prefix: Option<f64>,
) -> Result<Vec<u8>, JsValue> {
	let expected_prefix = expected_prefix.map(ss58_prefix).transpose()?;
	if address.len() > MAX_ADDRESS_CHARS {
		return Err(JsValue::from_str("SS58 address has invalid length"));
	}
	let mut decoded = [0; MAX_ADDRESS_BYTES];
	let len = bs58::decode(address)
		.onto(&mut decoded[..])
		.map_err(|_| JsValue::from_str("invalid SS58 Base58 encoding"))?;
	let (prefix, header_len) = match (decoded[0], len) {
		(first @ 0..=63, 35) => (u16::from(first), 1),
		(first @ 64..=127, 36) => {
			let second = u16::from(decoded[1]);
			let prefix = (u16::from(first & 0x3f) << 2) | (second >> 6) | ((second & 0x3f) << 8);
			if prefix < 64 {
				return Err(JsValue::from_str("noncanonical SS58 prefix encoding"));
			}
			(prefix, 2)
		},
		_ => return Err(JsValue::from_str("invalid SS58 account address format")),
	};
	if matches!(prefix, 46 | 47) {
		return Err(JsValue::from_str("reserved SS58 prefix"));
	}
	let body_len = header_len + ACCOUNT_ID_LEN;
	if decoded[body_len..len] != ss58_checksum(&decoded[..body_len]) {
		return Err(JsValue::from_str("invalid SS58 checksum"));
	}
	if expected_prefix.is_some_and(|expected| expected != prefix) {
		return Err(JsValue::from_str("SS58 prefix does not match"));
	}
	Ok(decoded[header_len..body_len].to_vec())
}

fn ss58_prefix(prefix: f64) -> Result<u16, JsValue> {
	if !(0.0..=16383.0).contains(&prefix) || prefix.fract() != 0.0 {
		return Err(JsValue::from_str("SS58 prefix must be an integer from 0 to 16383"));
	}
	let prefix = prefix as u16;
	if matches!(prefix, 46 | 47) {
		return Err(JsValue::from_str("reserved SS58 prefix"));
	}
	Ok(prefix)
}

fn ss58_checksum(body: &[u8]) -> [u8; CHECKSUM_LEN] {
	let hash = blake2b_simd::State::new().update(b"SS58PRE").update(body).finalize();
	let bytes = hash.as_bytes();
	[bytes[0], bytes[1]]
}
