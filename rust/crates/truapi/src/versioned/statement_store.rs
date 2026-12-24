//! Versioned wrappers for [`StatementStore`](crate::api::StatementStore) methods.
//!
//! v0.2 answers a submission with how far the statement got. The request and
//! the error keep their v0.1 shape, and a v0.1 caller still gets an empty
//! success.

use crate::{
	v01, v02,
	versioned::{FromLatest, IntoLatest},
};

truapi_macros::versioned_type! {
	pub enum RemoteStatementStoreSubscribeRequest { V1 => v01::RemoteStatementStoreSubscribeRequest }
	pub enum RemoteStatementStoreSubscribeItem { V1 => v01::RemoteStatementStoreSubscribeItem }
	pub enum RemoteStatementStoreSubscribeError { V1 => v01::GenericError }
	pub enum RemoteStatementStoreCreateProofRequest { V1 => v01::RemoteStatementStoreCreateProofRequest }
	pub enum RemoteStatementStoreCreateProofResponse { V1 => v01::RemoteStatementStoreCreateProofResponse }
	pub enum RemoteStatementStoreCreateProofError { V1 => v01::RemoteStatementStoreCreateProofError }
	pub enum RemoteStatementStoreCreateProofAuthorizedRequest { V1 => v01::Statement }
	pub enum RemoteStatementStoreCreateProofAuthorizedResponse { V1 => v01::RemoteStatementStoreCreateProofResponse }
	pub enum RemoteStatementStoreCreateProofAuthorizedError { V1 => v01::RemoteStatementStoreCreateProofError }
	pub enum RemoteStatementStoreSubmitRequest {
		V1 => v01::SignedStatement,
		V2 => v01::SignedStatement,
	}
	pub enum RemoteStatementStoreSubmitResponse {
		V1,
		V2 => v02::RemoteStatementStoreSubmitResponse,
	}
	pub enum RemoteStatementStoreSubmitError {
		V1 => v01::GenericError,
		V2 => v01::GenericError,
	}
}

impl IntoLatest for RemoteStatementStoreSubmitRequest {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(latest) | Self::V2(latest) => latest,
		}
	}
}

// A v0.1 answer names no verdict. The dispatcher upgrades an answer only to
// downgrade it again for the same caller, so the placeholder never reaches a
// product.
impl IntoLatest for RemoteStatementStoreSubmitResponse {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1 => v02::RemoteStatementStoreSubmitResponse::Stored,
			Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for RemoteStatementStoreSubmitResponse {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 { Self::V2(latest) } else { Self::V1 }
	}
}

impl IntoLatest for RemoteStatementStoreSubmitError {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(latest) | Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for RemoteStatementStoreSubmitError {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 { Self::V2(latest) } else { Self::V1(latest) }
	}
}

#[cfg(test)]
mod tests;
