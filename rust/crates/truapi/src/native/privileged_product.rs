//! Deprecated privileged product lookups. `Stack::privileged_products` replaces them.

#![allow(deprecated)]

use crate::{
	PrivilegedProduct,
	platform::{ProductId, ProductIdError},
	pocket_cards::PinnedPocketCard,
};

/// The id of `product` on the network with `network_suffix`.
///
/// Fails when `network_suffix` is not a dotNS TLD.
#[deprecated(
	note = "read the product from `Stack::privileged_products` by its usage, name the personhood product with `Stack::personhood_product_id`, or tell the game product with `product_id_is_game`"
)]
#[uniffi::export]
pub fn privileged_product_id(
	product: PrivilegedProduct,
	network_suffix: String,
) -> Result<ProductId, ProductIdError> {
	product.product_id(&network_suffix)
}

/// The dotNS label reserved for `product` on every network, without a TLD.
#[deprecated(note = "read the product id from `Stack::privileged_products`")]
#[uniffi::export]
pub fn privileged_product_label(product: PrivilegedProduct) -> String {
	product.label().to_owned()
}

/// The cards every host pins in the Pocket on the network with
/// `network_suffix`. The runtime pins them itself; a host reads them to draw
/// a pinned card before the runtime lists it.
///
/// Fails when `network_suffix` is not a dotNS TLD.
#[deprecated(note = "read the `Pocket` usages of `Stack::privileged_products`")]
#[uniffi::export]
pub fn pinned_pocket_cards(network_suffix: String) -> Result<Vec<PinnedPocketCard>, ProductIdError> {
	PinnedPocketCard::privileged(&network_suffix)
}
