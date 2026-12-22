//! The id of this app installation, which NFT item keys are derived under,
//! whether it is the user's active one, and the trait the host provides both
//! through.

mod status_feed;

use futures::stream::BoxStream;
use parity_scale_codec::{Decode, Encode};
use truapi::latest::GenericError;

pub use status_feed::InstallationStatusFeed;

/// The id of this app installation, which keys are derived under. Recovery
/// can find it because the host registers it before handing it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Encode, Decode)]
pub struct InstallationId(pub [u8; 32]);

impl TryFrom<Vec<u8>> for InstallationId {
	type Error = GenericError;

	/// The id in `bytes`, which must be exactly 32 of them.
	fn try_from(bytes: Vec<u8>) -> Result<Self, GenericError> {
		let length = bytes.len();
		let id = <[u8; 32]>::try_from(bytes).map_err(|_| GenericError {
			reason: format!("an installation id has 32 bytes, got {length}"),
		})?;
		Ok(Self(id))
	}
}

uniffi::custom_type!(InstallationId, Vec<u8>, {
	lower: |id| id.0.to_vec(),
	try_lift: |bytes| Ok(InstallationId::try_from(bytes)?),
});

/// Whether this installation is the one the user runs chats, coins and purses
/// on. A user has at most one active installation.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum InstallationStatus {
	/// The host has not read which installation is active yet.
	Unknown,
	/// This installation is the active one.
	Active,
	/// This installation is still the active one, and is sending its data to
	/// the installation that replaces it.
	HandingOver,
	/// Another installation is the active one.
	Inactive {
		/// The active installation, or `None` when its record exists but the
		/// host cannot read it.
		active: Option<ActiveInstallation>,
	},
}

/// The user's active installation, as its own record describes it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ActiveInstallation {
	/// Its id.
	pub installation_id: InstallationId,
	/// The model of the device it runs on.
	pub device_model: String,
	/// The operating system of that device.
	pub operating_system: String,
	/// When it became the active one, in Unix milliseconds.
	pub activated_at: u64,
}

/// Names the current app installation and says whether it is the active one.
#[async_trait::async_trait]
pub trait InstallationProvider: Send + Sync {
	/// The id of the current installation, created on first use.
	async fn current_installation(&self) -> Result<InstallationId, GenericError>;

	/// Whether the current installation is the active one now.
	fn current_status(&self) -> InstallationStatus;

	/// The current status first, then every change of it. The stream may end
	/// when the status can no longer change.
	fn active_installation_status(&self) -> BoxStream<'static, InstallationStatus>;
}

#[cfg(test)]
mod tests;
