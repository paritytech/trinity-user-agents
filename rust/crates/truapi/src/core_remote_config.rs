//! The Remote Config keys the core knows, declared once in
//! [`CoreRemoteConfig`], and the typed value of each, which the core keeps and
//! whose reads it answers. A host fills a [`CoreRemoteConfigTable`] and the
//! core and the host read it.

use core::{mem, str::FromStr};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use strum::VariantArray;

/// A Remote Config key the core declares.
///
/// A key's name in Remote Config is its variant's name in snake case, so
/// renaming a variant changes the name Firebase and the debug menus know it
/// by. [`Self::default_value`] gives each key its type and the value it reads
/// until Firebase or an override sets one.
#[derive(
	Debug, Clone, Copy, PartialEq, strum::EnumString, strum::IntoStaticStr, strum::VariantArray,
)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
#[strum(serialize_all = "snake_case")]
pub enum CoreRemoteConfig {
	/// The host draws materials.
	///
	/// Off draws every `Materials` node plain and answers no to products that
	/// ask.
	MaterialsEnabled,
	/// The apps show the Collectibles card on the Pocket tab.
	CollectiblesEnabled,
	/// A host runs a product's worker as a script in the core, not in a web view.
	///
	/// A host built with `script-workers` reads it each time a worker starts.
	/// One built without it keeps its web views.
	ScriptWorkersEnabled,
	/// The oldest build of the iOS app that runs without a required update.
	AppUpdateMinimumBuildIos,
	/// The newest build of the iOS app, which older builds are offered.
	AppUpdateLatestBuildIos,
	/// The link the iOS app's update prompt opens.
	AppUpdateUrlIos,
	/// The oldest build of the Android app that runs without a required update.
	AppUpdateMinimumBuildAndroid,
	/// The newest build of the Android app, which older builds are offered.
	AppUpdateLatestBuildAndroid,
	/// The link the Android app's update prompt opens.
	AppUpdateUrlAndroid,
	/// The proxy the apps send an issue report to.
	IssueProxyUrl,
	/// The key that proxy asks for.
	///
	/// The one sensitive key: a debug menu hides its values.
	IssueProxyApiKey,
	/// The funding providers the apps hand the core.
	FundingConfig,
	/// How the apps present the payment asset.
	PaymentAssetConfig,
	/// The privacy thresholds of coinage.
	CoinagePrivacyConfig,
	/// The chains the apps connect to.
	ChainsV2,
	/// The chains the Android production build connects to.
	Chains,
	/// The link the iOS app shares itself by.
	AppSharingUrl,
	/// The latest version of the iOS app.
	LatestIosVersion,
	/// The identity backend the apps call.
	IdentityBackendUrl,
	/// The IPFS gateway the apps load content from.
	IpfsGatewayUrl,
	/// The coinage instance the apps use.
	///
	/// Zero is a valid instance ID, so the core uses text and defaults to
	/// an empty string when no ID is configured.
	CoinageInstanceId,
	/// The dotNS contracts the apps resolve names through.
	DotNsConfig,
	/// The contract of the account data store.
	AccountDataStoreConfig,
	/// The transaction extension versions the Android app builds its own
	/// transactions with on People and Asset Hub.
	TransactionExtensionVersions,
}

impl CoreRemoteConfig {
	/// The key's name in Remote Config.
	pub fn name(self) -> &'static str {
		self.into()
	}

	/// The value the key reads when neither Firebase nor an override sets one.
	///
	/// Its variant is the key's type. The value is the one the key's readers
	/// treat as not configured: off, 0 or empty text.
	pub fn default_value(self) -> CoreRemoteConfigValue {
		match self {
			Self::MaterialsEnabled | Self::CollectiblesEnabled | Self::ScriptWorkersEnabled =>
				CoreRemoteConfigValue::Bool(false),
			Self::AppUpdateMinimumBuildIos |
			Self::AppUpdateLatestBuildIos |
			Self::AppUpdateMinimumBuildAndroid |
			Self::AppUpdateLatestBuildAndroid => CoreRemoteConfigValue::Number(0),
			Self::AppUpdateUrlIos |
			Self::AppUpdateUrlAndroid |
			Self::IssueProxyUrl |
			Self::IssueProxyApiKey |
			Self::FundingConfig |
			Self::PaymentAssetConfig |
			Self::CoinagePrivacyConfig |
			Self::ChainsV2 |
			Self::Chains |
			Self::AppSharingUrl |
			Self::LatestIosVersion |
			Self::IdentityBackendUrl |
			Self::IpfsGatewayUrl |
			Self::CoinageInstanceId |
			Self::DotNsConfig |
			Self::AccountDataStoreConfig |
			Self::TransactionExtensionVersions => CoreRemoteConfigValue::Text(String::new()),
		}
	}

	/// Whether a debug menu hides the key's values.
	fn is_sensitive(self) -> bool {
		matches!(self, Self::IssueProxyApiKey)
	}

	/// `raw` read as the type the key declares.
	///
	/// `None` when `raw` is not of that type. On/off is `true` or `false` and
	/// a number is a whole number, each with any surrounding whitespace. Text
	/// is `raw` as it is.
	fn parse(self, raw: &str) -> Option<CoreRemoteConfigValue> {
		let value = match self.default_value() {
			CoreRemoteConfigValue::Bool(_) => {
				let enabled: bool = raw.trim().parse().ok()?;
				CoreRemoteConfigValue::Bool(enabled)
			},
			CoreRemoteConfigValue::Number(_) => {
				let number: i64 = raw.trim().parse().ok()?;
				CoreRemoteConfigValue::Number(number)
			},
			CoreRemoteConfigValue::Text(_) => CoreRemoteConfigValue::Text(raw.to_owned()),
		};
		Some(value)
	}
}

