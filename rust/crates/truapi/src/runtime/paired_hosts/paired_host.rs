//! A paired host as the core stores it, and the changes to the paired hosts.

use crate::platform::{PairedSsoPeer, PairingProposalMetadata};

/// One pairing in this core database.
///
/// The id survives a reconnect. Removing or replacing a pairing retires it,
/// even if the same host pairs again with the same keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PairingId(pub i64);

uniffi::custom_newtype!(PairingId, i64);

/// A paired host, as the core stores it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairedHost {
	/// The pairing whose progress a device sync session can update.
	pub pairing_id: PairingId,
	/// The two keys its session is established and resumed on.
	pub peer: PairedSsoPeer,
	/// How the host described itself when it paired. Nothing verifies it.
	pub metadata: PairingProposalMetadata,
	/// When it paired, in seconds since the Unix epoch.
	pub paired_at: u64,
}

/// A change to the paired hosts.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PairedHostChange {
	/// A host paired, and its handshake is answered.
	Added(PairedHost),
	/// A paired host was removed.
	Removed {
		/// The host that was removed.
		peer: PairedSsoPeer,
		/// Why it was removed.
		removal: PairedHostRemoval,
	},
}

/// Why a paired host was removed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PairedHostRemoval {
	/// The user removed the host on this device, or paired another host on
	/// its statement account.
	UnpairedHere,
	/// The paired host ended the session.
	PeerDisconnected,
}
