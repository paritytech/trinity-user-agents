//! Versioned wrappers for [`Preimage`](crate::api::Preimage) methods.

use crate::v01;

truapi_macros::versioned_type! {
	pub enum RemotePreimageLookupSubscribeRequest { V1 => v01::RemotePreimageLookupSubscribeRequest }
	pub enum RemotePreimageLookupSubscribeItem { V1 => v01::RemotePreimageLookupSubscribeItem }
	pub enum RemotePreimageLookupSubscribeError { V1 => v01::GenericError }
	pub enum RemotePreimageSubmitRequest { V1 => Vec<u8> }
	pub enum RemotePreimageSubmitResponse { V1 => Vec<u8> }
	pub enum PreimageSubmitError { V1 => v01::PreimageSubmitError }
	pub enum RemotePreimageSetAutoRenewRequest { V1 => v01::RemotePreimageSetAutoRenewRequest }
	pub enum RemotePreimageSetAutoRenewResponse { V1 }
	pub enum RemotePreimageSetAutoRenewError { V1 => v01::RemotePreimageSetAutoRenewError }
	pub enum RemotePreimageStatusRequest { V1 => v01::RemotePreimageStatusRequest }
	pub enum RemotePreimageStatusResponse { V1 => v01::RemotePreimageStatusResponse }
	pub enum RemotePreimageStatusError { V1 => v01::RemotePreimageStatusError }
	pub enum RemotePreimageListRequest { V1 }
	pub enum RemotePreimageListResponse { V1 => v01::RemotePreimageListResponse }
	pub enum RemotePreimageListError { V1 => v01::GenericError }
}
