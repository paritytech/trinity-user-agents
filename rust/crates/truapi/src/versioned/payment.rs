//! Versioned wrappers for [`Payment`](crate::api::Payment) methods.
//!
//! v0.2 of `top_up` starts a top-up under a caller-chosen id and returns once
//! the host accepted it; its progress is followed with
//! `top_up_status_subscribe`. A v0.1 top-up still blocks until the claim ends
//! and reports a shortfall as an error, so the two are served apart rather
//! than upgraded into one another.

use crate::{
	v01, v02,
	versioned::{FromLatest, IntoLatest},
};

truapi_macros::versioned_type! {
	pub enum HostPaymentBalanceSubscribeRequest { V1 => v01::HostPaymentBalanceSubscribeRequest }
	pub enum HostPaymentBalanceSubscribeItem { V1 => v01::HostPaymentBalanceSubscribeItem }
	pub enum HostPaymentBalanceSubscribeError { V1 => v01::HostPaymentBalanceSubscribeError }
	pub enum HostPaymentTopUpRequest {
		V1 => v01::HostPaymentTopUpRequest,
		V2 => v02::HostPaymentTopUpRequest,
	}
	pub enum HostPaymentTopUpResponse { V1, V2 }
	pub enum HostPaymentTopUpError {
		V1 => v01::HostPaymentTopUpError,
		V2 => v02::HostPaymentTopUpError,
	}
	pub enum HostPaymentTopUpStatusSubscribeRequest { V1 => v01::HostPaymentTopUpStatusSubscribeRequest }
	pub enum HostPaymentTopUpStatusSubscribeItem { V1 => v01::HostPaymentTopUpStatusSubscribeItem }
	pub enum HostPaymentTopUpStatusSubscribeError { V1 => v01::HostPaymentTopUpStatusSubscribeError }
	pub enum HostPaymentRequest { V1 => v01::HostPaymentRequest }
	pub enum HostPaymentResponse { V1 => v01::HostPaymentResponse }
	pub enum HostPaymentError { V1 => v01::HostPaymentError }
	pub enum HostPaymentStatusSubscribeRequest { V1 => v01::HostPaymentStatusSubscribeRequest }
	pub enum HostPaymentStatusSubscribeItem { V1 => v01::HostPaymentStatusSubscribeItem }
	pub enum HostPaymentStatusSubscribeError { V1 => v01::HostPaymentStatusSubscribeError }
}

impl IntoLatest for HostPaymentTopUpResponse {
	fn into_latest(self) -> Self::Latest {}
}

impl FromLatest for HostPaymentTopUpResponse {
	fn from_latest((): Self::Latest, target: u8) -> Self {
		if target >= 2 { Self::V2 } else { Self::V1 }
	}
}

impl IntoLatest for HostPaymentTopUpError {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(v01::HostPaymentTopUpError::InvalidSource) => {
				v02::HostPaymentTopUpError::InvalidSource
			},
			Self::V1(v01::HostPaymentTopUpError::Unknown { reason }) => {
				v02::HostPaymentTopUpError::Unknown { reason }
			},
			Self::V1(
				error @ (v01::HostPaymentTopUpError::InsufficientFunds |
				v01::HostPaymentTopUpError::PartialPayment { .. }),
			) => v02::HostPaymentTopUpError::Unknown { reason: alloc::format!("{error:?}") },
			Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostPaymentTopUpError {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 {
			return Self::V2(latest);
		}
		Self::V1(match latest {
			v02::HostPaymentTopUpError::InvalidSource => v01::HostPaymentTopUpError::InvalidSource,
			other => v01::HostPaymentTopUpError::Unknown {
				reason: alloc::string::ToString::to_string(&other),
			},
		})
	}
}
