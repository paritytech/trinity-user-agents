//! Versioned wrappers for [`Signing`](crate::api::Signing) methods.
//!
//! v0.2 adds `ChainUnavailable` to `create_transaction`'s error. A v0.1
//! caller gets `Unknown` with the same reason. The legacy-account method stays
//! on v0.1, so a product that calls only it still reaches hosts without v0.2.
//! It reports `ChainUnavailable` as `Unknown`.
//!
//! v0.3 removes `contacts` from `create_transaction`'s request.

use alloc::{string::String, vec::Vec};

use crate::{
	v01, v02, v03,
	versioned::{FromLatest, IntoLatest},
};

truapi_macros::versioned_type! {
	pub enum HostSignPayloadRequest { V1 => v01::HostSignPayloadRequest }
	pub enum HostSignPayloadResponse { V1 => v01::HostSignPayloadResponse }
	pub enum HostSignPayloadError { V1 => v01::HostSignPayloadError }
	pub enum HostSignRawRequest { V1 => v01::HostSignRawRequest }
	pub enum HostSignRawResponse { V1 => v01::HostSignPayloadResponse }
	pub enum HostSignRawError { V1 => v01::HostSignPayloadError }
	pub enum HostSignRawWithLegacyAccountRequest { V1 => v01::HostSignRawWithLegacyAccountRequest }
	pub enum HostSignRawWithLegacyAccountResponse { V1 => v01::HostSignPayloadResponse }
	pub enum HostSignRawWithLegacyAccountError { V1 => v01::HostSignPayloadError }
	pub enum HostSignPayloadWithLegacyAccountRequest { V1 => v01::HostSignPayloadWithLegacyAccountRequest }
	pub enum HostSignPayloadWithLegacyAccountResponse { V1 => v01::HostSignPayloadResponse }
	pub enum HostSignPayloadWithLegacyAccountError { V1 => v01::HostSignPayloadError }
	pub enum ProductAccountTxPayload {
		V1 => v01::ProductAccountTxPayload,
		V2 => v01::ProductAccountTxPayload,
		V3 => v03::ProductAccountTxPayload,
	}
	pub enum HostCreateTransactionResponse {
		V1 => v01::HostCreateTransactionResponse,
		V2 => v01::HostCreateTransactionResponse,
		V3 => v01::HostCreateTransactionResponse,
	}
	pub enum HostCreateTransactionError {
		V1 => v01::HostCreateTransactionError,
		V2 => v02::HostCreateTransactionError,
		V3 => v02::HostCreateTransactionError,
	}
	pub enum LegacyAccountTxPayload { V1 => v01::LegacyAccountTxPayload }
	pub enum HostCreateTransactionWithLegacyAccountResponse { V1 => v01::HostCreateTransactionWithLegacyAccountResponse }
	pub enum HostCreateTransactionWithLegacyAccountError { V1 => v01::HostCreateTransactionError }
	pub enum HostCreateAndSubmitTransactionRequest { V1 => v01::HostCreateAndSubmitTransactionRequest }
	pub enum HostCreateAndSubmitTransactionResponse { V1 }
	pub enum HostCreateAndSubmitTransactionError { V1 => v01::HostCreateAndSubmitTransactionError }
	pub enum HostSubmitTransactionRequest { V1 => v01::HostSubmitTransactionRequest }
	pub enum HostSubmitTransactionResponse { V1 }
	pub enum HostSubmitTransactionError { V1 => v01::HostSubmitTransactionError }
	pub enum HostDurableGroupRequest { V1 => v01::HostDurableGroupRequest }
	pub enum HostDurableGroupResponse { V1 => v01::DurableGroup }
	pub enum HostDurableGroupItem { V1 => v01::DurableGroup }
	pub enum HostDurableGroupError { V1 => v01::HostDurableGroupError }
	pub enum HostListDurableGroupsRequest { V1 => v01::HostListDurableGroupsRequest }
	pub enum HostListDurableGroupsResponse { V1 => Vec<String> }
	pub enum HostDurableListError { V1 => v01::HostDurableListError }
}

impl ProductAccountTxPayload {
	/// Whether the caller filled the deprecated `contacts` field, which the host
	/// ignores.
	pub fn declares_contacts(&self) -> bool {
		match self {
			Self::V1(payload) | Self::V2(payload) => !payload.contacts.is_empty(),
			Self::V3(_) => false,
		}
	}
}

// The response and error keep their v0.2 shape. They still gain a V3 variant,
// because a method's version is uniform across its request, response and
// error.

impl IntoLatest for ProductAccountTxPayload {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(payload) | Self::V2(payload) => v03::ProductAccountTxPayload {
				signer: payload.signer,
				genesis_hash: payload.genesis_hash,
				call_data: payload.call_data,
				extensions: payload.extensions,
				tx_ext_version: payload.tx_ext_version,
			},
			Self::V3(latest) => latest,
		}
	}
}

impl IntoLatest for HostCreateTransactionResponse {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(payload) | Self::V2(payload) | Self::V3(payload) => payload,
		}
	}
}

impl FromLatest for HostCreateTransactionResponse {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 3 {
			Self::V3(latest)
		} else if target >= 2 {
			Self::V2(latest)
		} else {
			Self::V1(latest)
		}
	}
}

impl IntoLatest for HostCreateTransactionError {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(error) => error.into(),
			Self::V2(latest) | Self::V3(latest) => latest,
		}
	}
}

impl FromLatest for HostCreateTransactionError {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 3 {
			Self::V3(latest)
		} else if target >= 2 {
			Self::V2(latest)
		} else {
			Self::V1(latest.into_v01())
		}
	}
}

impl v02::HostCreateTransactionError {
	/// This error as a v0.1 caller can decode it: `ChainUnavailable`, which
	/// v0.1 lacks, becomes `Unknown` with the same reason.
	pub fn into_v01(self) -> v01::HostCreateTransactionError {
		match self {
			Self::FailedToDecode => v01::HostCreateTransactionError::FailedToDecode,
			Self::Rejected => v01::HostCreateTransactionError::Rejected,
			Self::NotSupported { reason } => {
				v01::HostCreateTransactionError::NotSupported { reason }
			},
			Self::PermissionDenied => v01::HostCreateTransactionError::PermissionDenied,
			Self::Unknown { reason } | Self::ChainUnavailable { reason } => {
				v01::HostCreateTransactionError::Unknown { reason }
			},
			Self::UnknownContact => v01::HostCreateTransactionError::UnknownContact,
		}
	}
}

impl From<v01::HostCreateTransactionError> for v02::HostCreateTransactionError {
	fn from(error: v01::HostCreateTransactionError) -> Self {
		match error {
			v01::HostCreateTransactionError::FailedToDecode => Self::FailedToDecode,
			v01::HostCreateTransactionError::Rejected => Self::Rejected,
			v01::HostCreateTransactionError::NotSupported { reason } => {
				Self::NotSupported { reason }
			},
			v01::HostCreateTransactionError::PermissionDenied => Self::PermissionDenied,
			v01::HostCreateTransactionError::Unknown { reason } => Self::Unknown { reason },
			v01::HostCreateTransactionError::UnknownContact => Self::UnknownContact,
		}
	}
}

#[cfg(test)]
mod tests;
