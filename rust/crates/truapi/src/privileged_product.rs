//! The products every host trusts as part of itself, and what a host uses
//! each for. [`PrivilegedProductEntry::all`] lists them on one network.

use alloc::{string::String, vec, vec::Vec};

use crate::{ProductId, ProductIdError};

/// A product every host trusts as part of itself, on whichever network it
/// runs.
///
/// Each is a dotNS label reserved for it on every network, so `peopl.dot` and
/// `peopl.paseo` are the same privileged product. A privileged product gets
/// every remote permission without a prompt; device permissions still need the
/// OS grant. A funding provider the host lists gets the remote permissions
/// alone, and nothing else a privileged product has.
///
/// Parses from its label, the whole dotNS name without a TLD.
#[derive(
	Debug, Clone, Copy, PartialEq, strum::EnumString, strum::IntoStaticStr, strum::VariantArray,
)]
pub enum PrivilegedProduct {
	/// Humanity: its ring-VRF domain holds the person keys and its account 0
	/// is the RFC-0028 identity account.
	#[strum(serialize = "peopl")]
	Personhood,
	/// Jollity, the game.
	#[strum(serialize = "dim2")]
	Game,
	/// Collectibles, the NFT product.
	#[strum(serialize = "stash")]
	Collectibles,
}

impl PrivilegedProduct {
	/// The dotNS label reserved for the product, without a TLD.
	pub fn label(self) -> &'static str {
		self.into()
	}

	/// The product's id on the network with `network_suffix`.
	///
	/// Fails when `network_suffix` is not a DNS label.
	pub fn product_id(self, network_suffix: &str) -> Result<ProductId, ProductIdError> {
		ProductId::from_name(self.label(), network_suffix)
	}

	/// What a host uses the product for, on every network.
	pub fn usages(self) -> Vec<PrivilegedProductUsage> {
		match self {
			Self::Personhood => vec![PrivilegedProductUsage::Pocket {
				card: PinnedCard { card_id: "humanity".into(), title: "Humanity".into() },
			}],
			Self::Game => vec![PrivilegedProductUsage::Chat {
				chat: PlacedChat { room_id: "jollity".into(), name: "Jollity".into() },
			}],
			Self::Collectibles => vec![PrivilegedProductUsage::Collectibles],
		}
	}
}

/// A privileged product on one network, with what a host uses it for.
///
/// Listing a product here grants it nothing: [`ProductId::privileged_product`]
/// decides privilege from the id.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Record))]
pub struct PrivilegedProductEntry {
	/// The product's id on the network.
	pub product_id: ProductId,
	/// What a host uses the product for.
	pub usages: Vec<PrivilegedProductUsage>,
}

impl PrivilegedProductEntry {
	/// Every privileged product on the network with `network_suffix`.
	///
	/// Fails when `network_suffix` is not a DNS label.
	pub fn all(network_suffix: &str) -> Result<Vec<Self>, ProductIdError> {
		use strum::VariantArray;

		PrivilegedProduct::VARIANTS
			.iter()
			.map(|product| {
				Ok(Self {
					product_id: product.product_id(network_suffix)?,
					usages: product.usages(),
				})
			})
			.collect()
	}
}

/// One thing a host uses a privileged product for.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Enum))]
pub enum PrivilegedProductUsage {
	/// Every host lists a chat with the product from the first run, with no
	/// add, install or discover step, and nobody can leave it.
	Chat {
		/// The chat the host places.
		chat: PlacedChat,
	},
	/// Every host pins a card of the product in the Pocket, removable by
	/// nobody.
	Pocket {
		/// The card the host pins.
		card: PinnedCard,
	},
	/// The product fills the host's Collectibles slot.
	Collectibles,
}

/// The chat a host places for a privileged product.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Record))]
pub struct PlacedChat {
	/// Room the product registers for the chat. No host can check it, so a
	/// product that registers another room gets that chat beside an empty one.
	pub room_id: String,
	/// Name shown until the product's manifest supplies its own.
	pub name: String,
}

/// The Pocket card a host pins for a privileged product.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Record))]
pub struct PinnedCard {
	/// Card label, unique within the product.
	pub card_id: String,
	/// Title the host shows for the card.
	pub title: String,
}

#[cfg(test)]
mod tests;
