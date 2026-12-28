//! The id of this app installation, which coin and NFT item keys are derived
//! under, whether it is the user's active one, and the trait the host provides
//! both through.
//!
//! [`InstallationIdRegistrar`] owns the core's id and registers it on chain. The
//! durable engine serves its transactions once [`with_installation_registry`]
//! added their domain.

mod registrar;
mod storage;

pub use crate::installation_registry::{
	ContractRegistryWriter, RegistryDomainDeps, RegistryWriter, with_installation_registry,
};
pub use registrar::{InstallationIdRegistrar, RegistrationDeps, RegistrationState};
pub use storage::{StoredInstallation, load_or_create_installation, stored_installation_id};

use futures::stream::BoxStream;
use parity_scale_codec::{Decode, Encode};
use truapi::latest::GenericError;

/// The id of this app installation, which keys are derived under. Recovery
/// can find it because the host registers it before handing it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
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

/// Whether this is the user's active installation, the only one that uses the
/// chats, coins and purses. A user has at most one.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum InstallationStatus {
	/// The host does not know yet which installation is active.
	Unknown,
	/// This installation is the active one.
	Active,
	/// This installation is still the active one. It is sending its data to the
	/// installation that replaces it.
	HandingOver,
	/// Another installation is the active one.
	Inactive {
		/// The active installation. `None` when the host found its record but
		/// cannot read it.
		active: Option<ActiveInstallation>,
	},
}

/// The user's active installation, as described in the record it published.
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

	/// The current status first, then every change. The stream may end once the
	/// status can no longer change.
	fn active_installation_status(&self) -> BoxStream<'static, InstallationStatus>;
}

/// This installation is not the active one, so purses must not change.
#[must_use]
#[derive(Debug, thiserror::Error)]
#[error("this installation is {0:?}, expected Active")]
pub struct InstallationNotActive(InstallationStatus);

impl dyn InstallationProvider {
	/// Fails unless the current installation is the active one now.
	///
	/// A write checks this inside its transaction. A device transfer reads the
	/// purses once, and a write that commits after that would be lost.
	pub fn require_active(&self) -> Result<(), InstallationNotActive> {
		match self.current_status() {
			InstallationStatus::Active => Ok(()),
			status => Err(InstallationNotActive(status)),
		}
	}
}

#[cfg(test)]
mod tests;
