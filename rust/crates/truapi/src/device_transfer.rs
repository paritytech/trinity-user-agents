//! The core data that moves to the user's next phone in a device transfer.
//!
//! The host carries the data between the phones. On the old phone it calls
//! [`export_core_data`] once for each kind of data. On the new phone it passes
//! what arrives to [`apply_core_data`].
//!
//! Each kind of data has a variant in [`CoreDeviceTransferEntityKey`] and one in
//! [`CoreDeviceTransferBatch`]. After a new variant is added, this module and
//! the hosts do not compile until they handle it.

use crate::{
	installation::InstallationStatus,
	nft::{ApplyDeviceTransferError, ReadDeviceTransferError},
	nft_purse::{DeviceTransferNftBatch, NftPurses},
};

/// A kind of core data to export.
#[derive(uniffi::Enum)]
pub enum CoreDeviceTransferEntityKey {
	/// NFT purses, answered with [`CoreDeviceTransferBatch::Nft`].
	Nft,
}

/// All or some of one kind of core data, for the user's next phone.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CoreDeviceTransferBatch {
	/// NFT purses.
	Nft(DeviceTransferNftBatch),
}

/// Why core data was not exported or applied.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum DeviceTransferError {
	/// Only a phone that is handing over can export data.
	#[error("cannot export while this installation is {0:?}, expected HandingOver")]
	ExportRefused(InstallationStatus),
	/// Data can be stored only while product calls wait.
	#[error("cannot apply while this installation is {0:?}, expected Inactive or Unknown")]
	ApplyRefused(InstallationStatus),
	/// This host runs no NFT purses.
	#[error("NFT purses are off on this host")]
	PursesOff,
	/// The data could not be read.
	#[error(transparent)]
	Read(#[from] ReadDeviceTransferError),
	/// The data could not be stored.
	#[error(transparent)]
	Apply(#[from] ApplyDeviceTransferError),
}

/// The features whose data a device transfer carries.
pub struct TransferrableFeatures {
	/// The NFT purses of this phone.
	pub nft_purses: NftPurses,
}

/// Reads the data that `key` names. `status` is the status of this phone's
/// installation.
pub async fn export_core_data(
	status: InstallationStatus,
	features: &TransferrableFeatures,
	key: CoreDeviceTransferEntityKey,
) -> Result<CoreDeviceTransferBatch, DeviceTransferError> {
	if status != InstallationStatus::HandingOver {
		return Err(DeviceTransferError::ExportRefused(status));
	}
	match key {
		CoreDeviceTransferEntityKey::Nft => {
			let batch = features.nft_purses.read_device_transfer_batch().await?;
			Ok(CoreDeviceTransferBatch::Nft(batch))
		},
	}
}

/// Stores `batch`. `status` is the status of this phone's installation. Storing
/// the same batch again changes nothing.
pub async fn apply_core_data(
	status: InstallationStatus,
	features: &TransferrableFeatures,
	batch: CoreDeviceTransferBatch,
) -> Result<(), DeviceTransferError> {
	match status {
		InstallationStatus::Active | InstallationStatus::HandingOver => {
			return Err(DeviceTransferError::ApplyRefused(status));
		},
		InstallationStatus::Unknown | InstallationStatus::Inactive { .. } => {},
	}
	match batch {
		CoreDeviceTransferBatch::Nft(batch) => {
			Ok(features.nft_purses.apply_device_transfer_batch(batch).await?)
		},
	}
}
