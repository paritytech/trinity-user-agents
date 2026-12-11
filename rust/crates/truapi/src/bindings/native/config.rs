use std::path::PathBuf;

use super::super::{BundledStack, NativeRuntimeConfigError};
use crate::{
	Bytes32,
	latest::HostPlatform,
	platform::{HostIdentity, HostInfo, PlatformInfo},
};

/// Process-owned native host configuration shared by every product execution.
#[derive(Clone, uniffi::Record)]
pub struct HostRuntimeConfig {
	/// Host name shown by the wallet during SSO pairing.
	pub host_name: String,
	/// Optional host icon URL shown by the wallet during SSO pairing.
	#[uniffi(default)]
	pub host_icon: Option<String>,
	/// Optional host version shown by the wallet during SSO pairing.
	#[uniffi(default)]
	pub host_version: Option<String>,
	/// Optional platform/browser name shown by the wallet during SSO pairing.
	#[uniffi(default)]
	pub platform_type: Option<String>,
	/// Optional platform/browser version shown by the wallet during SSO pairing.
	#[uniffi(default)]
	pub platform_version: Option<String>,
	/// The stack the host build runs. Every chain the core uses, the network
	/// `get_chain_info` reports and the TLD the wallet's identities derive
	/// under come from it.
	pub stack: BundledStack,
	/// Existing, writable directory for core-owned databases, kept out of
	/// device backups. The runtime opens its database there at startup.
	pub database_directory: String,
	/// Whether the host draws materials. Off by default, which draws every
	/// `Materials` node plain and answers no to products that ask.
	#[uniffi(default)]
	pub materials_enabled: bool,
	/// Optional local signing-host secret material (raw BIP-39 entropy).
	#[uniffi(default)]
	pub local_session_secret: Option<Vec<u8>>,
	/// Optional lite username attached to the local signing-host session.
	#[uniffi(default)]
	pub local_session_lite_username: Option<String>,
	/// X25519 secret this host announced as its device key before the core
	/// kept one. The core adopts it before activating the local session, so
	/// contacts already addressing it stay reachable; `None` keeps the key the
	/// core holds, or generates one.
	#[uniffi(default)]
	pub device_encryption_key: Option<Bytes32>,
}

/// [`HostRuntimeConfig`] once validated, in the shape the runtime is built from.
pub struct NativeResolvedHostRuntimeConfig {
	/// The host the wallet and products see.
	pub host: HostIdentity,
	/// The stack the host build ships. The runtime resolves it when it is
	/// built, and refreshes it while it runs.
	pub stack: BundledStack,
	/// Whether the host draws materials.
	pub materials_enabled: bool,
	/// Entropy to activate a local signing session with at construction.
	pub local_session_secret: Option<Vec<u8>>,
	/// Lite username attached to that local session.
	pub local_session_lite_username: Option<String>,
	/// Device encryption secret to adopt before that session activates.
	pub device_encryption_key: Option<Bytes32>,
	/// Directory the core database lives in.
	pub database_directory: PathBuf,
}

/// The platform products see in `System::host_info`. The native library ships
/// only inside iOS and Android apps, so the target decides it.
pub fn native_host_platform() -> HostPlatform {
	if cfg!(target_os = "ios") {
		HostPlatform::Ios
	} else if cfg!(target_os = "android") {
		HostPlatform::Android
	} else {
		HostPlatform::Unknown
	}
}

impl TryFrom<HostRuntimeConfig> for NativeResolvedHostRuntimeConfig {
	type Error = NativeRuntimeConfigError;

	fn try_from(config: HostRuntimeConfig) -> Result<Self, Self::Error> {
		let host = HostIdentity::new(
			HostInfo {
				name: config.host_name,
				icon: config.host_icon,
				version: config.host_version,
				platform: native_host_platform(),
			},
			PlatformInfo { kind: config.platform_type, version: config.platform_version },
		)?;
		Ok(Self {
			host,
			stack: config.stack,
			materials_enabled: config.materials_enabled,
			local_session_secret: config.local_session_secret,
			local_session_lite_username: config.local_session_lite_username,
			device_encryption_key: config.device_encryption_key,
			database_directory: PathBuf::from(config.database_directory),
		})
	}
}
