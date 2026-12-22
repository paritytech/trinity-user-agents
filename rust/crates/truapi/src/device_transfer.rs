//! What the core hands over when the user moves to another phone.
//!
//! The host carries the data between the phones. The old phone's core answers
//! [`export_core_data`] once per kind of data, and the new phone's core takes
//! what arrives through [`apply_core_data`]. Each kind of data is one variant
//! of [`CoreDeviceTransferEntityKey`] and [`CoreDeviceTransferBatch`], so a
//! new kind fails to compile here and in the hosts until each handles it.

use crate::{
	installation::InstallationStatus,
	nft::{ApplyTransferError, ReadTransferError},
	nft_purse::{NftPurses, NftTransferBatch},
};

/// Names one kind of core data to export.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CoreDeviceTransferEntityKey {
	/// NFT purses, answered with [`CoreDeviceTransferBatch::Nft`].
	Nft,
}

/// One kind of core data, or a part of it, on its way to another phone.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CoreDeviceTransferBatch {
	/// NFT purses.
	Nft(NftTransferBatch),
}

/// Why core data was not exported or applied.
#[derive(Debug, thiserror::Error)]
pub enum DeviceTransferError {
	/// Data leaves only a phone that is handing over.
	#[error("cannot export while this installation is {0:?}, expected HandingOver")]
	ExportRefused(InstallationStatus),
	/// Data is stored only on a phone whose purses are closed.
	#[error("cannot apply while this installation is {0:?}, expected Inactive or Unknown")]
	ApplyRefused(InstallationStatus),
	/// This host runs no NFT purses.
	#[error("NFT purses are off on this host")]
	PursesOff,
	/// The data could not be read.
	#[error(transparent)]
	Read(#[from] ReadTransferError),
	/// The data could not be stored.
	#[error(transparent)]
	Apply(#[from] ApplyTransferError),
}

/// The data `key` names, from a phone whose installation is `status`.
pub async fn export_core_data(
	status: InstallationStatus,
	purses: &NftPurses,
	key: CoreDeviceTransferEntityKey,
) -> Result<CoreDeviceTransferBatch, DeviceTransferError> {
	if status != InstallationStatus::HandingOver {
		return Err(DeviceTransferError::ExportRefused(status));
	}
	match key {
		CoreDeviceTransferEntityKey::Nft => {
			Ok(CoreDeviceTransferBatch::Nft(purses.transfer_batch().await?))
		},
	}
}

/// Stores `batch` on a phone whose installation is `status`. Storing the same
/// batch again changes nothing.
pub async fn apply_core_data(
	status: InstallationStatus,
	purses: &NftPurses,
	batch: CoreDeviceTransferBatch,
) -> Result<(), DeviceTransferError> {
	match status {
		InstallationStatus::Active | InstallationStatus::HandingOver => {
			return Err(DeviceTransferError::ApplyRefused(status));
		},
		InstallationStatus::Unknown | InstallationStatus::Inactive { .. } => {},
	}
	match batch {
		CoreDeviceTransferBatch::Nft(batch) => Ok(purses.apply_transfer_batch(batch).await?),
	}
}