/// What a key holds.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum CoreRemoteConfigValue {
	/// On or off.
	Bool(bool),
	/// A whole number.
	Number(i64),
	/// Text, which the core does not look inside.
	Text(String),
}

impl CoreRemoteConfigValue {
	/// The string Remote Config would hold for the value.
	///
	/// A key of the value's type reads it back as the value.
	fn to_raw(&self) -> String {
		match self {
			Self::Bool(enabled) => enabled.to_string(),
			Self::Number(number) => number.to_string(),
			Self::Text(text) => text.clone(),
		}
	}
}

/// A value that is not of the type its key declares.
#[derive(Debug, PartialEq, thiserror::Error)]
#[error("the value is not of the key's type")]
#[must_use]
pub struct WrongValueType;

/// One key's value as a string: what Remote Config holds for it, or what an
/// override was stored as.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct CoreRemoteConfigRawValue {
	/// The key's name in Remote Config.
	pub name: String,
	/// The value, as a string.
	pub raw: String,
}

impl CoreRemoteConfigRawValue {
	/// The string `raw` under the name of `key`.
	pub fn new(key: CoreRemoteConfig, raw: &str) -> Self {
		Self { name: key.name().to_owned(), raw: raw.to_owned() }
	}
}

/// One key and the values that decide what it reads, as a debug menu draws it.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct CoreRemoteConfigState {
	/// The key.
	pub key: CoreRemoteConfig,
	/// Its name in Remote Config.
	pub name: String,
	/// The value last forwarded from Firebase.
	///
	/// `None` when Firebase lacks the key or holds a string that is not of
	/// the key's type.
	pub remote: Option<CoreRemoteConfigValue>,
	/// The value set from the debug menu, `None` without an override.
	pub overridden: Option<CoreRemoteConfigValue>,
	/// Whether a debug menu hides the key's values.
	pub sensitive: bool,
	/// What a read answers: the override, else the Firebase value, else
	/// [`CoreRemoteConfig::default_value`].
	pub value: CoreRemoteConfigValue,
}

/// The two values that decide what one key reads.
#[derive(Clone, Default)]
struct KeyValues {
	remote: Option<CoreRemoteConfigValue>,
	overridden: Option<CoreRemoteConfigValue>,
}

impl KeyValues {
	/// What a read of `key` answers.
	fn value(&self, key: CoreRemoteConfig) -> CoreRemoteConfigValue {
		self.overridden
			.as_ref()
			.or(self.remote.as_ref())
			.cloned()
			.unwrap_or_else(|| key.default_value())
	}
}

/// Every [`CoreRemoteConfig`] with its Firebase value and its override.
///
/// The table keeps both in memory, and every value it holds is of the type
/// its key declares. Whoever sets an override stores it, and restores it
/// after a restart.
pub struct CoreRemoteConfigTable {
	/// Each key's values, in the order [`CoreRemoteConfig`] declares the keys.
	values: RwLock<Vec<KeyValues>>,
}

impl Default for CoreRemoteConfigTable {
	fn default() -> Self {
		let values = vec![KeyValues::default(); CoreRemoteConfig::VARIANTS.len()];
		Self { values: RwLock::new(values) }
	}
}

impl CoreRemoteConfigTable {
	/// What `key` reads: its override, else its Firebase value, else its fallback.
	///
	/// The fallback is [`CoreRemoteConfig::default_value`]. A read of memory,
	/// with no call into the host, Firebase or a database. A read waits for
	/// an override being saved.
	pub fn value(&self, key: CoreRemoteConfig) -> CoreRemoteConfigValue {
		self.read()[key as usize].value(key)
	}

