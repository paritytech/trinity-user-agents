//! A chain's address prefix, as its runtime declares it.

use parity_scale_codec::{Decode, Encode, Input};
use serde_json::{Map, Value};

use super::chain_property::ChainProperty;
use crate::ss58;

/// The address prefix a chain's runtime declares in `System::SS58Prefix`.
///
/// It is at most [`ss58::MAX_PREFIX`], whether it was read from the runtime
/// or decoded from the core database.
#[derive(Encode, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct AddressPrefix(u16);

impl AddressPrefix {
	/// `prefix`, `None` when it is beyond [`ss58::MAX_PREFIX`].
	pub fn try_new(prefix: u16) -> Option<Self> {
		(prefix <= ss58::MAX_PREFIX).then_some(Self(prefix))
	}

	/// Writes the prefix as the `addressPrefix` of `entry`, a chain's entry in
	/// the apps' `chains_v2` format.
	pub fn write_into(&self, entry: &mut Map<String, Value>) {
		entry.insert("addressPrefix".to_owned(), self.0.into());
	}
}

impl Decode for AddressPrefix {
	fn decode<I: Input>(input: &mut I) -> Result<Self, parity_scale_codec::Error> {
		let prefix = u16::decode(input)?;
		Self::try_new(prefix).ok_or_else(|| "the prefix is beyond what SS58 holds".into())
	}
}

impl ChainProperty for AddressPrefix {
	const NAME: &'static str = "address_prefix";
}

#[cfg(test)]
mod tests;
