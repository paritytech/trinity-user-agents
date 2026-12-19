//! The core's feature flags: on/off switches declared once in [`CoreFlag`],
//! whose values the core keeps and whose reads it answers. A host fills a
//! [`CoreFlags`] table and the core and the host read it.

use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use strum::VariantArray;

/// An on/off switch the core declares.
///
/// A flag's Remote Config key is its variant's name in snake case, so
/// renaming a variant changes the key Firebase and the debug menus know it
/// by. No flag has a default of its own: each is off until a Firebase value
/// or an override turns it on, so a feature that ships turned on gets a flag
/// named for turning it off.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr, strum::VariantArray,
)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
#[strum(serialize_all = "snake_case")]
pub enum CoreFlag {
	/// The host draws materials. Off draws every `Materials` node plain and
	/// answers no to products that ask.
	MaterialsEnabled,
	/// Product workers run in QuickJS. Nothing reads it.
	QuickjsEnabled,
	/// The apps show the Collectibles card on the Pocket tab. Only the apps
	/// read it.
	CollectiblesEnabled,
}

impl CoreFlag {
	/// The flag's Remote Config key.
	pub fn key(self) -> &'static str {
		self.into()
	}
}

/// One on/off value Remote Config holds, as an app forwards it.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct RemoteFlag {
	/// The value's Remote Config key.
	pub key: String,
	/// The value.
	pub enabled: bool,
}

/// One flag and the values that decide it, as the debug menu draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct CoreFlagState {
	/// The flag.
	pub flag: CoreFlag,
	/// Its Remote Config key.
	pub key: String,
	/// The value last forwarded from Firebase, `None` when Firebase lacks the
	/// key.
	pub remote_enabled: Option<bool>,
	/// The value set from the debug menu, `None` without an override.
	pub override_enabled: Option<bool>,
	/// What a read answers: the override, else the Firebase value, else off.
	pub enabled: bool,
}

/// Every [`CoreFlag`] with the two values that decide it: the one Firebase
/// holds and the one a debug menu set over it.
///
/// The table keeps both in memory. Whoever sets an override stores it, and
/// sets it again after a restart.
pub struct CoreFlags {
	/// One state per flag, in [`CoreFlag::VARIANTS`] order.
	states: Mutex<Vec<CoreFlagState>>,
	/// What each flag reads, in the same order, so a read takes no lock.
	enabled: Vec<AtomicBool>,
}

impl Default for CoreFlags {
	fn default() -> Self {
		let states: Vec<CoreFlagState> = CoreFlag::VARIANTS
			.iter()
			.map(|&flag| CoreFlagState {
				flag,
				key: flag.key().to_owned(),
				remote_enabled: None,
				override_enabled: None,
				enabled: false,
			})
			.collect();
		let enabled: Vec<AtomicBool> =
			CoreFlag::VARIANTS.iter().map(|_| AtomicBool::new(false)).collect();
		Self { states: Mutex::new(states), enabled }
	}
}

impl CoreFlags {
	/// Whether `flag` is on.
	///
	/// One atomic load, with no lock and no call into the host, Firebase or a
	/// database. Code that reads a flag once keeps that answer until it reads
	/// again.
	pub fn is_enabled(&self, flag: CoreFlag) -> bool {
		self.enabled[flag as usize].load(Ordering::Relaxed)
	}

	/// Every flag with its state, in declaration order.
	pub fn states(&self) -> Vec<CoreFlagState> {
		self.states.lock().expect("core flags mutex poisoned").clone()
	}

	/// Replaces every Firebase value with the ones in `remote`.
	///
	/// A flag whose key `remote` lacks has no Firebase value afterwards. A
	/// key no flag declares is ignored, so an app forwards every on/off value
	/// Remote Config holds.
	pub fn set_remote_flags(&self, remote: &[RemoteFlag]) {
		self.update(|state| {
			let forwarded = remote.iter().find(|remote| remote.key == state.key);
			state.remote_enabled = forwarded.map(|remote| remote.enabled);
		});
	}

	/// Sets `flag`'s override, or clears it with `None`.
	pub fn set_override(&self, flag: CoreFlag, override_enabled: Option<bool>) {
		self.update(|state| {
			if state.flag == flag {
				state.override_enabled = override_enabled;
			}
		});
	}

	/// The override under which `flag` reads `enabled`: `None` when the flag
	/// reads so without one, from its Firebase value or from having none.
	///
	/// A toggle back to that value therefore leaves no override, and the
	/// flag follows Firebase again.
	#[must_use]
	pub fn override_for(&self, flag: CoreFlag, enabled: bool) -> Option<bool> {
		let states = self.states.lock().expect("core flags mutex poisoned");
		let without_override = states[flag as usize].remote_enabled.unwrap_or(false);
		(enabled != without_override).then_some(enabled)
	}

	/// Applies `change` to every state, then settles what each flag reads.
	fn update(&self, change: impl Fn(&mut CoreFlagState)) {
		let mut states = self.states.lock().expect("core flags mutex poisoned");
		for (state, enabled) in states.iter_mut().zip(&self.enabled) {
			change(state);
			state.enabled = state.override_enabled.or(state.remote_enabled).unwrap_or(false);
			enabled.store(state.enabled, Ordering::Relaxed);
		}
	}
}

#[cfg(test)]
mod tests;