	/// Every key with its state, in declaration order.
	pub fn states(&self) -> Vec<CoreRemoteConfigState> {
		let table = self.read();
		let keys = CoreRemoteConfig::VARIANTS.iter().zip(table.iter());
		keys.map(|(&key, values)| CoreRemoteConfigState {
			key,
			name: key.name().to_owned(),
			remote: values.remote.clone(),
			overridden: values.overridden.clone(),
			sensitive: key.is_sensitive(),
			value: values.value(key),
		})
		.collect()
	}

	/// Replaces every Firebase value with the ones in `remote`, by name.
	///
	/// Each string is read as the type its key declares. A key that `remote`
	/// lacks, or whose string is not of its type, has no Firebase value
	/// afterwards, and a name the core does not declare is ignored.
	///
	/// Returns whether any declared key changed its typed Firebase value.
	pub fn set_remote_values(&self, remote: &[CoreRemoteConfigRawValue]) -> bool {
		let parsed = parsed_by_key(remote);
		let mut changed = false;
		for (values, remote) in self.write().iter_mut().zip(parsed) {
			if values.remote != remote {
				values.remote = remote;
				changed = true;
			}
		}
		changed
	}

	/// Replaces every override with the stored ones in `stored`, by name.
	///
	/// A stored override is dropped when the core does not declare its name or
	/// its string is not of the key's type, as after a key changed its type.
	pub fn restore_overrides(&self, stored: &[CoreRemoteConfigRawValue]) {
		let parsed = parsed_by_key(stored);
		for (values, overridden) in self.write().iter_mut().zip(parsed) {
			values.overridden = overridden;
		}
	}

	/// Saves an override and makes it visible only after persistence succeeds.
	///
	/// `persist` receives the text to store, or `None` to remove the override
	/// when `value` matches the Firebase value or its fallback. A type mismatch
	/// returns [`WrongValueType`] without calling `persist`.
	///
	/// Returns whether the stored override changed.
	/// The write lock excludes reads and refreshes until the save finishes.
	/// Calling back into this table from `persist` can deadlock.
	///
	/// # Panics
	///
	/// A panic in `persist` poisons the lock. Subsequent reads and writes panic.
	pub fn set_override<Error: From<WrongValueType>>(
		&self,
		key: CoreRemoteConfig,
		value: CoreRemoteConfigValue,
		persist: impl FnOnce(Option<String>) -> Result<(), Error>,
	) -> Result<bool, Error> {
		let fallback = key.default_value();
		if mem::discriminant(&fallback) != mem::discriminant(&value) {
			return Err(WrongValueType.into());
		}
		let mut table = self.write();
		let values = &mut table[key as usize];
		let without_override = values.remote.as_ref().unwrap_or(&fallback);
		let overridden = (&value != without_override).then_some(value);
		persist(overridden.as_ref().map(CoreRemoteConfigValue::to_raw))?;
		let changed = values.overridden != overridden;
		values.overridden = overridden;
		Ok(changed)
	}

	/// Clears every override after persistence succeeds, keeping all Firebase values.
	///
	/// Returns whether any key lost an override. As in [`Self::set_override`],
	/// the write lock is held during persistence, which must not reenter the table.
	///
	/// # Panics
	///
	/// A panic in `persist` poisons the lock. Subsequent reads and writes panic.
	pub fn clear_overrides<Error>(
		&self,
		persist: impl FnOnce() -> Result<(), Error>,
	) -> Result<bool, Error> {
		let mut table = self.write();
		persist()?;
		let mut changed = false;
		for values in table.iter_mut() {
			changed |= values.overridden.take().is_some();
		}
		Ok(changed)
	}

	fn read(&self) -> RwLockReadGuard<'_, Vec<KeyValues>> {
		self.values.read().expect("core remote config lock poisoned")
	}

	fn write(&self) -> RwLockWriteGuard<'_, Vec<KeyValues>> {
		self.values.write().expect("core remote config lock poisoned")
	}
}

/// What each key reads from `raw`, in the order [`CoreRemoteConfig`] declares the keys.
fn parsed_by_key(raw: &[CoreRemoteConfigRawValue]) -> Vec<Option<CoreRemoteConfigValue>> {
	let mut parsed = vec![None; CoreRemoteConfig::VARIANTS.len()];
	for value in raw {
		if let Ok(key) = CoreRemoteConfig::from_str(&value.name) {
			parsed[key as usize] = key.parse(&value.raw);
		}
	}
	parsed
}

#[cfg(test)]
mod tests;
