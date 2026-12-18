//! Storage of the `Assets` pallet, keyed and encoded as the pallet does.

use parity_scale_codec::Encode;
use sp_crypto_hashing::{blake2_128, twox_128};

/// A key of `Assets.{entry}` under `Blake2_128Concat`, as the pallet hashes
/// its keys.
pub fn assets_key(entry: &str, key: &[u8]) -> Vec<u8> {
	[twox_128(b"Assets").as_slice(), &twox_128(entry.as_bytes()), &blake2_128(key), key].concat()
}

/// `AssetMetadata` as the pallet encodes it.
#[derive(Encode)]
pub struct AssetMetadata {
	pub deposit: u128,
	pub name: Vec<u8>,
	pub symbol: Vec<u8>,
	pub decimals: u8,
	pub is_frozen: bool,
}

/// Whether the pallet counts an asset as sufficient, so an account holding
/// only that asset exists.
pub enum Sufficiency {
	Sufficient,
	Insufficient,
}

/// `AssetDetails` as the pallet encodes it, with a live status.
pub fn asset_details(sufficiency: Sufficiency) -> Vec<u8> {
	let is_sufficient = matches!(sufficiency, Sufficiency::Sufficient);
	let account = [0x11_u8; 32];
	(account, account, account, account, 1_000_000_u128, 0_u128, 1_u128)
		.encode()
		.into_iter()
		.chain((is_sufficient, 3_u32, 2_u32, 0_u32, 0_u8).encode())
		.collect()
}
