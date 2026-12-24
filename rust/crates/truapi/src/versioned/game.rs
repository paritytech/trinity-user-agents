//! Versioned wrappers for [`Game`](crate::api::Game) methods.
//!
//! v0.2 answers a held reminder with the OS permissions the host consulted for
//! it. The request and the error keep their v0.1 shape, and a v0.1 caller
//! still gets an empty success.

use crate::{
	v01, v02,
	versioned::{FromLatest, IntoLatest},
};

truapi_macros::versioned_type! {
	pub enum HostRemindNextGameRequest {
		V1 => v01::HostRemindNextGameRequest,
		V2 => v01::HostRemindNextGameRequest,
	}
	pub enum HostRemindNextGameResponse {
		V1,
		V2 => v02::HostRemindNextGameResponse,
	}
	pub enum HostRemindNextGameError {
		V1 => v01::HostRemindNextGameError,
		V2 => v01::HostRemindNextGameError,
	}
	pub enum HostCancelNextGameRequest { V1 => v01::HostCancelNextGameRequest }
	pub enum HostCancelNextGameResponse { V1 }
	pub enum HostCancelNextGameError { V1 => v01::GenericError }
}

impl IntoLatest for HostRemindNextGameRequest {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(latest) | Self::V2(latest) => latest,
		}
	}
}

// A v0.1 answer reports no permission. The dispatcher upgrades an answer only
// to downgrade it again for the same caller, so the placeholder never reaches
// a product.
impl IntoLatest for HostRemindNextGameResponse {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1 => v02::HostRemindNextGameResponse {
				alarm: v02::GameReminderPermission::NotAsked,
				notifications: v02::GameReminderPermission::NotAsked,
				calendar: v02::GameReminderPermission::NotAsked,
			},
			Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostRemindNextGameResponse {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 { Self::V2(latest) } else { Self::V1 }
	}
}

impl IntoLatest for HostRemindNextGameError {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(latest) | Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostRemindNextGameError {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 { Self::V2(latest) } else { Self::V1(latest) }
	}
}

#[cfg(test)]
mod tests;
