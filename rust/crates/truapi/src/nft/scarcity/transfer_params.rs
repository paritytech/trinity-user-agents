//! [`TransferParams`]: what the NFT transfer policy stores with each
//! transfer, and the types it is made of.

use parity_scale_codec::{Decode, DecodeAll, Encode};

use super::chain::ScarcityNft;
use crate::{
	durable::PolicyParams,
	nft::{
		ItemKey, ItemSlot,
		revoke_hint::{HintValue, RevokeDetectionHint},
	},
};

/// The tag of a [`RevokeDetectionHint`] whose value is an [`InstanceRevision`].
const SCARCITY_HINT_TAG: [u8; 8] = *b"scarcity";

/// Who signs a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum TransferSigner {
	/// A key the host derives, at this slot.
	Derived(ItemSlot),
	/// A key whose secret is in the imported secret store.
	Imported,
}

/// What the policy stores with each transfer: the key it spends and where
/// that key sits, the key it goes to, the instance it moves, and when it
/// stops waiting. Everything a build needs, so it reads no table.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TransferParams {
	/// The key the NFT leaves, which signs the transfer.
	pub source: ItemKey,
	/// How the secret of `source` is found.
	pub signer: TransferSigner,
	/// The key it goes to.
	pub destination: ItemKey,
	/// The instance `source` last held and its revision there. A handoff
	/// records what the key held then, and each attempt replaces it with what
	/// the attempt was built at. `None` when nothing recorded it before the first
	/// build, and the first build then moves whatever instance `source` holds.
	pub source_revision: Option<InstanceRevision>,
	/// Unix time, in seconds of the host's clock, after which a transfer that
	/// still waits is given up. Fixed at registration, so a restart never
	/// extends it.
	pub give_up_after: u64,
	/// How the NFT moves, decided at registration.
	pub mode: TransferMode,
}

/// How a transfer moves its NFT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum TransferMode {
	/// `Scarcity::transfer` under `AsScarcity`: no fee and nonce 0, valid while
	/// the NFT has a fee-less move left.
	FeeLess,
	/// `Scarcity::transfer_by_holder`, an ordinary signed transaction from the
	/// item key, with its account nonce, whose fee the key pays.
	Paid,
}

/// An instance at one revision. Every move of the instance raises its
/// revision, so an instance found past this revision has moved since.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct InstanceRevision {
	/// The instance.
	pub instance: u64,
	/// The instance's `state_nonce`. A fee-less attempt signs it, and the
	/// oracle reads it to decide whether the attempt landed or can still land.
	pub state_nonce: u64,
}

impl InstanceRevision {
	/// Whether `now`, where the instance stands, is past this revision, so
	/// the instance has moved since.
	pub fn is_passed_by(&self, now: Option<ScarcityNft>) -> bool {
		now.is_some_and(|nft| nft.state_nonce > self.state_nonce)
	}
}

/// The revision a Scarcity hint carries. Fails for a hint in another format
/// or a value that does not decode.
impl TryFrom<&RevokeDetectionHint> for InstanceRevision {
	type Error = parity_scale_codec::Error;

	fn try_from(hint: &RevokeDetectionHint) -> Result<Self, Self::Error> {
		if hint.tag != SCARCITY_HINT_TAG {
			return Err("the hint is not in the Scarcity format".into());
		}
		Self::decode_all(&mut hint.value.as_bytes())
	}
}

impl From<InstanceRevision> for RevokeDetectionHint {
	fn from(revision: InstanceRevision) -> Self {
		let value = HintValue::try_new(revision.encode()).expect("an encoded revision is 16 bytes");
		Self { tag: SCARCITY_HINT_TAG, value }
	}
}

impl From<TransferParams> for PolicyParams {
	fn from(params: TransferParams) -> Self {
		PolicyParams(params.encode())
	}
}

impl TryFrom<&PolicyParams> for TransferParams {
	type Error = parity_scale_codec::Error;

	fn try_from(params: &PolicyParams) -> Result<Self, Self::Error> {
		Self::decode(&mut &params.0[..])
	}
}

#[cfg(test)]
mod tests;
