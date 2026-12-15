//! [`RevokeDetectionHint`]: what a cheque tells its recipient so that a
//! deposit can tell a revoke that took the NFT from an NFT that has not
//! arrived yet.

use parity_scale_codec::{Decode, Encode, Error, Input};

/// The most bytes a [`HintValue`] holds.
const MAX_HINT_VALUE_LEN: usize = 64;

/// What the sender of a cheque tells the recipient about one item.
///
/// A deposit that finds the cheque key empty cannot tell by itself whether
/// the NFT has not reached the key yet or the sender's revoke already took
/// it. The hint says where the NFT stood at the cheque key, in the format
/// `tag` names. A host ignores a hint whose tag it does not know.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct RevokeDetectionHint {
	/// The NFT format `value` is encoded in.
	pub tag: [u8; 8],
	/// Where the NFT stood at the cheque key, in that format.
	pub value: HintValue,
}

/// The value of a [`RevokeDetectionHint`], at most 64 bytes.
///
/// Decoding refuses a longer value.
#[derive(Clone, Debug, PartialEq, Eq, Encode)]
pub struct HintValue(Vec<u8>);

impl HintValue {
	/// `bytes`, or `None` when they are longer than 64 bytes.
	pub fn try_new(bytes: Vec<u8>) -> Option<Self> {
		(bytes.len() <= MAX_HINT_VALUE_LEN).then_some(Self(bytes))
	}

	/// The bytes of the value.
	pub fn as_bytes(&self) -> &[u8] {
		&self.0
	}
}

impl Decode for HintValue {
	fn decode<I: Input>(input: &mut I) -> Result<Self, Error> {
		let bytes = Vec::<u8>::decode(input)?;
		Self::try_new(bytes).ok_or_else(|| "a hint value holds at most 64 bytes".into())
	}
}

#[cfg(test)]
mod tests;
