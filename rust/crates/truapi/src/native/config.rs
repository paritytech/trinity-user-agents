use std::{
	collections::HashMap,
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
		BuildConfig, BuildConfigError, DubCheckError, ExecutableKind, HostIdentity, HostInfo,
		PlatformInfo, ProductContext, ProductId, RuntimeConfigValidationError, StackError,
		StackImport, StackImportError, StackRefresh, StackServices,
	},
	stack::{self, AppIds, BundledChainFacts, ChainFacts},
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
	/// The chains, payment asset, services and contracts the host's own
	/// features run with, from [`BundledStack::launch_services`]. While the
	/// copy the next start reads gives others,
	/// [`StackStatus::restart_required`](crate::platform::StackStatus::restart_required)
	/// is set. `None` for a host that reads none.
	#[uniffi(default)]
	pub launch_services: Option<StackServices>,
}

/// The stack a host runs: the bytes of its build config and of the
/// descriptor copy the config names, as the build ships them, and the link
/// of a stack the person imported, when they picked one. The core reads the
/// bundled stack's link, the build's policy on reserved values, whether it
/// accepts imports and the ids its apps keep the stack's chains and payment
/// asset under from the config, as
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
	/// is refused. For the bundled stack it also fails with `Invalid` when the
	/// bundled copy is refused or neither copy names a service the host
	/// needs. For an imported stack, whose start never reads the bundled copy,
	/// it fails with `ImportsNotAccepted` when the build does not accept
	/// imports, with `NotImported` when no copy is stored, with
	/// `DatabaseUnavailable` when the database does not open or its record
	/// cannot be read, and with `Invalid` when the link does not read, when the
	/// host gives no `database_directory` or when the stored copy lacks a
	/// service.
	pub fn launch_services(
		&self,
		database_directory: Option<String>,
	) -> Result<StackServices, NativeRuntimeConfigError> {
		use crate::platform::StackRecords;

		let config = BuildConfig::parse(&self.config)?;
		if let Some(pointer) = config.imported_pointer(self.imported.as_deref())? {
			return Ok(open_imported(&config, pointer, database_directory)?.next_start_services()?);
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
	/// [`HostChain::chain_id`](crate::platform::HostChain::chain_id) gives
	/// it. For the bundled stack that is the build config's `chainIds` entry,
	/// such as `release-people` for `People`, or else `<stack id>/<role>`. An
	/// imported stack has no `chainIds`, and its stack id may be a URL, so its
	/// ids are [`stack_storage_name`](crate::platform::stack_storage_name) of
	/// its stack id, a NUL and the role, safe in a file name. The id holds for
	/// every copy of the stack, so a host can read it before it reads the
	/// launch services.
	///
	/// Fails with `Invalid` when the config is refused or the imported link
	/// does not read, and with `ImportsNotAccepted` when the build does not
	/// accept imports.
	pub fn chain_id(&self, role: ChainIdentifier) -> Result<String, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let role: &str = role.into();
		Ok(match config.imported_pointer(self.imported.as_deref())? {
			Some(pointer) => AppIds::for_imports().chain_id(&pointer.stack_id(), role),
			None => config.app_ids().chain_id(&config.pointer().stack_id(), role),
		})
	}

	/// The name a host keeps this stack's core storage, product storage,
	/// encrypted store and core database apart under, such as the name of a
	/// directory, as [`stack_storage_name`](crate::platform::stack_storage_name)
	/// gives it. `None` for the bundled stack, whose data stays where the host
	/// has always kept it.
	///
	/// A host reads it before [`import_stack`], to create the database
	/// directory it passes there, and to find the storage it deletes when the
	/// person declines a stack they never confirmed, as [`StackImport`]
	/// describes. It depends on the link alone, so it still names that
	/// storage in a build that no longer accepts imports.
	///
	/// Fails with `Invalid` when the config is refused or the imported link is
	/// not a stack link.
	pub fn storage_name(&self) -> Result<Option<String>, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let pointer = config.other_stack_pointer(self.imported.as_deref())?;
		Ok(pointer.map(|pointer| stack::stack_storage_name(&pointer.stack_id())))
	}
}

