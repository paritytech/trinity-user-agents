//! The Remote Config keys the core knows, declared once in
//! [`CoreRemoteConfig`], and the typed value of each, which the core keeps and
//! whose reads it answers. A host fills a [`CoreRemoteConfigTable`] and the
//! core and the host read it.

use core::{mem, str::FromStr};
use std::sync::{Mutex, MutexGuard};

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
	/// The merchants a W3S Pay receipt is checked against.
	W3sMerchants,
	/// The link the iOS app shares itself by.
	AppSharingUrl,
	/// The latest version of the iOS app.
	LatestIosVersion,
	/// The cross-chain transfer routes of the Android app.
	CrossChainTransfers,
	/// The XCM settings of the Android app.
	XcmGeneralConfig,
	/// The identity backend the apps call.
	IdentityBackendUrl,
	/// The IPFS gateway the apps load content from.
	IpfsGatewayUrl,
	/// The coinage instance the apps use.
	///
	/// Text, since every number names an instance and none can stand for not
	/// configured.
	CoinageInstanceId,
	/// The dotNS contracts the apps resolve names through.
	DotNsConfig,
	/// The contract of the account data store.
	AccountDataStoreConfig,
	/// The transaction extension version of each chain.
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
			Self::MaterialsEnabled | Self::CollectiblesEnabled =>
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
			Self::W3sMerchants |
			Self::AppSharingUrl |
			Self::LatestIosVersion |
			Self::CrossChainTransfers |
			Self::XcmGeneralConfig |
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

/// A debug menu edit of one key, checked against the key's type.
///
/// [`CoreRemoteConfigTable::edit_for`] decides it, whoever stores overrides
/// writes it, and [`CoreRemoteConfigTable::apply`] makes the key read it.
#[derive(Debug, PartialEq)]
pub struct CoreRemoteConfigEdit {
	key: CoreRemoteConfig,
	overridden: Option<CoreRemoteConfigValue>,
}

impl CoreRemoteConfigEdit {
	/// The string to store as the key's override.
	///
	/// `None` when the edit leaves the key without an override.
	pub fn stored_override(&self) -> Option<String> {
		self.overridden.as_ref().map(CoreRemoteConfigValue::to_raw)
	}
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
		self.overridden.clone().unwrap_or_else(|| self.without_override(key))
	}

	/// What `key` reads with no override.
	fn without_override(&self, key: CoreRemoteConfig) -> CoreRemoteConfigValue {
		self.remote.clone().unwrap_or_else(|| key.default_value())
	}
}

/// Every [`CoreRemoteConfig`] with its Firebase value and its override.
///
/// The table keeps both in memory, and every value it holds is of the type
/// its key declares. Whoever sets an override stores it, and restores it
/// after a restart.
pub struct CoreRemoteConfigTable {
	/// Each key's values, in the order [`CoreRemoteConfig`] declares the keys.
	values: Mutex<Vec<KeyValues>>,
}

impl Default for CoreRemoteConfigTable {
	fn default() -> Self {
		let values = vec![KeyValues::default(); CoreRemoteConfig::VARIANTS.len()];
		Self { values: Mutex::new(values) }
	}
}

impl CoreRemoteConfigTable {
	/// What `key` reads: its override, else its Firebase value, else its fallback.
	///
	/// The fallback is [`CoreRemoteConfig::default_value`]. A read of memory,
	/// with no call into the host, Firebase or a database. Code that reads a
	/// key once keeps that answer until it reads again.
	pub fn value(&self, key: CoreRemoteConfig) -> CoreRemoteConfigValue {
		self.values()[key as usize].value(key)
	}

	/// Every key with its state, in declaration order.
	pub fn states(&self) -> Vec<CoreRemoteConfigState> {
		let table = self.values();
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
	pub fn set_remote_values(&self, remote: &[CoreRemoteConfigRawValue]) {
		let parsed = parsed_by_key(remote);
		for (values, remote) in self.values().iter_mut().zip(parsed) {
			values.remote = remote;
		}
	}

	/// Replaces every override with the stored ones in `stored`, by name.
	///
	/// A stored override is dropped when the core does not declare its name or
	/// its string is not of the key's type, as after a key changed its type.
	pub fn restore_overrides(&self, stored: &[CoreRemoteConfigRawValue]) {
		let parsed = parsed_by_key(stored);
		for (values, overridden) in self.values().iter_mut().zip(parsed) {
			values.overridden = overridden;
		}
	}

	/// The edit that makes `key` read `value`.
	///
	/// It overrides the key, or leaves it without an override when the key
	/// reads `value` on its own, from its Firebase value or from its
	/// [`CoreRemoteConfig::default_value`]. Refuses a value that is not of
	/// the key's type.
	pub fn edit_for(
		&self,
		key: CoreRemoteConfig,
		value: CoreRemoteConfigValue,
	) -> Result<CoreRemoteConfigEdit, WrongValueType> {
		if mem::discriminant(&key.default_value()) != mem::discriminant(&value) {
			return Err(WrongValueType);
		}
		let without_override = self.values()[key as usize].without_override(key);
		Ok(CoreRemoteConfigEdit { key, overridden: (value != without_override).then_some(value) })
	}

	/// Makes the key of `edit` read what the edit decided.
	pub fn apply(&self, edit: CoreRemoteConfigEdit) {
		self.values()[edit.key as usize].overridden = edit.overridden;
	}

	/// The values, locked for one read or one change.
	fn values(&self) -> MutexGuard<'_, Vec<KeyValues>> {
		self.values.lock().expect("core remote config mutex poisoned")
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
