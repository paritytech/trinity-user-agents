//! How a product is shown to the user.

use parity_scale_codec::{Decode, Encode};

use super::ImageReference;

/// How a product is shown: the name and icon its root manifest gives it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ProductBrand {
	/// The product's name, never blank.
	pub display_name: String,
	/// Its icon, for `load_image`. `None` when the manifest's icon has a CID
	/// that does not parse or a format other than `png` or `jpeg`, which
	/// costs the product its icon and nothing else.
	pub icon: Option<ImageReference>,
}
