//! A chain's address prefix, as its runtime declares it.

use parity_scale_codec::{Decode, Encode};

use super::chain_property::ChainProperty;

/// The address prefix a chain's runtime declares in `System::SS58Prefix`.
#[derive(Encode, Decode, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct AddressPrefix(pub u16);

impl ChainProperty for AddressPrefix {
	const NAME: &'static str = "address_prefix";
}
