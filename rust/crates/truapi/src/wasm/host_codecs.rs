//! Stateless codecs for host adapters.

use crate::host_codecs as codecs;
use wasm_bindgen::prelude::*;

/// Convert an exact 32-byte Bulletin preimage key into its CIDv1 string.
/// The key is already a digest; this does not hash it again.
#[wasm_bindgen(js_name = bulletinCidFromPreimageKey)]
pub fn bulletin_cid_from_preimage_key(key: &[u8]) -> Result<String, JsValue> {
	codecs::bulletin_cid_from_preimage_key(key).map_err(codec_error)
}

/// Encode a 32-byte account ID under a specific SS58 prefix.
#[wasm_bindgen(js_name = encodeSs58Address)]
pub fn encode_ss58_address(account_id: &[u8], prefix: f64) -> Result<String, JsValue> {
	codecs::encode_ss58_address(account_id, js_prefix(prefix)?).map_err(codec_error)
}

/// Decode a canonical SS58 address with a 32-byte account ID. When supplied,
/// `expectedPrefix` must match the address's prefix.
#[wasm_bindgen(js_name = decodeSs58Address)]
pub fn decode_ss58_address(
	address: &str,
	expected_prefix: Option<f64>,
) -> Result<Vec<u8>, JsValue> {
	let expected_prefix = expected_prefix.map(js_prefix).transpose()?;
	codecs::decode_ss58_address(address, expected_prefix)
		.map(|account| account.to_vec())
		.map_err(codec_error)
}

fn js_prefix(prefix: f64) -> Result<u16, JsValue> {
	if !(0.0..=f64::from(codecs::MAX_PREFIX)).contains(&prefix) || prefix.fract() != 0.0 {
		return Err(codec_error(codecs::CodecError::PrefixRange));
	}
	Ok(prefix as u16)
}

fn codec_error(error: codecs::CodecError) -> JsValue {
	JsValue::from_str(&error.to_string())
}
