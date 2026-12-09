use std::{
	path::{Path, PathBuf},
	sync::Arc,
};

use crate::{
	platform::{
		BuildConfig, BuildConfigError, ExecutableKind, HostIdentity, HostInfo, PlatformInfo,
		ProductContext, ProductId, RuntimeConfigValidationError, StackError, StackRefresh,
		StackServices,
	},
	stack::NamedServices,
	store::{Db, DbError, core_db_config},
	time::{RealTimer, SystemClock},
};
use trinity_stack::Descriptor;
use truapi::{Bytes32, latest::HostPlatform};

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
	/// The services and contracts the host's own features run with, as
	/// [`BundledStack::launch_services`] gave them. When the copy the runtime
	/// starts from gives others, as when an earlier runtime in the same
	/// process stored a newer copy after the host read them,
	/// [`StackStatus::restart_required`](crate::platform::StackStatus::restart_required)
	/// is set from the first status. `None` for a host whose features read
	/// none.
	#[uniffi(default)]
	pub launch_services: Option<StackServices>,
}

/// The stack a host build ships: the bytes of its build config and of the
/// descriptor copy the config names, as the build ships them. The core reads
/// the stack's link and the build's policy on reserved values from the config,
/// as [`BuildConfig::parse`](crate::platform::BuildConfig::parse) describes.
#[derive(Clone, uniffi::Record)]
pub struct BundledStack {
	/// The build config's bytes, a `*.build.json` file.
	pub config: Vec<u8>,
	/// The bundled descriptor's bytes, as served: a signed envelope that
	/// verifies under the key in the config's link.
	pub descriptor: Vec<u8>,
}

#[uniffi::export]
impl BundledStack {
	/// The services and contracts the host's own features use for this
	/// launch.
	///
	/// They are those of the copy a runtime built on this stack and
	/// `database_directory` starts with: the bundled copy, or a newer one the
	/// core stored in that directory. What that copy lacks comes from the
	/// bundled copy: the DUB together with its TURN issuer, the dotNS content
	/// resolver together with its registry, and the IPFS gateway and the
	/// Coinage instance each on their own. The `AccountDataStore` contract is
	/// never taken from it. When the database does not open, all of them come
	/// from the bundled copy, and building the runtime fails too. A host reads
	/// them before it builds the runtime and keeps them until it is restarted:
	/// a newer copy that names others sets
	/// [`StackStatus::restart_required`](crate::platform::StackStatus::restart_required).
	///
	/// Blocks the calling thread while it opens the database, which creates
	/// it and applies pending migrations, and reads the stored copy. Fails
	/// with `Invalid` when the config or the bundled copy is refused, or when
	/// neither copy names a service the host needs.
	pub fn launch_services(
		&self,
		database_directory: String,
	) -> Result<StackServices, NativeRuntimeConfigError> {
		let started_from = match open_core_db(Path::new(&database_directory)) {
			Ok(core_db) => Some(self.load(core_db)?.descriptor()),
			Err(error) => {
				tracing::warn!("taking the host's services from the bundled stack: {error}");
				None
			},
		};
		self.services_for_launch(started_from.as_ref())
	}
}

impl BundledStack {
	/// Starts this stack from the newer copy `core_db` holds, or else from the
	/// bundled one.
	///
	/// Blocks the calling thread while it reads `core_db`. Fails with
	/// `Invalid` when the build config or the bundled copy is refused.
	pub fn load(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let stack_refresh = futures::executor::block_on(StackRefresh::load(
			config.pointer().clone(),
			&self.descriptor,
			config.reserved_values().clone(),
			Box::new(core_db),
			Arc::new(RealTimer),
			Box::new(SystemClock),
		))?;
		Ok(stack_refresh)
	}

	/// Whether `launch_services` are the services a host launches with when
	/// its runtime runs `stack_refresh`.
	///
	/// Fails as [`Self::launch_services`] does when neither that copy nor the
	/// bundled one names a service the host needs.
	pub fn gives_launch_services(
		&self,
		stack_refresh: &StackRefresh,
		launch_services: &StackServices,
	) -> Result<bool, NativeRuntimeConfigError> {
		let services = self.services_for_launch(Some(&stack_refresh.descriptor()))?;
		Ok(services == *launch_services)
	}

