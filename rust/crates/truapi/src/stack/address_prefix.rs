//! A chain's address prefix, as its runtime declares it.

use serde::{Deserialize, Deserializer, Serialize};

use crate::ss58;

/// The address prefix a chain's runtime declares in `System::SS58Prefix`.
///
/// It is at most [`ss58::MAX_PREFIX`], whether it was read from the runtime or
/// parsed from the facts a build ships.
#[derive(Clone, Copy, PartialEq, Serialize)]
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

impl<'de> Deserialize<'de> for AddressPrefix {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		use serde::de::Error;

		let prefix = u16::deserialize(deserializer)?;
		Self::try_new(prefix)
			.ok_or_else(|| D::Error::custom("the prefix is beyond what SS58 holds"))
	}
}
