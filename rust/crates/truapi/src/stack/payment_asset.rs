//! The asset a stack pays in, as a host's own features keep it in their
//! chain config.

use std::collections::BTreeMap;

use trinity_stack::Descriptor;

use super::host_chain::HostChain;

/// The `role` of the asset a stack pays in.
const PAYMENT_ROLE: &str = "payment";

/// The asset a stack pays in, as a host's own features keep it.
///
/// The descriptor names the asset on the chain that issues it, such as
/// Asset Hub's `Assets` pallet. A host pays in the asset's copy on the chain
/// that runs Coinage, such as People, which keys that copy by the asset's
/// location.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct PaymentAsset {
	/// The copy a host's own features pay in, on the chain that runs Coinage.
	pub paid: KeptAsset,
	/// The asset on the chain that issues it.
	pub issued: KeptAsset,
	/// The pallet that issues it, such as `Assets`.
	pub pallet: String,
	/// Its id in that pallet.
	pub id: u32,
	/// The para id of the chain that issues it, which the asset's location
	/// names.
	pub issuer_para_id: u32,
}

/// Where a host keeps an asset in its chain config.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct KeptAsset {
	/// The chain's id, as [`HostChain::chain_id`] gives it.
	pub chain_id: String,
	/// The `assetId` of the asset among the assets of that chain's entry, as
	/// the build config's `paymentAssetIds` gives it.
	pub asset_id: u32,
}

impl PaymentAsset {
	/// The payment asset of `descriptor`, whose chains a host keeps as
	/// `chains`, paid in on the chain with role `coinage_chain`, and kept
	/// under the ids `asset_ids` gives by chain role.
	///
	/// `None` when the descriptor names no payment asset, when Coinage runs on
	/// the chain that issues it, when `chains` or `asset_ids` lacks either
	/// chain, or when the chain that issues it names no para id.
	pub fn of_stack(
		descriptor: &Descriptor,
		chains: &[HostChain],
		coinage_chain: &str,
		asset_ids: &BTreeMap<String, u32>,
	) -> Option<Self> {
		let asset = descriptor.assets.iter().flatten().find(|asset| asset.role == PAYMENT_ROLE)?;
		if asset.chain == coinage_chain {
			return None;
		}
		let kept = |role: &str| {
			let chain = chains.iter().find(|chain| chain.role == role)?;
			Some(KeptAsset { chain_id: chain.chain_id.clone(), asset_id: *asset_ids.get(role)? })
		};
		Some(Self {
			paid: kept(coinage_chain)?,
			issued: kept(&asset.chain)?,
			pallet: asset.pallet.clone(),
			id: asset.id,
			issuer_para_id: descriptor.chain(&asset.chain)?.para_id?,
		})
	}
}

#[cfg(test)]
mod tests;
