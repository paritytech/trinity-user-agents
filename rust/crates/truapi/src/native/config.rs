use std::{
	collections::HashMap,
	path::{Path, PathBuf},
	sync::Arc,
};

use trinity_stack::Pointer;

use super::{
	callbacks::NativeStackFetcher, executor::shared_native_executor, platform::StackFetcherHost,
};
use crate::{
	installation::InstallationStatus,
	platform::{
		BuildConfig, BuildConfigError, ExecutableKind, HostIdentity, HostInfo, PlatformInfo,
		ProductContext, ProductId, RuntimeConfigValidationError, StackError, StackImport,
		StackImportError, StackRefresh, StackServices,
	},
	stack::{self, ChainFacts, StackChainFacts},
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
	/// The stack the host runs, bundled or imported. Every chain the core uses,
	/// the network `get_chain_info` reports and the TLD the wallet's identities
	/// derive under come from it. `database_directory` is that stack's own.
	pub stack: BundledStack,
	/// Existing, writable directory for core-owned databases, kept out of
	/// device backups. The runtime opens its database there at startup.
	pub database_directory: String,
	/// Whether this phone is the user's active installation. Pass the status
	/// the host last saved, or `Unknown` if it saved none. Report later changes
	/// with
	/// [`NativeTrUApiHostRuntime::notify_installation_status_changed`](super::NativeTrUApiHostRuntime::notify_installation_status_changed).
	pub installation_status: InstallationStatus,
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
	/// features run with, from [`BundledStack::launch_services`]. Once the core
	/// holds a copy they no longer fit,
	/// [`StackStatus::restart_required`](crate::platform::StackStatus::restart_required)
	/// is set. `None` for a host that reads none.
	#[uniffi(default)]
	pub launch_services: Option<StackServices>,
}

/// The stack a host runs: the bundled one, or one the person imported.
///
/// `config` and `descriptor` hold the bytes of files the build ships.
/// [`BuildConfig`](crate::platform::BuildConfig) says what the config holds.
#[derive(Clone, uniffi::Record)]
pub struct BundledStack {
	/// The build config's bytes, a `*.build.json` file.
	pub config: Vec<u8>,
	/// The bundled descriptor's bytes, as served. When the config's link
	/// carries a key, they are a signed envelope that verifies under it.
	pub descriptor: Vec<u8>,
	/// The link of a stack the person imported with [`Self::import_stack`],
	/// or `None` to run the bundled stack.
	///
	/// A link to the build's own stack runs the bundled stack too. Only a build
	/// that accepts imports runs another stack.
	#[uniffi(default)]
	pub imported: Option<String>,
}

/// What [`BundledStack::parse`] reads.
pub struct ParsedStack {
	/// The build config.
	pub config: BuildConfig,
	/// The pointer of the stack the person imported, or `None` to run the
	/// build's own.
	pub imported: Option<Pointer>,
}

