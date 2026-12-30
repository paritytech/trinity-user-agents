//! The hosts paired with the active wallet: pairing, serving and unpairing
//! them, and their records in the core database.
//!
//! [`PairedHosts`] is the entry point.

mod device_sync;
mod paired_host;
mod service;
mod store;

pub use device_sync::{DeviceSyncCheckpoint, DeviceSyncError};
pub use paired_host::{PairedHost, PairedHostChange, PairedHostRemoval, PairingId};
pub use service::{
	PairHostError, PairHostOutcome, PairedHosts, ServePairedHostsError, UnpairHostError, Unpaired,
	serving_pauses,
};
