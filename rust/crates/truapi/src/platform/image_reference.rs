//! Images a host draws from Bulletin through the core's image loader.

use parity_scale_codec::{Decode, Encode};

use super::BulletinCid;

/// An image format the core passes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ImageFormat {
	/// PNG.
	#[codec(index = 0)]
	Png,
	/// JPEG.
	#[codec(index = 1)]
	Jpeg,
	/// WebP.
	#[codec(index = 2)]
	Webp,
	/// GIF.
	#[codec(index = 3)]
	Gif,
}

/// Where an image comes from.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ImageReference {
	/// A Bulletin blob.
	Bulletin {
		/// The blob's CID.
		cid: BulletinCid,
		/// The format the source declares, such as a manifest icon's. Bytes in another format
		/// are rejected.
		declared_format: Option<ImageFormat>,
	},
}
