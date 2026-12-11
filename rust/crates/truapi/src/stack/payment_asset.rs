//! The asset a stack pays in, as a host's own features keep it in their
//! chain config.

use core::fmt;

use parity_scale_codec::{Decode, Encode};
use serde_json::{Map, Value, json};
use trinity_stack::{Descriptor, known_stack};

use super::host_chain::HostChain;

/// The `role` of the asset a stack pays in.
const PAYMENT_ROLE: &str = "payment";

/// The pallet that holds the payment asset on the chain that runs Coinage,
/// keyed by the asset's location.
pub const PAID_ASSETS_PALLET: &str = "Assets";

/// The id Parity's apps keep the payment asset under in the entry of the
/// chain that issues it.
const ISSUED_ASSET_ID: u32 = 3;

/// The id Parity's apps keep the payment asset under in the entry of the
/// chain that runs Coinage, on every stack but previewnet.
const PAID_ASSET_ID: u32 = 1;

/// The id the apps keep the payment asset under in previewnet's People
/// entry.
const PREVIEWNET_PAID_ASSET_ID: u32 = 65;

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
	/// The `assetId` of the asset among the assets of that chain's entry.
	/// Parity's apps keep the payment asset under 3 on the chain that issues
	/// it, and under 1 on the chain that runs Coinage, or 65 on previewnet.
	pub asset_id: u32,
}

/// What the chains say of a stack's payment asset that its descriptor does
/// not.
#[derive(PartialEq)]
#[cfg_attr(test, derive(Clone, Debug))]
pub struct PaymentAssetFacts {
	/// The index of the issuing pallet in the runtime of the chain that issues
	/// the asset, which the asset's location names.
	pub pallet_index: u8,
	/// The asset's symbol, from its metadata on the chain that issues it.
	pub symbol: String,
	/// The number of decimals of its amounts, from the same metadata.
	pub decimals: u8,
	/// Whether the chain that issues it counts it as sufficient, so an
	/// account holding only this asset exists.
	pub sufficient_where_issued: bool,
	/// Whether the chain that runs Coinage counts its copy as sufficient.
	pub sufficient_where_paid: bool,
}

impl PaymentAsset {
	/// The payment asset of `descriptor`, the stack `stack_id`, whose chains a
	/// host keeps as `chains`, paid in on the chain with role `coinage_chain`.
	///
	/// `None` when the descriptor names no payment asset, when Coinage runs on
	/// the chain that issues it, when either chain is missing from `chains`,
	/// or when the chain that issues it names no para id.
	pub fn of_stack(
		stack_id: &str,
		descriptor: &Descriptor,
		chains: &[HostChain],
		coinage_chain: &str,
	) -> Option<Self> {
		let asset = descriptor.assets.iter().flatten().find(|asset| asset.role == PAYMENT_ROLE)?;
		if asset.chain == coinage_chain {
			return None;
		}
		let chain_id = |role: &str| {
			let chain = chains.iter().find(|chain| chain.role == role)?;
			Some(chain.chain_id.clone())
		};
		let previewnet = known_stack("previewnet").expect("previewnet is a known stack");
		let paid_asset_id = if previewnet.stack_id() == stack_id {
			PREVIEWNET_PAID_ASSET_ID
		} else {
			PAID_ASSET_ID
		};
		Some(Self {
			paid: KeptAsset { chain_id: chain_id(coinage_chain)?, asset_id: paid_asset_id },
			issued: KeptAsset { chain_id: chain_id(&asset.chain)?, asset_id: ISSUED_ASSET_ID },
			pallet: asset.pallet.clone(),
			id: asset.id,
			issuer_para_id: descriptor.chain(&asset.chain)?.para_id?,
		})
	}

	/// The asset's location, as the chain that runs Coinage keys its copy:
	/// the issuing chain as a sibling parachain, its pallet at
	/// `pallet_index`, and the asset's id in it.
	pub fn location(&self, pallet_index: u8) -> AssetLocation {
		AssetLocation {
			parents: 1,
			interior: Junctions::X3([
				Junction::Parachain(self.issuer_para_id),
				Junction::PalletInstance(pallet_index),
				Junction::GeneralIndex(self.id.into()),
			]),
		}
	}

