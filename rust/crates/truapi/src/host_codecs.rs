use crate::host_internal::bulletin::BulletinCid;

const ACCOUNT_ID_LEN: usize = 32;
const CHECKSUM_LEN: usize = 2;
const MAX_ADDRESS_BYTES: usize = 2 + ACCOUNT_ID_LEN + CHECKSUM_LEN;
const MAX_ADDRESS_CHARS: usize = 50;

/// Largest prefix representable in an SS58 address.
pub const MAX_PREFIX: u16 = 16383;

/// Invalid input to a host codec.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
	#[error("Bulletin preimage key must be 32 bytes")]
	PreimageKeyLength,
	#[error("SS58 account ID must be 32 bytes")]
	AccountIdLength,
	#[error("SS58 prefix must be an integer from 0 to 16383")]
	PrefixRange,
	#[error("reserved SS58 prefix")]
	ReservedPrefix,
	#[error("SS58 address has invalid length")]
	AddressLength,
	#[error("invalid SS58 Base58 encoding")]
	Base58,
	#[error("noncanonical SS58 prefix encoding")]
	NoncanonicalPrefix,
	#[error("invalid SS58 account address format")]
	AddressFormat,
	#[error("invalid SS58 checksum")]
	Checksum,
	#[error("SS58 prefix does not match")]
	PrefixMismatch,
}

/// Interpret the exact preimage digest as a raw Bulletin CID without rehashing.
pub fn bulletin_cid_from_preimage_key(key: &[u8]) -> Result<String, CodecError> {
	let key = <[u8; 32]>::try_from(key).map_err(|_| CodecError::PreimageKeyLength)?;
	Ok(BulletinCid::from(key).to_string())
}

/// Encode a 32-byte account ID with the given SS58 prefix.
pub fn encode_ss58_address(account_id: &[u8], prefix: u16) -> Result<String, CodecError> {
	if account_id.len() != ACCOUNT_ID_LEN {
		return Err(CodecError::AccountIdLength);
	}
	validate_prefix(prefix)?;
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

/// Decode a canonical 32-byte SS58 account address, optionally checking its prefix.
pub fn decode_ss58_address(
	address: &str,
	expected_prefix: Option<u16>,
) -> Result<[u8; ACCOUNT_ID_LEN], CodecError> {
	if let Some(prefix) = expected_prefix {
		validate_prefix(prefix)?;
	}
	if address.len() > MAX_ADDRESS_CHARS {
		return Err(CodecError::AddressLength);
	}
	let mut decoded = [0; MAX_ADDRESS_BYTES];
	let len = bs58::decode(address).onto(&mut decoded[..]).map_err(|_| CodecError::Base58)?;
	let (prefix, header_len) = match (decoded[0], len) {
		(first @ 0..=63, 35) => (u16::from(first), 1),
		(first @ 64..=127, 36) => {
			let second = u16::from(decoded[1]);
			let prefix = (u16::from(first & 0x3f) << 2) | (second >> 6) | ((second & 0x3f) << 8);
			if prefix < 64 {
				return Err(CodecError::NoncanonicalPrefix);
			}
			(prefix, 2)
		},
		_ => return Err(CodecError::AddressFormat),
	};
	validate_prefix(prefix)?;
	let body_len = header_len + ACCOUNT_ID_LEN;
	if decoded[body_len..len] != ss58_checksum(&decoded[..body_len]) {
		return Err(CodecError::Checksum);
	}
	if expected_prefix.is_some_and(|expected| expected != prefix) {
		return Err(CodecError::PrefixMismatch);
	}
	Ok(*decoded[header_len..].first_chunk().expect("account ID fits"))
}

fn validate_prefix(prefix: u16) -> Result<(), CodecError> {
	match prefix {
		46 | 47 => Err(CodecError::ReservedPrefix),
		..=MAX_PREFIX => Ok(()),
		_ => Err(CodecError::PrefixRange),
	}
}

fn ss58_checksum(body: &[u8]) -> [u8; CHECKSUM_LEN] {
	let hash = blake2b_simd::State::new().update(b"SS58PRE").update(body).finalize();
	let bytes = hash.as_bytes();
	[bytes[0], bytes[1]]
}

#[cfg(test)]
mod tests {
	use super::*;

	const ADDRESS_42: &str = "5C4iA2und8WV6mbvTBYupm2eZwtxk3wCYUM2SFHXSyQuapGp";

	#[test]
	fn bulletin_cid_preserves_the_digest() {
		let digest = core::array::from_fn::<_, 32, _>(|index| index as u8);
		assert_eq!(
			bulletin_cid_from_preimage_key(&digest).as_deref(),
			Ok("bafk2bzaceaaacaqdaqcqmbyibefawdanbyhraeiscmkbkfqxdamrugy4dupb6"),
		);
		assert_eq!(
			bulletin_cid_from_preimage_key(&digest[..31]),
			Err(CodecError::PreimageKeyLength)
		);
	}

	#[test]
	fn ss58_encodes_and_decodes_known_accounts() {
		let account = core::array::from_fn::<_, 32, _>(|index| index as u8);
		for (prefix, address) in [
			(0, "11JNArUumxYJcSQpbuxuroRZtcSMVLcy5WbYGt14SRkztH"),
			(42, ADDRESS_42),
			(64, "cEVaD4SjwVPbTCTnwnZGMLCTVaxYkTj13nAkUZfR8d68hWBnP"),
			(16383, "yNVL54JLniBp2EhVnWGPByU9gdubjpZgMV9bivrTajT9yTyBh"),
		] {
			assert_eq!(encode_ss58_address(&account, prefix).as_deref(), Ok(address));
			assert_eq!(decode_ss58_address(address, Some(prefix)), Ok(account));
		}
	}

	#[test]
	fn ss58_rejects_corruption_and_prefix_aliases() {
		assert_eq!(decode_ss58_address(ADDRESS_42, Some(0)), Err(CodecError::PrefixMismatch));
		for (address, error) in [
			("0OIl", CodecError::Base58),
			("5C4iA2und8WV6mbvTBYupm2eZwtxk3wCYUM2SFHXSyQuapGq", CodecError::Checksum),
			("5bDMC15QAJ1Pj1Dn5K51LN6M9tU8xnTHJEZYtyrjJPnrhvXR", CodecError::ReservedPrefix),
			("Zp19T7aQGMkA5HpBnWvcufQ1BbmCjBgSCBpjcKHuCh8v9FLgR", CodecError::NoncanonicalPrefix),
		] {
			assert_eq!(decode_ss58_address(address, None), Err(error));
		}
	}
}