#[uniffi::export]
impl BundledStack {
	/// The [`StackServices`] the host's own features use for this launch.
	///
	/// They include the stack's chains. A host reads them once and passes them
	/// to each runtime as [`HostRuntimeConfig::launch_services`].
	///
	/// They come from the copy a runtime on `database_directory` would start
	/// from. If the host has no such directory or the database does not open,
	/// the bundled stack uses its bundled copy and an imported stack fails.
	/// Blocks while it opens the database.
	///
	/// Fails with `Invalid` when the build config, the link or the stack's copy
	/// is refused or a service the host needs is missing, or for an imported
	/// stack the payment asset. An imported stack can also fail with
	/// `ImportsNotAccepted` or `NotImported`, or with `DatabaseUnavailable` when
	/// it has no `database_directory` or its database cannot be read.
	pub fn launch_services(
		&self,
		database_directory: Option<String>,
	) -> Result<StackServices, NativeRuntimeConfigError> {
		use crate::platform::StackRecords;

		let ParsedStack { config, imported } = self.parse()?;
		if let Some(pointer) = imported {
			return Ok(open_imported(&config, pointer, database_directory)?.launch_services()?);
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
			config.payment_asset_ids().clone(),
			core_db.as_ref().map(|core_db| core_db as &dyn StackRecords),
			&RealTimer,
			&SystemClock,
		))?;
		Ok(services)
	}

	/// The name a host keeps this stack's data under, `None` when bundled.
	///
	/// The host keeps an imported stack's core database and the data of its own
	/// features under it, for instance in a directory of that name. The core
	/// puts it before the keys it gives the host's storage callbacks. A build
	/// that no longer accepts imports still gives it, so the host can find that
	/// data.
	///
	/// Fails with `Invalid` when the build config is refused or the imported
	/// link is not a stack link.
	pub fn storage_name(&self) -> Result<Option<String>, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let pointer = config.other_stack_pointer(self.imported.as_deref())?;
		Ok(pointer.map(|pointer| stack::stack_storage_name(&pointer.stack_id())))
	}

	/// Whether `link` names this stack, at the URL the core has for it.
	///
	/// `false` for a signed stack that `link` gives another URL. "Importing a
	/// stack again" in `RUNTIME.md` says what a host does with such a link. The
	/// build's own stack always keeps the URL in the build config, so any link
	/// that names it gives `true`.
	///
	/// Fails with `Invalid` when the build config is refused, or when `link` or
	/// the imported link is not a stack link.
	pub fn is_at(&self, link: String) -> Result<bool, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let running = config.other_stack_pointer(self.imported.as_deref())?;
		let linked = config.other_stack_pointer(Some(&link))?;
		Ok(match (running, linked) {
			(Some(running), Some(linked)) => {
				let moved = running.key().is_some() && running.url() != linked.url();
				running.same_stack(&linked) && !moved
			},
			(None, None) => true,
			(Some(_), None) | (None, Some(_)) => false,
		})
	}

	/// Imports the stack [`Self::imported`] links to, before its first run.
	///
	/// Stores the descriptor in the core database in `database_directory`, with
	/// what the chains an app needs say of themselves for
	/// [`StackServices::chain_facts`], and returns what the host shows the
	/// person. [`BuildConfig::import_with_chain_facts`] says when it fetches
	/// the descriptor through `fetcher` and when it refuses the stack.
	/// "Reading the chains during a native import" in `RUNTIME.md` says which
	/// chains it reads and when, and how long it waits for them. The core dials
	/// them itself. A link to the build's own stack, or no link, returns
	/// [`StackImport::Bundled`] and touches nothing.
	///
	/// The host creates `database_directory` first. "Importing a stack" in
	/// `RUNTIME.md` says which directory to use. A failed import can leave a
	/// database there.
	pub async fn import_stack(
		&self,
		database_directory: String,
		fetcher: Arc<dyn NativeStackFetcher>,
	) -> Result<StackImport, StackImportError> {
		let config = BuildConfig::parse(&self.config)
			.map_err(|error| StackImportError::Invalid { reason: error.to_string() })?;
		let Some(pointer) = config.imported_pointer(self.imported.as_deref())? else {
			return Ok(StackImport::Bundled);
		};
		let core_db = open_core_db_in(Path::new(&database_directory))
			.await
			.map_err(|error| StackImportError::StorageUnavailable { reason: error.to_string() })?;
		let spawner = shared_native_executor()
			.map_err(|error| StackImportError::Unreachable { reason: error.to_string() })?
			.spawner();
		let fetcher = StackFetcherHost { fetcher };
		let import =
			config.import_with_chain_facts(&self.descriptor, pointer, &core_db, &fetcher, spawner);
		let prompt = import.await?;
		Ok(StackImport::Imported { prompt })
	}
}

impl BundledStack {
	/// What the core puts before every key it gives the host's core, product
	/// and encrypted storage while it runs this stack.
	///
	/// The Remote Config overrides are the exception, every stack has the same.
	///
	/// Empty for the bundled stack, so a host that starts to accept imports
	/// keeps the data it has. Fails like [`Self::storage_name`].
	pub fn storage_key_prefix(&self) -> Result<String, NativeRuntimeConfigError> {
		Ok(self.storage_name()?.as_deref().map(stack::stack_key_prefix).unwrap_or_default())
	}

	/// The parsed build config, and which stack runs under it.
	///
	/// Fails with `Invalid` when the build config or the imported link is
	/// refused, and with `ImportsNotAccepted` when the build does not accept
	/// imports.
	pub fn parse(&self) -> Result<ParsedStack, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&self.config)?;
		let imported = config.imported_pointer(self.imported.as_deref())?;
		Ok(ParsedStack { config, imported })
	}

	/// Starts this stack from `core_db`, and blocks while it reads it.
	///
	/// The bundled stack starts from the newer copy there, or else from the
	/// bundled one. An imported stack starts from the copy
	/// [`Self::import_stack`] stored there.
	///
	/// Fails with `Invalid` when the build config, the link or the stack's copy
	/// is refused. An imported stack can also fail with `ImportsNotAccepted`,
	/// `NotImported` or `DatabaseUnavailable`.
	pub fn load(&self, core_db: Db) -> Result<StackRefresh, NativeRuntimeConfigError> {
		let ParsedStack { config, imported } = self.parse()?;
		let opened = config.open(&self.descriptor, imported, Box::new(core_db));
		Ok(futures::executor::block_on(opened)?)
	}
}