	/// Writes what `facts` say of the asset into `config`, the entries of a
	/// chain config in the apps' `chains_v2` format.
	///
	/// Each of the two chains' entries gets the asset under its kept id, with
	/// its symbol, decimals and the `typeExtras` that name it: the asset's id
	/// on the chain that issues it, and its location on the chain that runs
	/// Coinage. Everything else an asset carries, such as its name and icon,
	/// stays. An entry that lists no asset under the kept id gets one. A
	/// chain without an entry in `config` gets nothing.
	pub fn write_into(&self, config: &mut [Map<String, Value>], facts: &PaymentAssetFacts) {
		let paid: [(&str, Value); 3] = [
			("assetId", self.location(facts.pallet_index).to_string().into()),
			("palletName", PAID_ASSETS_PALLET.into()),
			("isSufficient", facts.sufficient_where_paid.into()),
		];
		let issued: [(&str, Value); 3] = [
			("assetId", self.id.to_string().into()),
			("palletName", self.pallet.clone().into()),
			("isSufficient", facts.sufficient_where_issued.into()),
		];
		for (kept, type_extras) in [(&self.paid, paid), (&self.issued, issued)] {
			let entry = config.iter_mut().find(|entry| {
				entry.get("chainId").and_then(Value::as_str) == Some(kept.chain_id.as_str())
			});
			if let Some(entry) = entry {
				write_asset(entry, kept.asset_id, facts, type_extras);
			}
		}
	}
}

/// Writes the asset `asset_id` into `entry`, a chain's entry, with the
/// symbol and decimals of `facts` and `type_extras`.
fn write_asset(
	entry: &mut Map<String, Value>,
	asset_id: u32,
	facts: &PaymentAssetFacts,
	type_extras: [(&str, Value); 3],
) {
	let assets = entry.entry("assets").or_insert_with(|| json!([]));
	if !assets.is_array() {
		*assets = json!([]);
	}
	let assets = assets.as_array_mut().expect("the assets were made a list above");
	let kept =
		|asset: &Value| asset.get("assetId").and_then(Value::as_u64) == Some(asset_id.into());
	let asset = match assets.iter().position(kept) {
		Some(index) => &mut assets[index],
		None => {
			assets.push(json!({ "assetId": asset_id }));
			assets.last_mut().expect("an asset was pushed above")
		},
	};
	let asset = asset
		.as_object_mut()
		.expect("only an object carries an assetId, and the pushed asset is one");
	asset.insert("symbol".to_owned(), facts.symbol.clone().into());
	asset.insert("precision".to_owned(), facts.decimals.into());
	asset.insert("type".to_owned(), "statemine".into());
	let extras = asset.entry("typeExtras").or_insert_with(|| json!({}));
	if !extras.is_object() {
		*extras = json!({});
	}
	let extras = extras.as_object_mut().expect("the type extras were made an object above");
	for (key, value) in type_extras {
		extras.insert(key.to_owned(), value);
	}
}

/// An XCM `Location` of the one shape a payment asset's copy is keyed by,
/// SCALE-encoded as XCM encodes it. It displays as `0x`-prefixed hex of that
/// encoding, as chain configs write it.
#[derive(Clone, Debug, Encode, Decode)]
pub struct AssetLocation {
	parents: u8,
	interior: Junctions,
}

impl fmt::Display for AssetLocation {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(formatter, "0x{}", hex::encode(self.encode()))
	}
}

/// The `Junctions` of an [`AssetLocation`], under XCM's variant index.
#[derive(Clone, Debug, Encode, Decode)]
enum Junctions {
	#[codec(index = 3)]
	X3([Junction; 3]),
}

/// The XCM `Junction`s an [`AssetLocation`] uses, under XCM's variant
/// indices.
#[derive(Clone, Debug, Encode, Decode)]
enum Junction {
	#[codec(index = 0)]
	Parachain(#[codec(compact)] u32),
	#[codec(index = 4)]
	PalletInstance(u8),
	#[codec(index = 5)]
	GeneralIndex(#[codec(compact)] u128),
}

#[cfg(test)]
mod tests;
