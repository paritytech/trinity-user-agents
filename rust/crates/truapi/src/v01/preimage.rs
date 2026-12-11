use parity_scale_codec::{Decode, Encode};

/// Preimage submission error.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum PreimageSubmitError {
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// Request to subscribe to preimage lookup results.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemotePreimageLookupSubscribeRequest {
	/// Hash of the preimage.
	pub key: Vec<u8>,
}

/// Item containing an optional preimage lookup result.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemotePreimageLookupSubscribeItem {
	/// Preimage data, if found.
	pub value: Option<Vec<u8>>,
}

/// Most keys one [`RemotePreimageSetAutoRenewRequest`] names, and most items
/// a product's renewal list has.
///
/// A pairing host sends a request to the Account Holder, and receives a
/// renewal list from it, as one statement each, in which an item takes 41
/// bytes. The limit keeps that statement near 10 KiB.
pub const RENEWAL_LIST_MAX_ITEMS: usize = 256;

/// Request to turn auto-renew on or off for data the product stored on Bulletin.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemotePreimageSetAutoRenewRequest {
	/// Hashes of the preimages, at most [`RENEWAL_LIST_MAX_ITEMS`].
	pub keys: Vec<Vec<u8>>,
	/// `true` adds the data to the product's renewal list, `false` removes it.
	pub enabled: bool,
}

/// Why [`crate::api::Preimage::set_auto_renew`] failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, derive_more::Display)]
pub enum RemotePreimageSetAutoRenewError {
	/// The product has no active Bulletin allowance target.
	NoTarget,
	/// The sizes on the renewal list, with this data, exceed the bytes of the
	/// active target.
	TargetExceeded,
	/// Bulletin stores no data under some keys of the request.
	#[display("NotFound")]
	NotFound {
		/// The keys Bulletin stores no data under.
		keys: Vec<Vec<u8>>,
	},
	/// The request names more than [`RENEWAL_LIST_MAX_ITEMS`] keys.
	TooManyKeys,
	/// The renewal list, with this data, would have more than
	/// [`RENEWAL_LIST_MAX_ITEMS`] items.
	ListFull,
	/// Catch-all.
	#[display("{reason}")]
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// Request for how long Bulletin stores the data under a key.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemotePreimageStatusRequest {
	/// Hash of the preimage.
	pub key: Vec<u8>,
}

/// What Bulletin stores under a key.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemotePreimageStatusResponse {
	/// Size of the data in bytes.
	pub size: u64,
	/// Bulletin block at which the data expires: the block of its last store
	/// or renewal plus the retention period.
	pub stored_until: u32,
	/// Whether the data has a prepaid renewal, which runs at `stored_until`.
	pub prepaid_renewal: bool,
}

/// Why [`crate::api::Preimage::status`] failed.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemotePreimageStatusError {
	/// Bulletin stores no data under the key.
	NotFound,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}

/// One entry of a product's renewal list.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct AutoRenewItem {
	/// Hash of the preimage.
	pub key: Vec<u8>,
	/// Size of the data in bytes, which each prepaid renewal takes from the
	/// allowance account's authorization.
	pub size: u64,
}

/// The data for which a product turned auto-renew on.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemotePreimageListResponse {
	/// The product's renewal list.
	pub items: Vec<AutoRenewItem>,
}
