//! Versioned wrappers for [`Permissions`](crate::api::Permissions) methods.
//!
//! v0.2 answers a device permission request with whether the system blocks the
//! capability. The request and the error keep their v0.1 shape, and a v0.1
//! caller still gets `granted`.

use crate::{
	v01, v02,
	versioned::{FromLatest, IntoLatest},
};

truapi_macros::versioned_type! {
	#[derive(derive_more::Display)]
	#[display("{_0}")]
	pub enum HostDevicePermissionRequest {
		V1 => v01::HostDevicePermissionRequest,
		V2 => v01::HostDevicePermissionRequest,
	}
	pub enum HostDevicePermissionResponse {
		V1 => v01::HostDevicePermissionResponse,
		V2 => v02::HostDevicePermissionResponse,
	}
	pub enum HostDevicePermissionError {
		V1 => v01::GenericError,
		V2 => v01::GenericError,
	}
	#[derive(derive_more::Display)]
	#[display("{_0}")]
	pub enum RemotePermissionRequest { V1 => v01::RemotePermissionRequest }
	pub enum RemotePermissionResponse { V1 => v01::RemotePermissionResponse }
	pub enum RemotePermissionError { V1 => v01::GenericError }
}

impl IntoLatest for HostDevicePermissionRequest {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(latest) | Self::V2(latest) => latest,
		}
	}
}

// A v0.1 refusal does not say whether the system blocks the capability. The
// dispatcher upgrades an answer only to downgrade it again for the same caller,
// so the placeholder never reaches a product.
impl IntoLatest for HostDevicePermissionResponse {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(v01::HostDevicePermissionResponse { granted: true }) => {
				v02::HostDevicePermissionResponse::Granted
			},
			Self::V1(v01::HostDevicePermissionResponse { granted: false }) => {
				v02::HostDevicePermissionResponse::NotGranted
			},
			Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostDevicePermissionResponse {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 {
			Self::V2(latest)
		} else {
			Self::V1(v01::HostDevicePermissionResponse {
				granted: latest == v02::HostDevicePermissionResponse::Granted,
			})
		}
	}
}

impl IntoLatest for HostDevicePermissionError {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(latest) | Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostDevicePermissionError {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 { Self::V2(latest) } else { Self::V1(latest) }
	}
}

#[cfg(test)]
mod tests;
