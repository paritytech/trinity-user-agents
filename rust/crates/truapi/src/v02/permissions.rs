//! Permission messages v0.2 redefines: a device permission answer says when the
//! system blocks the capability.

use parity_scale_codec::{Decode, Encode};

/// Whether a product may use the device capability it asked for.
///
/// `Restricted` means the system blocks the capability, as under parental
/// controls, and the user cannot lift the block from the settings of the host
/// application. `NotGranted` is every other refusal and does not say why. After
/// `Granted`, the OS may still ask its own question when the capability is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum HostDevicePermissionResponse {
	/// The product holds it. The OS may still ask its own question when the
	/// capability is used.
	Granted,
	/// The product cannot use it, and the answer does not say why.
	NotGranted,
	/// The system blocks it, and the user cannot lift the block from the
	/// settings of the host application.
	Restricted,
}
