//! The asset a stack pays in, as a host's own features keep it.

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
	/// The id of the chain that runs Coinage, which holds the copy a host pays
	/// in, as [`HostChain::chain_id`] gives it.
	pub chain_id: String,
	/// The id a host keeps that copy under among the chain's assets, as the
	/// build config's `paymentAssetIds` gives it.
	pub asset_id: u32,
	/// The id of the chain that issues the asset, as [`HostChain::chain_id`]
	/// gives it.
	pub issuer_chain_id: String,
	/// The para id of the chain that issues it, which the asset's location
	/// names.
	pub issuer_para_id: u32,
	/// The pallet that issues it, such as `Assets`.
	pub pallet: String,
	/// Its id in that pallet.
	pub id: u32,
}

impl PaymentAsset {
	/// The payment asset of `descriptor`, whose chains a host keeps as
	/// `chains`, paid in on the chain with role `coinage_chain`, and kept
	/// under the id `asset_ids` gives for that role.
	///
	/// `None` when the descriptor names no payment asset, when Coinage runs on
	/// the chain that issues it, when `chains` lacks either chain, when
	/// `asset_ids` lacks `coinage_chain`, or when the chain that issues it
	/// names no para id.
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
		let chain_id = |role: &str| {
			let chain = chains.iter().find(|chain| chain.role == role)?;
			Some(chain.chain_id.clone())
		};
		Some(Self {
			chain_id: chain_id(coinage_chain)?,
			asset_id: *asset_ids.get(coinage_chain)?,
			issuer_chain_id: chain_id(&asset.chain)?,
			issuer_para_id: descriptor.chain(&asset.chain)?.para_id?,
			pallet: asset.pallet.clone(),
			id: asset.id,
		})
	}
}

#[cfg(test)]
mod tests;
