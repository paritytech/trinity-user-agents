//! SS58, the address format of Substrate chains.

use parity_scale_codec::Decode;
use subxt::Metadata;

/// The largest prefix the SS58 format holds: it has 14 bits for one.
pub const MAX_PREFIX: u16 = (1 << 14) - 1;

/// The address prefix a chain's runtime declares in `System::SS58Prefix`.
///
/// `None` when the runtime declares none, or one that is not a `u16` up to
/// [`MAX_PREFIX`], which is logged.
pub fn declared_prefix(metadata: &Metadata) -> Option<u16> {
	let system = metadata.pallet_by_name("System");
	let constant = system.and_then(|system| system.constant_by_name("SS58Prefix"))?;
	let prefix = u16::decode(&mut constant.value())
		.inspect_err(|error| tracing::warn!(%error, "System::SS58Prefix is not a u16"))
		.ok()?;
	if prefix > MAX_PREFIX {
		tracing::warn!(prefix, "System::SS58Prefix is beyond the prefixes SS58 holds");
		return None;
	}
	Some(prefix)
}
