use parity_scale_codec::DecodeAll;

use super::*;

/// The core database outlives a build. A row written by a build with other
/// limits, or changed on disk, must not put an address format into the chain
/// config that no runtime can declare, so decoding a stored prefix applies
/// the 14-bit limit a runtime's prefix gets.
#[test]
fn a_stored_prefix_beyond_ss58_does_not_decode() {
	let stored = |prefix: u16| AddressPrefix::decode_all(&mut prefix.encode().as_slice()).ok();

	assert_eq!(
		[stored(0), stored(ss58::MAX_PREFIX), stored(ss58::MAX_PREFIX + 1)],
		[AddressPrefix::try_new(0), AddressPrefix::try_new(ss58::MAX_PREFIX), None]
	);
}
