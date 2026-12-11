use std::{
	path::{Path, PathBuf},
	sync::Arc,
};

use super::{callbacks::NativeDubCheckCallbacks, platform::DubCheckCallbackHost};
use crate::{
	platform::{
		BuildConfig, BuildConfigError, DubCheckError, ExecutableKind, HostIdentity, HostInfo,
		PlatformInfo, ProductContext, ProductId, RuntimeConfigValidationError, StackError,
		StackRefresh, StackServices,
	},
	stack,
	store::{Db, DbError, core_db_config},
	time::{RealTimer, SystemClock},
};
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
	/// The chains, services and contracts the host's own features run with,
	/// as [`BundledStack::launch_services`] gave them. Whenever the copy the
	/// next start reads gives others,
	/// [`StackStatus::restart_required`](crate::platform::StackStatus::restart_required)
	/// is set. That happens, for example, when an earlier runtime in the same
	/// process stored a newer copy after the host read them, or when the core
	/// stores a newer copy that moves a chain's endpoints, or adds, drops or
	/// restarts a chain other than the relay, Asset Hub, People and Bulletin.
	/// `None` for a host whose features read none.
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
	/// The bundled descriptor's bytes, as served. When the config's link
	/// carries a key, they are a signed envelope that verifies under it.
	pub descriptor: Vec<u8>,
}

#[uniffi::export]
impl BundledStack {
	/// The [`StackServices`] the host's own features use for this launch,
	/// their chains included.
	///
	/// They come from the copy a runtime built on this stack and
	/// `database_directory` starts with: the bundled copy, or a newer one the
	/// core stored in that directory. When the database does not open, they
	/// come from the bundled copy, and building the runtime fails too. A host
	/// reads them before it builds the runtime, keeps them until it restarts,
	/// and passes them to each runtime as
	/// [`HostRuntimeConfig::launch_services`].
	///
	/// Blocks the calling thread while it opens the database, which creates
	/// it and applies pending migrations, and reads the stored copy. Fails
	/// with `Invalid` when the config or the bundled copy is refused, or when
	/// neither copy names a service the host needs.
	pub fn launch_services(
		&self,
		database_directory: String,
	) -> Result<StackServices, NativeRuntimeConfigError> {
		use crate::platform::StackRecords;

		let core_db = open_core_db(Path::new(&database_directory))
			.inspect_err(|error| {
				tracing::warn!("taking the host's services from the bundled stack: {error}");
			})
			.ok();
		let config = BuildConfig::parse(&self.config)?;
		let services = futures::executor::block_on(StackRefresh::launch_services_on(
			config.pointer().clone(),
			&self.descriptor,
			config.reserved_values().clone(),
			core_db.as_ref().map(|core_db| core_db as &dyn StackRecords),
			&RealTimer,
			&SystemClock,
		))?;
		Ok(services)
	}
}

/// Checks the DUB of `services`, which the host's own features took at
/// launch, before a username claim, and returns the attester the claim names.
/// A host claims usernames before it builds a runtime, so it runs the check
/// itself, through `callbacks`, on `stack` as the core database in
/// `database_directory` holds it.
///
/// When People cannot be read, or holds attestations for the DUB's attester,
/// the claim goes ahead and People decides. When it holds none, the core
/// fetches the descriptor of `stack`, and stores a newer copy, before it
/// refuses. People's answer counts only when the chain `callbacks` reads is
/// the People chain of `services` or of the copy the next start reads. Fails
/// with [`DubCheckError::RestartRequired`] when that copy names another DUB
/// than `services`, or another People chain than the one that answered, and
/// with [`DubCheckError::OutOfService`] otherwise.
///
/// When the DUB cannot be asked or names no attester, the core fetches the
/// descriptor too. It then fails with [`DubCheckError::RestartRequired`] when
/// the copy the next start reads names another DUB, and with
/// [`DubCheckError::Unreachable`] otherwise.
///
/// Answers within 30 seconds of asking the DUB. The DUB and People have the
/// first 20 of them, and the descriptor fetch keeps the last 10. When the
/// database does not open, or the stack does not load from it, nothing is
/// fetched and only the People chain of `services` counts.
// Not a `BundledStack` method: a record method that takes a foreign trait
// drops the record's `Equatable` and `Hashable` conformance in Swift.
#[uniffi::export]
pub async fn check_stack_dub_for_claim(
	stack: BundledStack,
	database_directory: String,
	services: StackServices,
	callbacks: Arc<dyn NativeDubCheckCallbacks>,
) -> Result<Bytes32, DubCheckError> {
	let host = DubCheckCallbackHost { callbacks };
	let directory = Path::new(&database_directory);
	let refresh = match Db::open(core_db_config(directory)).await {
		Ok(core_db) => stack.start_on(core_db).await,
		Err(error) => Err(NativeRuntimeConfigError::database_unavailable(directory, error)),
	};
	let refresh = refresh
		.inspect_err(|error| {
			tracing::warn!("checking the DUB without a fetch of the stack: {error}")
		})
		.ok();
	stack::check_dub_for_claim(&services, refresh.as_ref(), &host, &host, &RealTimer).await
}

impl BundledStack {
	/// Starts this stack from the newer copy `core_db` holds, or else from the
	/// bundled one.
	///
	/// Blocks the calling thread while it reads `core_db`. Fails with
	/// `Invalid` when the build config or the bundled copy is refused.
	pub fn load(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		futures::executor::block_on(self.start_on(core_db))
	}

	/// [`Self::load`] without blocking.
	async fn start_on(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let stack_refresh = StackRefresh::load(
			config.pointer().clone(),
			&self.descriptor,
			config.reserved_values().clone(),
			Box::new(core_db),
			Arc::new(RealTimer),
			Box::new(SystemClock),
		)
		.await?;
		Ok(stack_refresh)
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