#[uniffi::export]
impl StackServices {
	/// What the stack's chains say of themselves, by
	/// [`HostChain::role`](crate::platform::HostChain::role).
	///
	/// The core reads these facts from the chains and stores them in
	/// `database_directory`. `bundled`, the file `truapi-host stack chain-facts`
	/// wrote for this build's config, gives the address prefixes and whatever
	/// the core has not stored. An imported stack takes nothing from that file:
	/// [`BundledStack::import_stack`] stored the same facts for the chains an
	/// app needs, so any other chain has no address prefix. Facts the core read
	/// from before a chain restarted from genesis or its stack started a new
	/// generation count as not stored. A chain that none of these covers has no
	/// entry.
	/// [`NativeStackCallbacks::chain_facts_changed`] tells the host when a
	/// running core changes the result.
	///
	/// Blocks while it opens and reads the database. If it cannot, or there is
	/// no `database_directory`, every fact comes from `bundled`. The call then
	/// fails with `DatabaseUnavailable` if `bundled` is missing, is another
	/// stack's or does not describe this stack's payment asset. It fails with
	/// `Invalid` whenever `bundled` does not parse.
	///
	/// [`NativeStackCallbacks::chain_facts_changed`]: super::NativeStackCallbacks::chain_facts_changed
	pub fn chain_facts(
		&self,
		database_directory: Option<String>,
		bundled: Option<Vec<u8>>,
	) -> Result<HashMap<String, ChainFacts>, NativeRuntimeConfigError> {
		let bundled =
			bundled.map(|file| StackChainFacts::parse(&file)).transpose().map_err(|error| {
				NativeRuntimeConfigError::Invalid {
					reason: format!("the bundled chain facts: {error}"),
				}
			})?;
		let read = |directory: String| {
			let directory = Path::new(&directory);
			let db = open_core_db(directory)?;
			futures::executor::block_on(self.known_chain_facts(&db, bundled.as_ref()))
				.map_err(|error| NativeRuntimeConfigError::database_unavailable(directory, error))
		};
		let known = match database_directory {
			Some(directory) => read(directory),
			None => Err(NativeRuntimeConfigError::no_database_directory()),
		};
		match (known, bundled) {
			(Err(error), Some(bundled)) if bundled.describes(self) => {
				tracing::warn!("taking every chain fact from the bundled file: {error}");
				Ok(bundled.facts_of(self))
			},
			(known, _) => known,
		}
	}
}

/// Opens the imported stack at `pointer` from `database_directory`.
///
/// It opens the copy [`BundledStack::import_stack`] stored there, and blocks
/// while it reads the database. Fails with `Invalid` when that copy names a
/// reserved value or `config` reserves a TLD no stack can have, and with
/// `NotImported` when no copy is stored or the core cannot run it for another
/// reason. Fails with `DatabaseUnavailable` when the host gave no directory,
/// the database does not open or its record cannot be read.
pub fn open_imported(
	config: &BuildConfig,
	pointer: Pointer,
	database_directory: Option<String>,
) -> Result<StackRefresh, NativeRuntimeConfigError> {
	let directory =
		database_directory.ok_or_else(NativeRuntimeConfigError::no_database_directory)?;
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
	/// The installation status the runtime starts from.
	pub installation_status: InstallationStatus,
}

/// Why a native runtime or product configuration was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum NativeRuntimeConfigError {
	/// A configuration field is invalid, or the stack's copy is refused. An
	/// imported stack's stored copy is refused when it names a reserved value or
	/// lacks a service or payment asset the host needs.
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
	/// The core database in `database_directory` could not be opened, what the
	/// core keeps in it could not be read, or the host has no such directory.
	#[error("core database unavailable: {reason}")]
	DatabaseUnavailable {
		/// What could not be opened or read, and why, or that there is no
		/// directory.
		reason: String,
	},
	/// The imported stack has no stored copy the core can run. The host calls
	/// [`BundledStack::import_stack`] before it starts the stack.
	#[error("the imported stack has no stored copy the core can run; import it first")]
	NotImported,
	/// `imported` names another stack than the build's own, and the build does
	/// not accept imported stacks. An app update that turns imports off can
	/// cause this. The host runs the bundled stack instead.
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

	/// The host gave no directory for the core database.
	pub fn no_database_directory() -> Self {
		Self::DatabaseUnavailable { reason: "the host has no directory for it".to_owned() }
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
			local_session_secret: config.local_session_secret,
			local_session_lite_username: config.local_session_lite_username,
			device_encryption_key: config.device_encryption_key,
			launch_services: config.launch_services,
			database_directory: PathBuf::from(config.database_directory),
			installation_status: config.installation_status,
		})
	}
}

impl From<&ProductContext> for ProductExecutionConfig {
	fn from(product: &ProductContext) -> Self {
		Self { product_id: product.product_id.clone(), execution_kind: product.execution_kind }
	}
}
