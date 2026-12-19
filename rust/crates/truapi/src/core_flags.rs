//! The core's feature flags: on/off switches declared once in [`CoreFlag`],
//! whose values the core keeps and whose reads it answers. A host fills a
//! [`CoreFlags`] table and the core and the host read it.

use std::sync::{Mutex, MutexGuard};

use strum::VariantArray;

/// An on/off switch the core declares.
///
/// A flag's Remote Config key is its variant's name in snake case, so
/// renaming a variant changes the key Firebase and the debug menus know it
/// by. No flag has a default of its own: each is off until a Firebase value
/// or an override turns it on, so a feature that ships turned on gets a flag
/// named for turning it off.
#[derive(
	Debug, Clone, Copy, PartialEq, strum::EnumString, strum::IntoStaticStr, strum::VariantArray,
)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
#[strum(serialize_all = "snake_case")]
pub enum CoreFlag {
	/// The host draws materials.
	///
	/// Off draws every `Materials` node plain and answers no to products that
	/// ask.
	MaterialsEnabled,
	/// Product workers run in QuickJS.
	///
	/// Nothing reads it.
	QuickjsEnabled,
	/// The apps show the Collectibles card on the Pocket tab.
	///
	/// Only the apps read it.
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

impl RemoteFlag {
	/// The value `enabled` under the key of `flag`.
	pub fn new(flag: CoreFlag, enabled: bool) -> Self {
		Self { key: flag.key().to_owned(), enabled }
	}
}

/// One flag and the values that decide it, as the debug menu draws it.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct CoreFlagState {
	/// The flag.
	pub flag: CoreFlag,
	/// Its Remote Config key.
	pub key: String,
	/// The value last forwarded from Firebase.
	///
	/// `None` when Firebase lacks the key.
	pub remote_enabled: Option<bool>,
	/// The value set from the debug menu, `None` without an override.
	pub override_enabled: Option<bool>,
	/// What a read answers: the override, else the Firebase value, else off.
	pub enabled: bool,
}

/// The two values that decide one flag.
#[derive(Clone, Copy, Default)]
struct FlagValues {
	remote_enabled: Option<bool>,
	override_enabled: Option<bool>,
}

impl FlagValues {
	/// What a read answers.
	fn enabled(self) -> bool {
		self.override_enabled.or(self.remote_enabled).unwrap_or(false)
	}
}

/// Every [`CoreFlag`] with its Firebase value and its debug menu override.
///
/// The table keeps both in memory. Whoever sets an override stores it, and
/// sets it again after a restart.
pub struct CoreFlags {
	/// Each flag's values, in the order [`CoreFlag`] declares the flags.
	values: Mutex<Vec<FlagValues>>,
}

impl Default for CoreFlags {
	fn default() -> Self {
		Self { values: Mutex::new(vec![FlagValues::default(); CoreFlag::VARIANTS.len()]) }
	}
}

impl CoreFlags {
	/// Whether `flag` is on: its override, else its Firebase value, else off.
	///
	/// A read of memory, with no call into the host, Firebase or a database.
	/// Code that reads a flag once keeps that answer until it reads again.
	pub fn is_enabled(&self, flag: CoreFlag) -> bool {
		self.values()[flag as usize].enabled()
	}

	/// Every flag with its state, in declaration order.
	pub fn states(&self) -> Vec<CoreFlagState> {
		let table = self.values();
		let flags = CoreFlag::VARIANTS.iter().zip(table.iter());
		flags
			.map(|(&flag, values)| CoreFlagState {
				flag,
				key: flag.key().to_owned(),
				remote_enabled: values.remote_enabled,
				override_enabled: values.override_enabled,
				enabled: values.enabled(),
			})
			.collect()
	}

	/// Replaces every Firebase value with the ones in `remote`, by key.
	///
	/// A flag whose key `remote` lacks has no Firebase value afterwards, and
	/// a key no flag declares is ignored.
	pub fn set_remote_flags(&self, remote: &[RemoteFlag]) {
		let mut table = self.values();
		for (flag, values) in CoreFlag::VARIANTS.iter().zip(table.iter_mut()) {
			let forwarded = remote.iter().find(|remote| remote.key == flag.key());
			values.remote_enabled = forwarded.map(|remote| remote.enabled);
		}
	}

	/// Sets `flag`'s override, or clears it with `None`.
	pub fn set_override(&self, flag: CoreFlag, override_enabled: Option<bool>) {
		self.values()[flag as usize].override_enabled = override_enabled;
	}

	/// The override under which `flag` reads `enabled`.
	///
	/// `None` when the flag reads so without one, from its Firebase value or
	/// from having none.
	#[must_use]
	pub fn override_for(&self, flag: CoreFlag, enabled: bool) -> Option<bool> {
		let values = self.values()[flag as usize];
		let without_override = FlagValues { override_enabled: None, ..values }.enabled();
		(enabled != without_override).then_some(enabled)
	}

	/// The values, locked for one read or one change.
	fn values(&self) -> MutexGuard<'_, Vec<FlagValues>> {
		self.values.lock().expect("core flags mutex poisoned")
	}
}

#[cfg(test)]
mod tests;
