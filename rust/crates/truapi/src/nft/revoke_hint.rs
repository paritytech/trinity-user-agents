//! [`RevokeDetectionHint`]: what a cheque tells its recipient so that a
//! deposit can tell a revoke that took the NFT from an NFT that has not
//! arrived yet.

use bounded_collections::{BoundedVec, ConstU32};
use parity_scale_codec::{Decode, Encode};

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
	/// Where the NFT stood at the cheque key, in that format. Decoding
	/// refuses a value longer than 64 bytes.
	pub value: BoundedVec<u8, ConstU32<64>>,
}

#[cfg(test)]
mod tests;
