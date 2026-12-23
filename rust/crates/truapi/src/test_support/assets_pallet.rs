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
