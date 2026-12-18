//! Versioned wrappers for [`NftPurse`](crate::api::NftPurse) methods.
//!
//! v0.3 gives each failed item of an operation status the reason it failed.
//! A v0.1 or v0.2 product keeps getting the failed items' keys alone.

use crate::{
	v01, v03,
	versioned::{FromLatest, IntoLatest},
};

truapi_macros::versioned_type! {
	pub enum HostNftPurseCreatePurseRequest { V1 => v01::HostNftPurseCreatePurseRequest }
	pub enum HostNftPurseCreatePurseResponse { V1 => v01::HostNftPurseCreatePurseResponse }
	pub enum HostNftPurseCreatePurseError { V1 => v01::GenericError }
	pub enum HostNftPurseCreateItemsRequest { V1 => v01::HostNftPurseCreateItemsRequest }
	pub enum HostNftPurseCreateItemsResponse { V1 => v01::HostNftPurseCreateItemsResponse }
	pub enum HostNftPurseCreateItemsError { V1 => v01::NftPurseCreateItemsError }
	pub enum HostNftPurseQueryPurseRequest { V1 => v01::HostNftPurseQueryPurseRequest }
	pub enum HostNftPurseQueryPurseResponse { V1 => v01::HostNftPurseQueryPurseResponse }
	pub enum HostNftPurseQueryPurseError { V1 => v01::NftPurseQueryPurseError }
	pub enum HostNftPurseListPursesRequest { V1 => v01::HostNftPurseListPursesRequest }
	pub enum HostNftPurseListPursesResponse { V1 => v01::HostNftPurseListPursesResponse }
	pub enum HostNftPurseListPursesError { V1 => v01::NftPurseListPursesError }
	pub enum HostNftPurseRebalancePurseRequest { V1 => v01::HostNftPurseRebalancePurseRequest }
	pub enum HostNftPurseRebalancePurseResponse { V1 }
	pub enum HostNftPurseRebalancePurseError { V1 => v01::NftPurseRebalancePurseError }
	pub enum HostNftPurseCreateReceiveKeyRequest { V1 => v01::HostNftPurseCreateReceiveKeyRequest }
	pub enum HostNftPurseCreateReceiveKeyResponse { V1 => v01::HostNftPurseCreateReceiveKeyResponse }
	pub enum HostNftPurseCreateReceiveKeyError { V1 => v01::NftPurseCreateReceiveKeyError }
	pub enum HostNftPurseListenOneTimePaymentRequest { V1 => v01::HostNftPurseListenOneTimePaymentRequest }
	pub enum HostNftPurseListenOneTimePaymentItem { V1 => v01::HostNftPurseListenOneTimePaymentItem }
	pub enum HostNftPurseListenOneTimePaymentError { V1 => v01::NftPurseListenOneTimePaymentError }
	pub enum HostNftPurseCreateChequeRequest { V1 => v01::HostNftPurseCreateChequeRequest }
	pub enum HostNftPurseCreateChequeResponse { V1 => v01::HostNftPurseCreateChequeResponse }
	pub enum HostNftPurseCreateChequeError { V1 => v01::NftPurseCreateChequeError }
	pub enum HostNftPurseRevokeChequeRequest { V1 => v01::HostNftPurseRevokeChequeRequest }
	pub enum HostNftPurseRevokeChequeResponse { V1 }
	pub enum HostNftPurseRevokeChequeError { V1 => v01::NftPurseRevokeChequeError }
	pub enum HostNftPurseListChequesRequest { V1 => v01::HostNftPurseListChequesRequest }
	pub enum HostNftPurseListChequesResponse { V1 => v01::HostNftPurseListChequesResponse }
	pub enum HostNftPurseListChequesError { V1 => v01::NftPurseListChequesError }
	pub enum HostNftPurseDepositRequest { V1 => v01::HostNftPurseDepositRequest }
	pub enum HostNftPurseDepositResponse { V1 }
	pub enum HostNftPurseDepositError { V1 => v01::NftPurseDepositError }
	pub enum HostNftPurseRefundRequest { V1 => v01::HostNftPurseRefundRequest }
	pub enum HostNftPurseRefundResponse { V1 => v01::HostNftPurseRefundResponse }
	pub enum HostNftPurseRefundError { V1 => v01::NftPurseRefundError }
	pub enum HostNftPurseTransferItemRequest { V1 => v01::HostNftPurseTransferItemRequest }
	pub enum HostNftPurseTransferItemResponse { V1 }
	pub enum HostNftPurseTransferItemError { V1 => v01::NftPurseTransferItemError }
	pub enum HostNftPurseObserveOperationStatusRequest {
		V1 => v01::HostNftPurseObserveOperationStatusRequest,
		V2 => v01::HostNftPurseObserveOperationStatusRequest,
		V3 => v01::HostNftPurseObserveOperationStatusRequest,
	}
	pub enum HostNftPurseObserveOperationStatusItem {
		V1 => v01::NftPurseStatus,
		V2 => v01::NftPurseStatus,
		V3 => v03::NftPurseStatus,
	}
	pub enum HostNftPurseObserveOperationStatusError {
		V1 => v01::NftPurseObserveOperationStatusError,
		V2 => v01::NftPurseObserveOperationStatusError,
		V3 => v01::NftPurseObserveOperationStatusError,
	}
	pub enum HostNftPurseStaticReceiveKeyRequest { V1 => v01::HostNftPurseStaticReceiveKeyRequest }
	pub enum HostNftPurseStaticReceiveKeyResponse { V1 => v01::HostNftPurseStaticReceiveKeyResponse }
	pub enum HostNftPurseStaticReceiveKeyError { V1 => v01::NftPurseStaticReceiveKeyError }
	pub enum HostNftPurseListenPaymentInboxRequest { V1 => v01::HostNftPurseListenPaymentInboxRequest }
	pub enum HostNftPurseListenPaymentInboxItem { V1 => v01::HostNftPurseListenPaymentInboxItem }
	pub enum HostNftPurseListenPaymentInboxError { V1 => v01::NftPurseListenPaymentInboxError }
}