/// Imports the stack `stack.imported` links to, before a host first runs it,
/// and returns what the host shows the person before it does.
///
/// A link to the build's own stack, or no link, returns
/// [`StackImport::Bundled`] and touches nothing: the host runs the bundled
/// stack. For any other link the core fetches the descriptor through
/// `fetcher`, checks it and stores it in the core database in
/// `database_directory`. When that database already holds a copy, the core
/// checks it again, and fetches the descriptor again only if it would refuse
/// that copy, in case the publisher has renewed the stack. Later starts take
/// `stack` with the same link and open the stored copy, and the runtime keeps
/// it current as it does every stack.
///
/// The host creates `database_directory` first, under the name
/// [`BundledStack::storage_name`] gives. Without it the import fails with
/// `StorageUnavailable`.
///
/// The stack is refused when the core could not run it, when it is past its
/// `expiresAt`, and when it lacks a service the host's own features need,
/// so the app could not launch on it. A refused import stores no record,
/// though the database it opened stays in `database_directory`. When the
/// person declines a stack they never confirmed, the host deletes that
/// directory, as [`StackImport`] describes.
///
/// Fails with the [`StackImportError`] that says why.
#[uniffi::export]
pub async fn import_stack(
	stack: BundledStack,
	database_directory: String,
	fetcher: Arc<dyn NativeStackFetcher>,
) -> Result<StackImport, StackImportError> {
	let config = BuildConfig::parse(&stack.config)
		.map_err(|error| StackImportError::Invalid { reason: error.to_string() })?;
	let Some(pointer) = config.imported_pointer(stack.imported.as_deref())? else {
		return Ok(StackImport::Bundled);
	};
	let core_db = open_core_db_in(Path::new(&database_directory))
		.await
		.map_err(|error| StackImportError::StorageUnavailable { reason: error.to_string() })?;
	let prompt = config
		.import(&stack.descriptor, pointer, &core_db, &StackFetcherHost { fetcher })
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
	let refresh = async {
		let core_db = open_core_db_in(Path::new(&database_directory)).await?;
		stack.start_on(core_db).await
	};
	let refresh = refresh.await;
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
	/// config is refused, for the bundled stack when the bundled copy is
	/// refused, and for an imported stack, whose start never reads the
	/// bundled copy, when its link does not read. An imported stack also fails
	/// with `ImportsNotAccepted` when the build does not accept imports, with
	/// `NotImported` when no copy is stored and with `DatabaseUnavailable` when
	/// its record cannot be read.
	pub fn load(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		futures::executor::block_on(self.start_on(core_db))
	}

	/// [`Self::load`] without blocking.
	async fn start_on(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		if let Some(pointer) = config.imported_pointer(self.imported.as_deref())? {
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
}

#[uniffi::export]
impl StackServices {
	/// What the stack's chains say of themselves, by
	/// [`HostChain::chain_id`].
	///
	/// It is what the core last read from the chains and keeps in the core
	/// database in `database_directory`, leaving out facts read before a chain
	/// restarted from genesis or its stack started a new generation. A fact the
	/// database does not hold, because the core has not read it yet or the
	/// chain gave none, comes from `bundled`, the file `truapi-host stack
	/// chain-facts` wrote for the build config this build ships. A chain
	/// neither says anything of has no entry.
	/// [`NativeStackCallbacks::chain_facts_changed`] tells the host when the
	/// result changes.
	///
	/// Blocks while it opens and reads the database. Fails with
	/// `DatabaseUnavailable` when it cannot, and with `Invalid` when `bundled`
	/// is not such a file.
	///
	/// [`HostChain::chain_id`]: crate::stack::HostChain::chain_id
	/// [`NativeStackCallbacks::chain_facts_changed`]: super::NativeStackCallbacks::chain_facts_changed
	pub fn chain_facts(
		&self,
		database_directory: String,
		bundled: Option<Vec<u8>>,
	) -> Result<HashMap<String, ChainFacts>, NativeRuntimeConfigError> {
		let bundled =
			bundled
				.map(|file| BundledChainFacts::parse(&file))
				.transpose()
				.map_err(|error| NativeRuntimeConfigError::Invalid {
					reason: format!("the bundled chain facts: {error}"),
				})?;
		let directory = Path::new(&database_directory);
		let db = open_core_db(directory)?;
		futures::executor::block_on(self.known_chain_facts(&db, bundled.as_ref()))
			.map_err(|error| NativeRuntimeConfigError::database_unavailable(directory, error))
	}
}

/// Opens the imported stack at `pointer` from the copy [`import_stack`] stored
/// in `database_directory`.
///
/// Blocks while it reads the database. Fails with `Invalid` when the host gave
/// no directory, with `NotImported` when no copy is stored there, and with
/// `DatabaseUnavailable` when the database does not open or its record cannot
/// be read.
pub fn open_imported(
	config: &BuildConfig,
	pointer: Pointer,
	database_directory: Option<String>,
) -> Result<StackRefresh, NativeRuntimeConfigError> {
	let directory = database_directory.ok_or_else(|| NativeRuntimeConfigError::Invalid {
		reason: "an imported stack opens from its database directory, and none was given"
			.to_owned(),
	})?;
	let records = Box::new(open_core_db(Path::new(&directory))?);
	Ok(futures::executor::block_on(config.open_imported(pointer, records))?)
}

/// Opens the core database in `directory`, creating it and running pending
/// migrations.
///
/// Blocks the calling thread. Fails with `DatabaseUnavailable`, naming the
/// directory.
pub fn open_core_db(directory: &Path) -> Result<Db, NativeRuntimeConfigError> {
	futures::executor::block_on(open_core_db_in(directory))
}

/// [`open_core_db`] without blocking.
async fn open_core_db_in(directory: &Path) -> Result<Db, NativeRuntimeConfigError> {
	Db::open(core_db_config(directory))
		.await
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
	/// The core database in `database_directory` could not be opened, or what
	/// the core keeps in it could not be read.
	#[error("core database unavailable: {reason}")]
	DatabaseUnavailable {
		/// What could not be opened or read, and why.
		reason: String,
	},
	/// The imported stack has no stored copy the core can run. The host calls
	/// [`import_stack`] before it starts the stack.
	#[error("the imported stack has no stored copy the core can run; import it first")]
	NotImported,
	/// `imported` names another stack than the build's own, and the build does
	/// not accept imported stacks, as after an update that stopped accepting
	/// them. The host runs the bundled stack instead.
	#[error("this build does not accept imported stacks")]
	ImportsNotAccepted,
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
	/// The core database in `directory` failed with `error`.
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
		match err {
			StackError::RecordUnreadable { .. } => {
				Self::DatabaseUnavailable { reason: err.to_string() }
			},
			StackError::NotImported => Self::NotImported,
			StackError::ImportsNotAccepted => Self::ImportsNotAccepted,
			StackError::Pointer(_) |
			StackError::Unsigned |
			StackError::Unreachable { .. } |
			StackError::Descriptor(_) |
			StackError::MissingChain { .. } |
			StackError::ZeroGenesis { .. } |
			StackError::EmptyIdentity { .. } |
			StackError::InvalidTld { .. } |
			StackError::TakenTld { .. } |
			StackError::AllowedWithExtras |
			StackError::UnsupportedReservedTld { .. } |
			StackError::ReservedTld { .. } |
			StackError::ReservedGenesis { .. } |
			StackError::PinnedFieldChanged { .. } |
			StackError::MissingService { .. } => Self::Invalid { reason: err.to_string() },
		}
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
