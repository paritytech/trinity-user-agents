//! A chain's address prefix, as its runtime declares it.

use parity_scale_codec::{Decode, Encode, Input};
use serde::{Deserialize, Deserializer, Serialize};

use super::chain_property::ChainProperty;
use crate::ss58;

/// The address prefix a chain's runtime declares in `System::SS58Prefix`.
///
/// It is at most [`ss58::MAX_PREFIX`], whether it was read from the runtime,
/// decoded from the core database or parsed from the facts a build ships.
#[derive(Clone, Copy, Encode, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct AddressPrefix(u16);

impl AddressPrefix {
	/// `prefix`, `None` when it is beyond [`ss58::MAX_PREFIX`].
	pub fn try_new(prefix: u16) -> Option<Self> {
		(prefix <= ss58::MAX_PREFIX).then_some(Self(prefix))
	}
}

impl From<AddressPrefix> for u16 {
	fn from(AddressPrefix(prefix): AddressPrefix) -> Self {
		prefix
	}
}

impl Decode for AddressPrefix {
	fn decode<I: Input>(input: &mut I) -> Result<Self, parity_scale_codec::Error> {
		let prefix = u16::decode(input)?;
		Self::try_new(prefix).ok_or_else(|| "the prefix is beyond what SS58 holds".into())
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

impl ChainProperty for AddressPrefix {
	const NAME: &'static str = "address_prefix";
}

#[cfg(test)]
mod tests;