// The request and error keep their v0.1 shape. They still gain V2 and V3
// variants, because a method's version is uniform across its request, item
// and error.

impl IntoLatest for HostNftPurseObserveOperationStatusRequest {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(request) | Self::V2(request) | Self::V3(request) => request,
		}
	}
}

impl FromLatest for HostNftPurseObserveOperationStatusRequest {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		match target {
			3.. => Self::V3(latest),
			2 => Self::V2(latest),
			_ => Self::V1(latest),
		}
	}
}

impl IntoLatest for HostNftPurseObserveOperationStatusError {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(error) | Self::V2(error) | Self::V3(error) => error,
		}
	}
}

impl FromLatest for HostNftPurseObserveOperationStatusError {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		match target {
			3.. => Self::V3(latest),
			2 => Self::V2(latest),
			_ => Self::V1(latest),
		}
	}
}

impl IntoLatest for HostNftPurseObserveOperationStatusItem {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(status) | Self::V2(status) => status.into(),
			Self::V3(latest) => latest,
		}
	}
}

impl FromLatest for HostNftPurseObserveOperationStatusItem {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		match target {
			3.. => Self::V3(latest),
			2 => Self::V2(latest.into()),
			_ => Self::V1(latest.into()),
		}
	}
}

/// A status with each failed item's reason unknown.
impl From<v01::NftPurseStatus> for v03::NftPurseStatus {
	fn from(status: v01::NftPurseStatus) -> Self {
		let unknown_reason =
			|key| v03::NftPurseFailedItem { key, reason: v03::NftPurseFailureReason::Other };
		match status {
			v01::NftPurseStatus::InProgress => v03::NftPurseStatus::InProgress,
			v01::NftPurseStatus::Clearing { cleared } => v03::NftPurseStatus::Clearing { cleared },
			v01::NftPurseStatus::Cleared { cleared, reference } => {
				v03::NftPurseStatus::Cleared { cleared, reference }
			},
			v01::NftPurseStatus::Incomplete { cleared, failed, reference } => {
				let failed = failed.into_iter().map(unknown_reason).collect();
				v03::NftPurseStatus::Incomplete { cleared, failed, reference }
			},
		}
	}
}

/// A status with each failed item's key alone.
impl From<v03::NftPurseStatus> for v01::NftPurseStatus {
	fn from(status: v03::NftPurseStatus) -> Self {
		match status {
			v03::NftPurseStatus::InProgress => v01::NftPurseStatus::InProgress,
			v03::NftPurseStatus::Clearing { cleared } => v01::NftPurseStatus::Clearing { cleared },
			v03::NftPurseStatus::Cleared { cleared, reference } => {
				v01::NftPurseStatus::Cleared { cleared, reference }
			},
			v03::NftPurseStatus::Incomplete { cleared, failed, reference } => {
				let failed = failed.into_iter().map(|item| item.key).collect();
				v01::NftPurseStatus::Incomplete { cleared, failed, reference }
			},
		}
	}
}

#[cfg(test)]
mod tests;