	/// The services a host launches with when its runtime starts from
	/// `started_from`, or from the bundled copy when `None`.
	fn services_for_launch(
		&self,
		started_from: Option<&Descriptor>,
	) -> Result<StackServices, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let bundled = NamedServices::from(&StackRefresh::bundled_descriptor(
			config.pointer().clone(),
			&self.descriptor,
			config.reserved_values().clone(),
			&SystemClock,
		)?);
		let started_from = started_from.map(NamedServices::from);
		Ok(started_from.as_ref().unwrap_or(&bundled).for_launch(&bundled)?)
	}
}

/// Opens the core database in `directory`, creating it and applying pending
/// migrations.
///
/// Blocks the calling thread. Fails with `DatabaseUnavailable`, naming the
/// directory, when the database does not open.
pub fn open_core_db(directory: &Path) -> Result<Db, NativeRuntimeConfigError> {
	futures::executor::block_on(Db::open(core_db_config(directory)))
		.map_err(|error| NativeRuntimeConfigError::database_unavailable(directory, error))
}

/// Trusted identity attached by a native host to one executable connection.
#[derive(Clone, uniffi::Record)]
pub struct ProductExecutionConfig {
	/// Canonical product identifier used for policy, storage, and derivation.
	pub product_id: ProductId,
	/// Trusted executable kind selected before product code starts.
	pub execution_kind: ExecutableKind,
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
	/// The services the host's own features run with.
	pub launch_services: Option<StackServices>,
	/// Directory the core database lives in.
	pub database_directory: PathBuf,
}

/// Why a native runtime or product configuration was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum NativeRuntimeConfigError {
	/// A configuration field is invalid; `reason` names the field and value.
	#[error("{reason}")]
	Invalid {
		/// Which field was refused, and why.
		reason: String,
	},
	/// The core runtime's worker threads could not be started.
	#[error("core runtime unavailable: {reason}")]
	RuntimeUnavailable {
		/// Why the runtime failed to start.
		reason: String,
	},
	/// The core database could not be opened in `database_directory`.
	#[error("core database unavailable: {reason}")]
	DatabaseUnavailable {
		/// Which directory, and why opening it failed.
		reason: String,
	},
	/// Local signing-host session activation failed.
	#[error("failed to activate local signing session: {reason}")]
	LocalSessionActivation {
		/// Activation failure reason.
		reason: String,
	},
	/// The device encryption key the host handed over could not be stored.
	#[error("failed to adopt the device encryption key: {reason}")]
	DeviceEncryptionKeyAdoption {
		/// Why storing the key failed.
		reason: String,
	},
}

impl NativeRuntimeConfigError {
	/// The core database in `directory` failed to open with `error`.
	pub fn database_unavailable(directory: &Path, error: DbError) -> Self {
		Self::DatabaseUnavailable { reason: format!("{}: {error}", directory.display()) }
	}
}

impl From<RuntimeConfigValidationError> for NativeRuntimeConfigError {
	fn from(err: RuntimeConfigValidationError) -> Self {
		Self::Invalid { reason: err.to_string() }
	}
}

impl From<StackError> for NativeRuntimeConfigError {
	fn from(err: StackError) -> Self {
		Self::Invalid { reason: err.to_string() }
	}
}

impl From<BuildConfigError> for NativeRuntimeConfigError {
	fn from(err: BuildConfigError) -> Self {
		Self::Invalid { reason: err.to_string() }
	}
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
			launch_services: config.launch_services,
			database_directory: PathBuf::from(config.database_directory),
		})
	}
}

impl From<&ProductContext> for ProductExecutionConfig {
	fn from(product: &ProductContext) -> Self {
		Self { product_id: product.product_id.clone(), execution_kind: product.execution_kind }
	}
}
