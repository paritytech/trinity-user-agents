//! Game messages v0.2 redefines: a reminder reply lists the OS permissions the
//! host consulted to hold it.

use parity_scale_codec::{Decode, Encode};

/// What the OS answered for one permission a game reminder relies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Enum))]
pub enum GameReminderPermission {
	/// The OS allows it, from a prompt the user answered now or from a
	/// standing answer.
	Granted,
	/// The OS does not allow it.
	Refused,
	/// The host did not consult it for this reminder, because the device has
	/// no such permission or the reminder did not need it.
	NotAsked,
}

/// A reminder the host now holds, with what the OS said about each permission
/// it could rely on.
///
/// A host answers only once the reminder is held. A refusal of what the
/// reminder needs fails the call as a host failure instead, and the host drops
/// the reminder the product held. So a host that asks the OS answers the
/// calendar and the permission that delivers the reminder `Granted`, and
/// `Refused` only for a permission the reminder does not need. A host that asks
/// the OS nothing answers `NotAsked` for all three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Record))]
pub struct HostRemindNextGameResponse {
	/// Whether the OS lets the reminder ring an alarm.
	pub alarm: GameReminderPermission,
	/// Whether the OS lets the reminder post an ordinary notification.
	pub notifications: GameReminderPermission,
	/// Whether the OS lets the host write the game to the calendar. It does
	/// not say that the event was written.
	pub calendar: GameReminderPermission,
}
