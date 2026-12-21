use std::{
	collections::BTreeMap,
	path::{Path, PathBuf},
	sync::Arc,
};

use trinity_stack::Pointer;

use super::{
	callbacks::{NativeDubCheckCallbacks, NativeStackFetcher},
	platform::{DubCheckCallbackHost, StackFetcherHost},
};
use crate::{
	platform::{
		BuildConfig, BuildConfigError, DubCheckError, ExecutableKind, HostChain, HostIdentity,
		HostInfo, PlatformInfo, ProductContext, ProductId, RuntimeConfigValidationError,
		StackError, StackImport, StackRefresh, StackServices,
	},
	stack,
	store::{Db, DbError, core_db_config},
	time::{RealTimer, SystemClock},
};
use truapi::{
	Bytes32,
	latest::{ChainIdentifier, HostPlatform},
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
	/// The stack the host runs: the bundled one, or the one the person
	/// imported. Every chain the core uses, the network `get_chain_info`
	/// reports and the TLD the wallet's identities derive under come from it.
	/// `database_directory` is that stack's own.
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
	/// from [`BundledStack::launch_services`]. While the copy the next start
	/// reads gives others,
	/// [`StackStatus::restart_required`](crate::platform::StackStatus::restart_required)
	/// is set. `None` for a host that reads none.
	#[uniffi(default)]
	pub launch_services: Option<StackServices>,
}

/// The stack a host runs: the bytes of its build config and of the
/// descriptor copy the config names, as the build ships them, and the link
/// of a stack the person imported, when they picked one. The core reads the
/// bundled stack's link, the build's policy on reserved values, whether it
/// accepts imports and the ids its apps keep the stack's chains under from
/// the config, as
/// [`BuildConfig::parse`](crate::platform::BuildConfig::parse) describes.
#[derive(Clone, uniffi::Record)]
pub struct BundledStack {
	/// The build config's bytes, a `*.build.json` file.
	pub config: Vec<u8>,
	/// The bundled descriptor's bytes, as served. When the config's link
	/// carries a key, they are a signed envelope that verifies under it.
	pub descriptor: Vec<u8>,
	/// The link of the stack the person imported, which [`import_stack`]
	/// imported, or `None` to run the bundled stack. A link to the build's
	/// own stack runs the bundled stack too. Every entry point that takes
	/// this value refuses another stack's link in a build that does not
	/// accept imports.
	#[uniffi(default)]
	pub imported: Option<String>,
}

#[uniffi::export]
impl BundledStack {
	/// The [`StackServices`] the host's own features use for this launch,
	/// their chains included.
	///
	/// They come from the copy a runtime on `database_directory` would start
	/// from. For the bundled stack that is the bundled copy when the database
	/// does not open or the host has no `database_directory`. For an imported
	/// stack it is the copy [`import_stack`] stored there, and nothing else. A
	/// host reads them once and passes them to each runtime as
	/// [`HostRuntimeConfig::launch_services`].
	///
	/// Blocks while it opens the database. Fails with `Invalid` when the config
	/// or the bundled copy is refused, when neither copy names a service the
	/// host needs, or when an imported stack has no stored copy, and with
	/// `DatabaseUnavailable` when an imported stack's database does not open.
	pub fn launch_services(
		&self,
		database_directory: Option<String>,
	) -> Result<StackServices, NativeRuntimeConfigError> {
		use crate::platform::StackRecords;

		let config = BuildConfig::parse(&self.config)?;
		if let Some(pointer) = self.imported_pointer(&config)? {
			let directory = imported_stack_directory(database_directory)?;
			let records = Box::new(open_core_db(Path::new(&directory))?);
			let refresh = futures::executor::block_on(config.open_imported(pointer, records))?;
			return Ok(refresh.next_start_services()?);
		}
		let core_db = database_directory.and_then(|directory| {
			open_core_db(Path::new(&directory))
				.inspect_err(|error| {
					tracing::warn!("taking the host's services from the bundled stack: {error}");
				})
				.ok()
		});
		let services = futures::executor::block_on(StackRefresh::launch_services_on(
			config.pointer().clone(),
			&self.descriptor,
			config.reserved_values().clone(),
			config.app_ids().clone(),
			core_db.as_ref().map(|core_db| core_db as &dyn StackRecords),
			&RealTimer,
			&SystemClock,
		))?;
		Ok(services)
	}

	/// The id the host's apps keep the stack's chain in `role` under, as
	/// [`HostChain::chain_id`] gives it: the build config's `chainIds` entry
	/// for the bundled stack, such as `release-people` for `People`, and the
	/// stack's id and the role joined by `/` for an imported stack, which
	/// has no `chainIds`. It holds for every copy of the stack, so a host can
	/// read it before it reads the launch services.
	///
	/// Fails with `Invalid` when the config or the imported link is refused.
	pub fn chain_id(&self, role: ChainIdentifier) -> Result<String, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let role: &str = role.into();
		Ok(match self.imported_pointer(&config)? {
			Some(pointer) => HostChain::chain_id_of(&pointer.stack_id(), role, &BTreeMap::new()),
			None => {
				let stack_id = config.pointer().stack_id();
				HostChain::chain_id_of(&stack_id, role, config.app_ids().chains())
			},
		})
	}

	/// The name a host keeps this stack's core storage, product storage,
	/// encrypted store and core database apart under, such as the name of a
	/// directory, as [`stack_storage_name`](crate::platform::stack_storage_name)
	/// gives it. `None` for the bundled stack, whose data stays where the host
	/// has always kept it.
	///
	/// A host reads it before [`import_stack`], to pick the database
	/// directory it passes there.
	///
	/// Fails with `Invalid` when the config or the imported link is refused.
	pub fn storage_name(&self) -> Result<Option<String>, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let pointer = self.imported_pointer(&config)?;
		Ok(pointer.map(|pointer| stack::stack_storage_name(&pointer.stack_id())))
	}
}

