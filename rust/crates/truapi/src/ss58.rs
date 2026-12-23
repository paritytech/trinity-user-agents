//! SS58, the address format of Substrate chains.

use parity_scale_codec::Decode;
use serde::{Deserialize, Deserializer, Serialize};
use subxt::Metadata;

/// The largest prefix SS58 holds, in its 14 bits.
pub const MAX_PREFIX: u16 = (1 << 14) - 1;

/// The address prefix a chain's runtime declares in `System::SS58Prefix`.
///
/// It is at most [`MAX_PREFIX`], whether it was read from the runtime or
/// parsed from the facts a build ships.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct AddressPrefix(u16);

impl AddressPrefix {
	/// The prefix the runtime with `metadata` declares.
	///
	/// `None` when the runtime declares none. A value that is not a `u16` up to
	/// [`MAX_PREFIX`] is logged and counts as none.
	pub fn declared_by(metadata: &Metadata) -> Option<Self> {
		let system = metadata.pallet_by_name("System");
		let constant = system.and_then(|system| system.constant_by_name("SS58Prefix"))?;
		let value = u16::decode(&mut constant.value())
			.inspect_err(|error| tracing::warn!(%error, "System::SS58Prefix is not a u16"))
			.ok()?;
		let prefix = Self::try_new(value);
		if prefix.is_none() {
			tracing::warn!(value, "System::SS58Prefix is beyond the prefixes SS58 holds");
		}
		prefix
	}

	/// `prefix`, `None` when it is beyond [`MAX_PREFIX`].
	fn try_new(prefix: u16) -> Option<Self> {
		(prefix <= MAX_PREFIX).then_some(Self(prefix))
	}
}

impl From<AddressPrefix> for u16 {
	fn from(AddressPrefix(prefix): AddressPrefix) -> Self {
		prefix
	}
}

impl<'de> Deserialize<'de> for AddressPrefix {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		use serde::de::Error;

		let prefix = u16::deserialize(deserializer)?;
		Self::try_new(prefix)
			.ok_or_else(|| D::Error::custom("the prefix is beyond what SS58 holds"))
	}
}
