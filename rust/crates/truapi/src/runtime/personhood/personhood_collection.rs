//! [`PersonhoodCollection`]: the personhood ring collections on the People
//! chain.

use parity_scale_codec::{Decode, Encode};
use subxt::ext::scale_encode::EncodeAsType;

use crate::runtime::membership::RingCollectionId;

/// A personhood ring collection in the People chain's `Members` pallet. It
/// encodes by variant name, which is how the runtime's `MembershipCollection`
/// and `PgasCollection` name it in extensions.
///
/// The core database stores its SCALE encoding, which is the variant's index,
/// so the order of the variants must not change.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, derive_more::Display, Encode, Decode, EncodeAsType,
)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub enum PersonhoodCollection {
	/// Full personhood, established by proof-of-personhood registration.
	People,
	/// Light personhood, backed by the wallet account.
	LitePeople,
}

/// Full-personhood collection identifier: ASCII, space-padded to 32 bytes.
const PEOPLE_IDENTIFIER: &[u8; 32] = b"pop:polkadot.network/people     ";
/// Light-personhood collection identifier: ASCII, exactly 32 bytes.
const LITE_PEOPLE_IDENTIFIER: &[u8; 32] = b"pop:polkadot.network/people-lite";

impl PersonhoodCollection {
	/// Every personhood collection, full personhood first, so a caller that
	/// stops at the first membership prefers the stronger one.
	pub const ALL: [Self; 2] = [Self::People, Self::LitePeople];

	/// The 32-byte collection identifier used as the first key in every
	/// `Members` storage map.
	pub fn identifier(self) -> &'static [u8; 32] {
		match self {
			Self::People => PEOPLE_IDENTIFIER,
			Self::LitePeople => LITE_PEOPLE_IDENTIFIER,
		}
	}

	/// The collection as the members pallet names it.
	pub fn ring_collection(self) -> RingCollectionId {
		RingCollectionId(*self.identifier())
	}
}

#[cfg(test)]
mod tests;