/// Imports the stack `stack.imported` links to, before a host first runs it,
/// and returns what the host shows the person before it does.
///
/// A link to the build's own stack returns [`StackImport::Bundled`] and
/// touches nothing: the host runs the bundled stack. Any other link fetches
/// the descriptor through `fetcher`, unless the core database in
/// `database_directory` already holds a copy, checks it, and stores it
/// there. The directory is the one the host picked for this stack with
/// [`BundledStack::storage_name`]. Later starts take `stack` with the same
/// link and open the stored copy, and the runtime keeps it current as it
/// does every stack.
///
/// Fails with `Invalid` when `stack` has no imported link, when the config or
/// the bundled copy is refused, when the build does not accept imports, when
/// the stack is unreachable or its descriptor is refused, when it names a
/// reserved value, or when it lacks a service the host's own features need,
/// so the app could not launch on it. Fails with `DatabaseUnavailable` when
/// the database does not open. A refused import stores nothing.
#[uniffi::export]
pub async fn import_stack(
	stack: BundledStack,
	database_directory: String,
	fetcher: Arc<dyn NativeStackFetcher>,
) -> Result<StackImport, NativeRuntimeConfigError> {
	let config = BuildConfig::parse(&stack.config)?;
	let Some(link) = stack.imported.as_deref() else {
		return Err(NativeRuntimeConfigError::Invalid {
			reason: "the stack names no imported link".to_owned(),
		});
	};
	let Some(pointer) = config.imported_pointer(link)? else {
		return Ok(StackImport::Bundled);
	};
	let directory = Path::new(&database_directory);
	let core_db = Db::open(core_db_config(directory))
		.await
		.map_err(|error| NativeRuntimeConfigError::database_unavailable(directory, error))?;
	let fetcher = StackFetcherHost { fetcher };
	let launches = |refresh: &StackRefresh| refresh.next_start_services().map(drop);
	let prompt = config
		.import(&stack.descriptor, pointer, Box::new(core_db), &fetcher, &launches)
		.await?;
	Ok(StackImport::Imported { prompt })
}

/// Checks the DUB of `services`, which the host's own features took at launch,
/// and returns the attester a username claim names. Hosts claim usernames
/// before they build a runtime, and call this first. It asks the DUB and reads
/// People through `callbacks`, and may fetch the stack's descriptor there too,
/// storing a newer copy in the core database in `database_directory`.
///
/// Returns within 30 seconds of asking the DUB. A [`DubCheckError`] says why
/// the claim should stop. When the database doesn't open or the stack doesn't
/// load from it, nothing is fetched. `check_dub_for_claim` in
/// `stack/claim_check.rs` describes the check.
///
/// This is a free function so that `BundledStack` stays `Equatable` and
/// `Hashable` in Swift. A record method that takes a foreign trait drops both.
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
	/// Starts this stack from `core_db`: the bundled stack from the newer copy
	/// there, or else from the bundled one, and an imported stack from the
	/// copy [`import_stack`] stored there.
	///
	/// Blocks while it reads `core_db`. Fails with `Invalid` when the build
	/// config, the bundled copy or the imported link is refused, or when an
	/// imported stack has no stored copy.
	pub fn load(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		futures::executor::block_on(self.start_on(core_db))
	}

	/// [`Self::load`] without blocking.
	async fn start_on(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		if let Some(pointer) = self.imported_pointer(&config)? {
			return Ok(config.open_imported(pointer, Box::new(core_db)).await?);
		}
		let stack_refresh = StackRefresh::load(
			config.pointer().clone(),
			&self.descriptor,
			config.reserved_values().clone(),
			config.app_ids().clone(),
			Box::new(core_db),
			Arc::new(RealTimer),
			Box::new(SystemClock),
		)
		.await?;
		Ok(stack_refresh)
	}

	/// The pointer of the imported stack this value runs, or `None` when it
	/// runs the bundled stack, as [`BuildConfig::imported_pointer`] decides.
	pub fn imported_pointer(
		&self,
		config: &BuildConfig,
	) -> Result<Option<Pointer>, NativeRuntimeConfigError> {
		let Some(link) = self.imported.as_deref() else { return Ok(None) };
		Ok(config.imported_pointer(link)?)
	}
}

/// The database directory of an imported stack, which opens only from the
/// copy stored there.
///
/// Fails with `Invalid` when the host gave none.
pub fn imported_stack_directory(
	database_directory: Option<String>,
) -> Result<String, NativeRuntimeConfigError> {
	database_directory.ok_or_else(|| NativeRuntimeConfigError::Invalid {
		reason: "an imported stack opens from its database directory, and none was given"
			.to_owned(),
	})
}

/// Opens the core database in `directory`, creating it and running pending
/// migrations.
///
/// Blocks the calling thread. Fails with `DatabaseUnavailable`, naming the
/// directory.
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
	/// The stack the host runs. The runtime resolves it when it is built,
	/// and refreshes it while it runs.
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
