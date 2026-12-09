//! `Platform` implementation for the headless hosts.
//!
//! In-memory product and core storage, a WebSocket chain provider pointed at
//! the real People-chain statement store, and a [`UserConfirmation`] that
//! either auto-accepts or prompts on the CLI (the web/iOS "sign?" modal).
//! Auth-state transitions are published on a channel so the CLI can print the
//! pairing deeplink and observe connection status.

use std::{
	collections::HashMap,
	fs,
	io::{self, IsTerminal, Write},
	path::{Path, PathBuf},
	sync::{
		Arc, Mutex, Weak,
		atomic::{AtomicU32, Ordering},
	},
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures::stream::{self, BoxStream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
	io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
	sync::{Mutex as AsyncMutex, mpsc},
};
use truapi::{
	BulletinLookup, latest as api,
	native::{
		CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY, MEDIA_PERMISSION_MIGRATION_KEY,
		is_retired_media_permission_key, migrate_chat_authority_storage_map,
	},
	platform::{
		AuthState, ChainProvider, CoreStorage, CoreStorageKey, CreateTransactionReview,
		DevicePermissionStatus, Features, HopProvider, JsonRpcConnection, LocaleHost,
		NativeChatFileExportRequest, NativeChatFilePickRequest, NativeChatFilesHost,
		NativeChatPickedFile, Navigation, NftPurseDrainDestination, Notifications,
		PermissionDecision, PermissionStatusHost, Permissions, PreimageHost, ProductContext,
		ProductId, ProductOperations, ProductStorage, ProductStorageKey, ProviderError,
		SessionUiInfo, SignPayloadReview, SignRawReview, ThemeHost, UserConfirmation,
		UserConfirmationReview,
	},
	v01,
};

use crate::{
	bulletin_lookup::BitswapRpc,
	chain::CliChainProvider,
	chat_files::{self, ChatFiles},
	stack_descriptor::Roles,
	terminal_ui::{ApprovalKind, SystemEvent, UiHandle},
};

static NEXT_STORAGE_TEMP_ID: AtomicU32 = AtomicU32::new(0);
static NEXT_OPERATION_ID: AtomicU32 = AtomicU32::new(1);
static CORE_STORAGE_OBSERVERS: Mutex<Vec<Weak<CliPlatform>>> = Mutex::new(Vec::new());

#[derive(Clone, PartialEq, Eq)]
enum CoreStorageNamespace {
	File(PathBuf),
	Memory(usize),
}

#[derive(Clone)]
pub struct CoreStorageChange {
	pub key: CoreStorageKey,
	namespace: CoreStorageNamespace,
}

/// A persistence failure with its filesystem operation or serialization cause.
#[derive(derive_more::Display, derive_more::From, Debug)]
pub enum StorageError {
	/// The destination cannot identify a parent directory.
	#[display("storage path has no parent: {}", path.display())]
	MissingParent { path: PathBuf },
	/// The stored value could not be serialized.
	#[display("{_0}")]
	#[from]
	Serialize(serde_json::Error),
	/// The parent storage directory could not be created.
	#[display("create storage dir")]
	CreateStorageDirectory { source: std::io::Error },
	/// The product's storage directory could not be created.
	#[display("create product storage directory {}", path.display())]
	CreateProductDirectory { path: PathBuf, source: std::io::Error },
	/// A storage file or directory could not be created.
	#[display("create {}", path.display())]
	Create { path: PathBuf, source: std::io::Error },
	/// A persisted store could not be read or decoded.
	#[display("read {}", path.display())]
	Read { path: PathBuf, source: std::io::Error },
	/// An observer could not identify the underlying store.
	#[display("resolve storage namespace {}", path.display())]
	ResolveNamespace { path: PathBuf, source: std::io::Error },
	/// A storage file could not be written.
	#[display("write {}", path.display())]
	Write { path: PathBuf, source: std::io::Error },
	/// A storage file could not be synchronized.
	#[display("sync {}", path.display())]
	Sync { path: PathBuf, source: std::io::Error },
	/// An existing destination could not be removed.
	#[cfg(windows)]
	#[display("replace {}", path.display())]
	Replace { path: PathBuf, source: std::io::Error },
	/// A storage file could not be removed.
	#[display("remove {}", path.display())]
	Remove { path: PathBuf, source: std::io::Error },
	/// A completed write could not be moved to its destination.
	#[display("persist {}", path.display())]
	Persist { path: PathBuf, source: std::io::Error },
	/// The navigation transcript could not be appended.
	#[display("could not record navigation in {}", path.display())]
	RecordNavigation { path: PathBuf, source: std::io::Error },
	/// The storage directory could not be synchronized.
	#[cfg(unix)]
	#[display("sync storage dir {}", path.display())]
	SyncDirectory { path: PathBuf, source: std::io::Error },
	/// The advisory lock for the core storage snapshot could not be acquired.
	#[display("lock core storage {}", path.display())]
	LockCoreStorage { path: PathBuf, source: io::Error },
	/// Legacy core storage could not be migrated without losing data.
	#[display("migrate core storage {}: {reason}", path.display())]
	MigrateCoreStorage { path: PathBuf, reason: String },
	/// A connected pairing user's storage failed to mount.
	#[display("pairing session storage could not be opened")]
	PairingStorageUnavailable,
}

impl std::error::Error for StorageError {
	fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
		match self {
			Self::MissingParent { .. } |
			Self::MigrateCoreStorage { .. } |
			Self::PairingStorageUnavailable => None,
			Self::Serialize(source) => std::error::Error::source(source),
			Self::CreateStorageDirectory { source } |
			Self::CreateProductDirectory { source, .. } |
			Self::Create { source, .. } |
			Self::Read { source, .. } |
			Self::ResolveNamespace { source, .. } |
			Self::Write { source, .. } |
			Self::Sync { source, .. } |
			Self::Remove { source, .. } |
			Self::Persist { source, .. } |
			Self::LockCoreStorage { source, .. } |
			Self::RecordNavigation { source, .. } => Some(source),
			#[cfg(windows)]
			Self::Replace { source, .. } => Some(source),
			#[cfg(unix)]
			Self::SyncDirectory { source, .. } => Some(source),
		}
	}
}

impl From<StorageError> for v01::HostLocalStorageReadError {
	fn from(error: StorageError) -> Self {
		Self::Unknown { reason: format!("{:#}", anyhow::Error::new(error)) }
	}
}

impl From<StorageError> for api::GenericError {
	fn from(error: StorageError) -> Self {
		Self { reason: format!("{:#}", anyhow::Error::new(error)) }
	}
}

/// How the host answers confirmation prompts (the web/iOS "sign?" modals).
#[derive(Clone, Debug, PartialEq, Copy)]
pub enum ApprovalPolicy {
	/// Approve every sensitive action without prompting (`--auto-accept`).
	AutoAccept,
	/// Prompt on the CLI for sensitive actions and permission decisions.
	Prompt,
}

/// Filesystem locations for one host/session runtime.
#[derive(Clone)]
pub struct CliStoragePaths {
	state_dir: PathBuf,
	product_storage_dir: PathBuf,
	pairing_scope: Option<PairingStorageScope>,
}

#[derive(Clone)]
struct PairingStorageScope {
	network_dir: PathBuf,
	bootstrap_dir: PathBuf,
}

impl CliStoragePaths {
	pub fn new(state_dir: PathBuf, product_storage_dir: PathBuf) -> Self {
		Self { state_dir, product_storage_dir, pairing_scope: None }
	}

	/// Resolve the last paired user, falling back to a role-level bootstrap
	/// directory until the first identity is known.
	pub fn pairing(network_dir: PathBuf) -> Self {
		let bootstrap_dir = network_dir.join("pairing-host");
		let state_dir = read_current_pairing_user(&bootstrap_dir)
			.map(|user_id| network_dir.join(format!("{user_id}_pairing_host")))
			.filter(|path| path.is_dir())
			.unwrap_or_else(|| bootstrap_dir.clone());
		Self {
			product_storage_dir: state_dir.join("storage"),
			state_dir,
			pairing_scope: Some(PairingStorageScope { network_dir, bootstrap_dir }),
		}
	}
}

struct UserCoreStorage {
	path: Option<PathBuf>,
	available: bool,
}

impl UserCoreStorage {
	fn require_available(&self) -> Result<(), StorageError> {
		if self.available { Ok(()) } else { Err(StorageError::PairingStorageUnavailable) }
	}
}

/// Headless-host platform shared by both roles.
pub struct CliPlatform {
	chain: Arc<CliChainProvider>,
	/// Genesis hashes of the chains this host serves, which
	/// `Features::feature_supported` answers from.
	served_chains: Roles<[u8; 32]>,
	extension_versions: truapi::platform::ExtensionVersionMap,
	product_storage: Mutex<HashMap<ProductId, HashMap<String, Vec<u8>>>>,
	/// Used only by hosts without a backing directory.
	memory_core_storage: Mutex<HashMap<Vec<u8>, Vec<u8>>>,
	core_storage_changes: Mutex<Vec<mpsc::UnboundedSender<CoreStorageChange>>>,
	product_storage_dir: Mutex<Option<PathBuf>>,
	user_core_storage: Mutex<UserCoreStorage>,
	core_storage_lock_path: Option<PathBuf>,
	/// Device-scoped keys outlive changes to the active pairing namespace.
	device_storage_path: Option<PathBuf>,
	state_dir: Mutex<Option<PathBuf>>,
	pairing_scope: Option<PairingStorageScope>,
	bulletin: BulletinLookup<BitswapRpc>,
	chat_files: ChatFiles,
	next_notification_id: AtomicU32,
	scheduled_notifications: Arc<Mutex<HashMap<u32, api::HostPushNotificationRequest>>>,
	approval: Mutex<ApprovalPolicy>,
	/// Consulted-approval transcript (`TRUAPI_APPROVALS_LOG`): one
	/// `<approved|denied> <action>` line per decided confirmation.
	approvals_log: Option<PathBuf>,
	/// Navigation transcript (`TRUAPI_NAVIGATIONS_LOG`): one JSON line
	/// `{"url":…,"at":<unix ms>}` per destination the core accepted.
	navigations_log: Option<PathBuf>,
	ui: Option<UiHandle>,
	/// Serializes interactive CLI prompts so concurrent confirmations don't
	/// interleave on stdin.
	prompt_lock: AsyncMutex<()>,
}

impl CliPlatform {
	/// The URL a genesis routes to, so a test can assert a routing override
	/// rather than assume it.
	#[cfg(test)]
	pub fn routed_url(&self, genesis_hash: &[u8; 32]) -> &str {
		self.chain.location(*genesis_hash)
	}

	/// Build a platform whose chain provider connects to the network's People
	/// chain and whose optional state directory backs product/core storage.
	pub fn new(
		network: &crate::network::Stack,
		storage: Option<CliStoragePaths>,
		approval: ApprovalPolicy,
		ui: Option<UiHandle>,
	) -> Arc<Self> {
		let (product_storage_dir, core_storage_path) = storage
			.as_ref()
			.map(|paths| {
				if let Err(err) = fs::create_dir_all(&paths.state_dir) {
					tracing::warn!(
						path = %paths.state_dir.display(),
						%err,
						"could not create CLI storage dir"
					);
				}
				(
					Some(paths.product_storage_dir.clone()),
					Some(paths.state_dir.join("core-storage.json")),
				)
			})
			.unwrap_or((None, None));
		let product_storage =
			product_storage_dir.as_deref().map(load_product_storage).unwrap_or_default();
		let core_storage_lock_path = storage.as_ref().map(|paths| {
			paths.pairing_scope.as_ref()
				.map_or(&paths.state_dir, |scope| &scope.bootstrap_dir)
				.join("core-storage.lock")
		});
		// Anchored to the role-level bootstrap directory rather than the active
		// user's, so switching users keeps this install's device identity.
		let device_storage_path = storage.as_ref().map(|paths| {
			let directory = paths
				.pairing_scope
				.as_ref()
				.map(|scope| scope.bootstrap_dir.clone())
				.unwrap_or_else(|| paths.state_dir.clone());
			if let Err(err) = fs::create_dir_all(&directory) {
				tracing::warn!(
					path = %directory.display(),
					%err,
					"could not create CLI device storage dir"
				);
			}
			directory.join("device-storage.json")
		});

		let chain = Arc::new(CliChainProvider::new(network));
		let bitswap = BitswapRpc::new(Arc::clone(&chain), network.genesis().bulletin);
		Arc::new(Self {
			chain,
			served_chains: network.genesis(),
			extension_versions: network.extension_versions(),
			product_storage: Mutex::new(product_storage),
			memory_core_storage: Mutex::new(HashMap::new()),
			core_storage_changes: Mutex::new(Vec::new()),
			product_storage_dir: Mutex::new(product_storage_dir),
			user_core_storage: Mutex::new(UserCoreStorage { path: core_storage_path, available: true }),
			core_storage_lock_path,
			device_storage_path,
			state_dir: Mutex::new(storage.as_ref().map(|paths| paths.state_dir.clone())),
			pairing_scope: storage.and_then(|paths| paths.pairing_scope),
			bulletin: BulletinLookup::new(Arc::new(bitswap), Arc::new(truapi::time::RealTimer)),
			chat_files: ChatFiles::default(),
			next_notification_id: AtomicU32::new(1),
			scheduled_notifications: Arc::new(Mutex::new(HashMap::new())),
			approval: Mutex::new(approval),
			approvals_log: std::env::var_os("TRUAPI_APPROVALS_LOG").map(PathBuf::from),
			navigations_log: std::env::var_os("TRUAPI_NAVIGATIONS_LOG").map(PathBuf::from),
			ui,
			prompt_lock: AsyncMutex::new(()),
		})
	}

	/// Return the policy used by future confirmation requests.
	pub fn approval_policy(&self) -> ApprovalPolicy {
		*self.approval.lock().expect("approval policy mutex poisoned")
	}

	/// Change how future confirmation requests are decided.
	pub fn set_approval_policy(&self, approval: ApprovalPolicy) {
		*self.approval.lock().expect("approval policy mutex poisoned") = approval;
	}

	fn core_key(key: &CoreStorageKey) -> Vec<u8> {
		use parity_scale_codec::Encode;
		key.encode()
	}

	fn persist_product_storage(
		&self,
		product_id: &ProductId,
		values: &HashMap<String, Vec<u8>>,
	) -> Result<(), StorageError> {
		let Some(directory) = self
			.product_storage_dir
			.lock()
			.expect("product storage path mutex poisoned")
			.clone()
		else {
			return Ok(());
		};
		save_product_storage(&directory, product_id, values)
	}

	fn remove_product_storage(&self, product_id: &ProductId) -> Result<(), StorageError> {
		let Some(directory) = self
			.product_storage_dir
			.lock()
			.expect("product storage path mutex poisoned")
			.clone()
		else {
			return Ok(());
		};
		let path = product_storage_path(&directory, product_id);
		match fs::remove_file(&path) {
			Err(source) if source.kind() != std::io::ErrorKind::NotFound => {
				Err(StorageError::Remove { path, source })
			},
			_ => Ok(()),
		}
	}

	/// Whether a slot belongs to the install rather than the signed-in user.
	fn is_device_scoped(key: &CoreStorageKey) -> bool {
		matches!(key, CoreStorageKey::DeviceEncryptionKey)
	}

	/// Serialize reads and writes with user switches and other processes using
	/// the same backing file. Notify only after the commit and release of every
	/// storage lock.
	fn with_core_storage<R>(
		&self,
		key: &CoreStorageKey,
		notify: bool,
		operation: impl FnOnce(&mut HashMap<Vec<u8>, Vec<u8>>) -> (R, bool),
	) -> Result<R, StorageError> {
		let (result, notification) = {
			let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
			let device = Self::is_device_scoped(key);
			let path = if device {
				self.device_storage_path.as_deref()
			} else {
				location.require_available()?;
				location.path.as_deref()
			};
			if let Some(path) = path {
				let _file_lock = self.lock_core_storage_file()?;
				let (mut values, migrated) = if device {
					(read_hex_key_map(path)?, false)
				} else {
					read_migrated_core_storage(path)?
				};
				let (result, changed) = operation(&mut values);
				let notification = (notify && changed)
					.then(|| self.storage_namespace(Some(path)))
					.transpose()?;
				if changed || migrated {
					save_hex_key_map(path, &values)?;
				}
				(result, notification)
			} else {
				let mut values = self.memory_core_storage.lock().expect("core storage mutex poisoned");
				let (result, changed) = operation(&mut values);
				(result, (notify && changed).then(|| self.memory_namespace()))
			}
		};
		if let Some(namespace) = notification {
			self.publish_core_storage_change(CoreStorageChange { key: key.clone(), namespace });
		}
		Ok(result)
	}

	fn memory_namespace(&self) -> CoreStorageNamespace {
		CoreStorageNamespace::Memory(std::ptr::from_ref(self) as usize)
	}

	fn storage_namespace(&self, path: Option<&Path>) -> Result<CoreStorageNamespace, StorageError> {
		let Some(path) = path else { return Ok(self.memory_namespace()) };
		let parent = path.parent()
			.ok_or_else(|| StorageError::MissingParent { path: path.to_path_buf() })?;
		let parent = fs::canonicalize(parent)
			.map_err(|source| StorageError::ResolveNamespace { path: path.to_path_buf(), source })?;
		Ok(CoreStorageNamespace::File(parent.join(path.file_name().expect("storage filename"))))
	}

	fn core_storage_namespace(&self, key: &CoreStorageKey) -> Result<CoreStorageNamespace, StorageError> {
		if Self::is_device_scoped(key) {
			return self.storage_namespace(self.device_storage_path.as_deref());
		}
		let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		location.require_available()?;
		self.storage_namespace(location.path.as_deref())
	}

	pub fn matches_core_storage_change(&self, change: &CoreStorageChange) -> Result<bool, StorageError> {
		Ok(self.core_storage_namespace(&change.key)? == change.namespace)
	}

	fn publish_core_storage_change(&self, change: CoreStorageChange) {
		CORE_STORAGE_OBSERVERS.lock().expect("core storage observers mutex poisoned").retain(|owner| {
			let Some(platform) = owner.upgrade() else { return false };
			// A namespace error must not silently drop a potential revocation.
			let applies = !matches!(platform.matches_core_storage_change(&change), Ok(false));
			let mut senders = platform.core_storage_changes.lock().expect("core storage changes mutex poisoned");
			senders.retain(|sender| {
				if applies { sender.send(change.clone()).is_ok() } else { !sender.is_closed() }
			});
			!senders.is_empty()
		});
	}

	/// Subscribe to committed changes in the current physical store. The
	/// stream ends with this platform, even if no later write takes place.
	pub fn subscribe_core_storage_changes(self: &Arc<Self>) -> mpsc::UnboundedReceiver<CoreStorageChange> {
		let mut observers = CORE_STORAGE_OBSERVERS.lock().expect("core storage observers mutex poisoned");
		let mut senders = self.core_storage_changes.lock().expect("core storage changes mutex poisoned");
		if senders.is_empty() {
			observers.retain(|owner| owner.strong_count() > 0);
			observers.push(Arc::downgrade(self));
		}
		let (sender, receiver) = mpsc::unbounded_channel();
		senders.push(sender);
		receiver
	}

	/// Lock a stable sidecar shared by stores in this role, even during a user switch.
	fn lock_core_storage_file(&self) -> Result<fs::File, StorageError> {
		let path = self.core_storage_lock_path.as_deref().expect("persistent core storage lock path");
		fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)
			.and_then(|file| {
				fs2::FileExt::lock_exclusive(&file)?;
				Ok(file)
			})
			.map_err(|source| StorageError::LockCoreStorage { path: path.to_owned(), source })
	}

	/// Current identity-owned state directory (or the pairing bootstrap before
	/// a user has connected).
	pub fn state_dir(&self) -> Option<PathBuf> {
		let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		location.require_available().ok()?;
		self.state_dir.lock().expect("state path mutex poisoned").clone()
	}

	fn chat_file_scope(&self) -> Result<PathBuf, api::GenericError> {
		self.state_dir()
			.ok_or_else(|| chat_files::error("Durable Chat file storage is unavailable"))
	}

	fn check_chat_file_scope(&self, scope: &Path) -> Result<(), api::GenericError> {
		if self.state_dir().as_deref() != Some(scope) {
			return Err(chat_files::error("Chat file session changed during terminal selection"));
		}
		Ok(())
	}

	fn switch_pairing_user_storage(&self, user_id: &str) -> Result<(), StorageError> {
		let Some(scope) = &self.pairing_scope else {
			return Ok(());
		};
		let user_id = pairing_storage_name(user_id);
		let user_id = user_id.as_ref();
		let target_state = scope.network_dir.join(format!("{user_id}_pairing_host"));
		let mut location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		let current_state = self.state_dir.lock().expect("state path mutex poisoned").clone();
		let already_mounted = current_state.as_ref() == Some(&target_state);
		// Never serve the previous user's decisions if the new file cannot be migrated.
		if !already_mounted {
			location.available = false;
		}
		let _file_lock = self.lock_core_storage_file()?;
		if already_mounted {
			persist_current_pairing_user(&scope.bootstrap_dir, user_id)?;
			location.available = true;
			return Ok(());
		}

		fs::create_dir_all(&target_state)
			.map_err(|source| StorageError::Create { path: target_state.clone(), source })?;
		let target_product_dir = target_state.join("storage");
		let target_core_path = target_state.join("core-storage.json");
		let migrating_bootstrap = current_state.as_ref() == Some(&scope.bootstrap_dir);

		// A fresh login writes these values before its username is known.
		// Carry only that pairing bootstrap across namespaces; permissions,
		// allowances, and product KV remain isolated to their previous user.
		let transient_keys = [
			CoreStorageKey::AuthSession,
			CoreStorageKey::PairingDeviceIdentity,
			CoreStorageKey::LastProcessedPairingStatement,
		]
		.map(|key| Self::core_key(&key));
		let source_path = location.path.as_deref().expect("pairing core storage path");
		let (mut current, source_migrated) = read_migrated_core_storage(source_path)?;
		let (mut target_core, _) = read_migrated_core_storage(&target_core_path)?;
		let checkpoint_source = if migrating_bootstrap {
			if source_migrated {
				save_hex_key_map(source_path, &current)?;
			}
			// The target carries its own checkpoint, not the bootstrap's.
			current.remove(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY);
			current.remove(MEDIA_PERMISSION_MIGRATION_KEY);
			current.remove(truapi::seity_storage_migration::MARKER);
			current.remove(truapi::jam_peer_transport::PERMISSION_MIGRATION_KEY);
			use parity_scale_codec::DecodeAll;
			use truapi::platform::StoredPermissionRequest;
			current.retain(|key, _| {
				!target_core.contains_key(key) ||
					!matches!(CoreStorageKey::decode_all(&mut key.as_slice()), Ok(
						CoreStorageKey::PermissionAuthorization {
							request: StoredPermissionRequest::ChatAuthority, ..
						}
					))
			});
			target_core.extend(current);
			None
		} else {
			let mut changed = false;
			for key in transient_keys {
				if let Some(value) = current.remove(&key) {
					target_core.insert(key, value);
					changed = true;
				}
			}
			(source_migrated || changed).then_some(current)
		};
		let mut target_products = load_product_storage(&target_product_dir);
		if migrating_bootstrap {
			target_products.extend(
				self.product_storage.lock().expect("product storage mutex poisoned").clone(),
			);
			for (product_id, values) in &target_products {
				save_product_storage(&target_product_dir, product_id, values)?;
			}
		}
		save_hex_key_map(&target_core_path, &target_core)?;
		if let Some(current) = checkpoint_source {
			save_hex_key_map(source_path, &current)?;
		}
		persist_current_pairing_user(&scope.bootstrap_dir, user_id)?;
		location.path = Some(target_core_path);
		*self.product_storage.lock().expect("product storage mutex poisoned") = target_products;
		*self.product_storage_dir.lock().expect("product storage path mutex poisoned") =
			Some(target_product_dir);
		*self.state_dir.lock().expect("state path mutex poisoned") = Some(target_state);
		location.available = true;
		Ok(())
	}

	pub async fn decide(&self, action: &str, detail: String) -> bool {
		self.decide_with(action, detail, ApprovalKind::Action).await != PermissionDecision::Deny
	}

	async fn decide_with(
		&self,
		action: &str,
		detail: String,
		kind: ApprovalKind,
	) -> PermissionDecision {
		self.decide_with_policy(action, detail, kind, self.approval_policy()).await
	}

	/// Decide under an explicitly supplied policy, so a review that must never
	/// be auto-accepted (a main-purse Chat payment) can force the prompt.
	async fn decide_with_policy(
		&self,
		action: &str,
		detail: String,
		kind: ApprovalKind,
		policy: ApprovalPolicy,
	) -> PermissionDecision {
		let decision = match policy {
			ApprovalPolicy::AutoAccept => {
				if let Some(ui) = &self.ui {
					ui.success(format!("Approved {action} automatically"), Some(detail));
				} else {
					crate::terminal_ui::output_success(
						format!("Approved {action} automatically"),
						Some(detail),
					);
				}
				PermissionDecision::AllowAlways
			},
			ApprovalPolicy::Prompt => {
				let _guard = self.prompt_lock.lock().await;
				if let Some(ui) = &self.ui {
					ui.decide(action, detail, kind).await
				} else {
					prompt_decision(action, &detail, kind).await
				}
			},
		};
		if let Some(path) = &self.approvals_log {
			record_approval(path, decision != PermissionDecision::Deny, action);
		}
		decision
	}
}

#[async_trait::async_trait]
impl NativeChatFilesHost for CliPlatform {
	async fn pick_chat_files(
		&self,
		request: NativeChatFilePickRequest,
	) -> Result<Vec<NativeChatPickedFile>, api::GenericError> {
		if request.max_files == 0 {
			return Err(chat_files::error("Chat file selection requires a positive file limit"));
		}
		let root = self.chat_file_scope()?;
		let ui = self.ui.as_ref().ok_or_else(|| {
			chat_files::error("Chat file selection requires the interactive terminal UI")
		})?;
		// Never use auto-accept or a second stdin reader to choose local paths.
		let _guard = self.prompt_lock.lock().await;
		let detail = format!(
			"Product {} asks to send attachments to {}. Select up to {} files.",
			request.product_id,
			request.peer_username.as_deref().unwrap_or("unnamed Chat peer"),
			request.max_files,
		);
		let paths = ui
			.chat_file_paths(detail, request.max_files, false)
			.await
			.map_err(|_| chat_files::error("Chat file terminal UI is unavailable"))?;
		let Some(paths) = paths else {
			return Ok(Vec::new());
		};
		self.check_chat_file_scope(&root)?;
		ChatFiles::import(root, paths).await
	}

	async fn read_chat_file(
		&self,
		source_id: String,
		offset: u64,
		length: u32,
	) -> Result<Vec<u8>, api::GenericError> {
		ChatFiles::read(self.chat_file_scope()?, source_id, offset, length).await
	}

	async fn release_chat_file(&self, source_id: String) -> Result<(), api::GenericError> {
		ChatFiles::release(self.chat_file_scope()?, source_id).await
	}

	async fn begin_chat_file_export(
		&self,
		request: NativeChatFileExportRequest,
	) -> Result<Option<String>, api::GenericError> {
		let root = self.chat_file_scope()?;
		let ui = self.ui.as_ref().ok_or_else(|| {
			chat_files::error("Chat file export requires the interactive terminal UI")
		})?;
		let _guard = self.prompt_lock.lock().await;
		let detail = format!(
			"Product {} asks where to save a {}-byte attachment from {}.",
			request.product_id,
			request.metadata.size_bytes,
			request.peer_username.as_deref().unwrap_or("unnamed Chat peer"),
		);
		let paths = ui
			.chat_file_paths(detail, 1, true)
			.await
			.map_err(|_| chat_files::error("Chat file terminal UI is unavailable"))?;
		let Some(destination) = paths.and_then(|paths| paths.into_iter().next()) else {
			return Ok(None);
		};
		self.check_chat_file_scope(&root)?;
		self.chat_files
			.begin_export(root, destination, request.metadata.size_bytes)
			.await
			.map(Some)
	}

	async fn write_chat_file_export(
		&self,
		export_id: String,
		offset: u64,
		data: Vec<u8>,
	) -> Result<(), api::GenericError> {
		self.chat_files
			.write_export(self.chat_file_scope()?, export_id, offset, data)
			.await
	}

	async fn finish_chat_file_export(&self, export_id: String) -> Result<(), api::GenericError> {
		self.chat_files.finish_export(self.chat_file_scope()?, export_id).await
	}

	async fn cancel_chat_file_export(&self, export_id: String) -> Result<(), api::GenericError> {
		self.chat_files.cancel_export(self.chat_file_scope()?, export_id).await
	}
}

/// Append one `<approved|denied> <action>` line to the approvals transcript.
///
/// The line is written before the confirmation result is returned to the
/// runtime, so by the time a product call resolves, every prompt it consulted
/// is already on disk.
fn record_approval(path: &Path, approved: bool, action: &str) {
	let decision = if approved { "approved" } else { "denied" };
	let result = fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(path)
		.and_then(|mut file| writeln!(file, "{decision} {action}"));
	if let Err(err) = result {
		tracing::warn!(path = %path.display(), %err, "could not record approval");
	}
}

async fn prompt_decision(action: &str, detail: &str, kind: ApprovalKind) -> PermissionDecision {
	if !std::io::stdin().is_terminal() {
		eprintln!("approval required for {action}, but stdin is not a terminal; rejecting");
		return PermissionDecision::Deny;
	}
	let action = crate::terminal_ui::sanitize_terminal_text(action);
	let detail = crate::terminal_ui::sanitize_terminal_text(detail);
	let mut stdout = tokio::io::stdout();
	let _ = stdout
		.write_all(
			format!(
				"\n\u{2500}\u{2500} confirm: {action} \u{2500}\u{2500}\n{detail}\n{} (default: deny) ",
				kind.choices()
			)
			.as_bytes(),
		)
		.await;
	let _ = stdout.flush().await;
	let mut line = String::new();
	let mut reader = BufReader::new(tokio::io::stdin());
	if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
		return PermissionDecision::Deny;
	}
	kind.parse(&line).unwrap_or(PermissionDecision::Deny)
}

#[async_trait::async_trait]
impl ProductStorage for CliPlatform {
	async fn read(&self, key: String) -> Result<Option<Vec<u8>>, v01::HostLocalStorageReadError> {
		let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		location.require_available()?;
		let scoped = ProductStorageKey::decode(&key)?;
		Ok(self
			.product_storage
			.lock()
			.expect("product storage mutex poisoned")
			.get(scoped.product_id())
			.and_then(|values| values.get(scoped.key()))
			.cloned())
	}

	async fn write(
		&self,
		key: String,
		value: Vec<u8>,
	) -> Result<(), v01::HostLocalStorageReadError> {
		let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		location.require_available()?;
		let scoped = ProductStorageKey::decode(&key)?;
		let mut storage = self.product_storage.lock().expect("product storage mutex poisoned");
		let values = storage.entry(scoped.product_id().clone()).or_default();
		values.insert(scoped.key().to_string(), value);
		self.persist_product_storage(scoped.product_id(), values)?;
		Ok(())
	}

	async fn clear(&self, key: String) -> Result<(), v01::HostLocalStorageReadError> {
		let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		location.require_available()?;
		let scoped = ProductStorageKey::decode(&key)?;
		let mut storage = self.product_storage.lock().expect("product storage mutex poisoned");
		let values = storage.entry(scoped.product_id().clone()).or_default();
		values.remove(scoped.key());
		self.persist_product_storage(scoped.product_id(), values)?;
		Ok(())
	}

	async fn clear_product(
		&self,
		product_id: ProductId,
	) -> Result<(), v01::HostLocalStorageReadError> {
		let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		location.require_available()?;
		let mut storage = self.product_storage.lock().expect("product storage mutex poisoned");
		storage.remove(&product_id);
		self.remove_product_storage(&product_id)?;
		Ok(())
	}

	fn subscribe_storage(
		&self,
		key: String,
	) -> BoxStream<'static, Result<api::HostLocalStorageChangeItem, api::GenericError>> {
		let location = self.user_core_storage.lock().expect("user core storage mutex poisoned");
		if let Err(error) = location.require_available() {
			return Box::pin(stream::once(async move { Err(error.into()) }));
		}
		// TODO: current value only; the CLI never pushes later changes. Needs a
		// per-key broadcast off write/clear for cross-context storage sync.
		let value = ProductStorageKey::decode(&key).ok().and_then(|scoped| {
			self.product_storage
				.lock()
				.expect("product storage mutex poisoned")
				.get(scoped.product_id())
				.and_then(|values| values.get(scoped.key()))
				.cloned()
		});
		Box::pin(stream::once(async move { Ok(api::HostLocalStorageChangeItem { value }) }))
	}
}

#[async_trait::async_trait]
impl ProductOperations for CliPlatform {
	async fn begin_operation(
		&self,
		_product: &ProductContext,
		_label: String,
	) -> Result<api::HostWorkerBeginOperationResponse, api::HostWorkerOperationError> {
		// The headless CLI has no worker to keep alive, so the id exists only so
		// a product can pair begin/end.
		Ok(api::HostWorkerBeginOperationResponse {
			id: NEXT_OPERATION_ID.fetch_add(1, Ordering::Relaxed),
		})
	}

	async fn end_operation(
		&self,
		_product: &ProductContext,
		_id: u32,
	) -> Result<(), api::HostWorkerOperationError> {
		Ok(())
	}
}

#[async_trait::async_trait]
impl CoreStorage for CliPlatform {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, api::GenericError> {
		self.with_core_storage(&key, false, |storage| {
			(storage.get(&Self::core_key(&key)).cloned(), false)
		})
		.map_err(Into::into)
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), api::GenericError> {
		self.with_core_storage(&key, false, |storage| {
			storage.insert(Self::core_key(&key), value);
			((), true)
		})
		.map_err(Into::into)
	}

	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), api::GenericError> {
		self.with_core_storage(&key, false, |storage| {
			((), storage.remove(&Self::core_key(&key)).is_some())
		})
		.map_err(Into::into)
	}

	async fn compare_exchange_core_storage(
		&self,
		key: CoreStorageKey,
		expected: Option<Vec<u8>>,
		replacement: Vec<u8>,
		notify_on_success: bool,
	) -> Result<bool, api::GenericError> {
		self.with_core_storage(&key, notify_on_success, |storage| {
			let encoded = Self::core_key(&key);
			if storage.get(&encoded) != expected.as_ref() {
				return (false, false);
			}
			storage.insert(encoded, replacement);
			(true, true)
		})
		.map_err(Into::into)
	}

	fn core_storage_changed(&self, key: CoreStorageKey) {
		match self.core_storage_namespace(&key) {
			Ok(namespace) => self.publish_core_storage_change(CoreStorageChange { key, namespace }),
			Err(error) => tracing::warn!(%error, "could not resolve core storage notification namespace"),
		}
	}
}

#[async_trait::async_trait]
impl ChainProvider for CliPlatform {
	async fn connect(
		&self,
		genesis_hash: [u8; 32],
	) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
		self.chain.connect(genesis_hash).await
	}
}

#[async_trait::async_trait]
impl HopProvider for CliPlatform {
	async fn allowed_hop_endpoints(
		&self,
		bulletin_genesis_hash: [u8; 32],
	) -> Result<Vec<String>, api::GenericError> {
		self.chain.allowed_hop_endpoints(bulletin_genesis_hash).await
	}

	async fn connect_hop(
		&self,
		bulletin_genesis_hash: [u8; 32],
		endpoint: String,
	) -> Result<Box<dyn JsonRpcConnection>, api::GenericError> {
		self.chain.connect_hop(bulletin_genesis_hash, endpoint).await
	}
}

#[async_trait::async_trait]
impl Navigation for CliPlatform {
	/// The core has already validated the URL, applied the open-URL
	/// permission and normalized product destinations to `polkadot://`, so
	/// this host only reports the request: it has no browser to open.
	async fn navigate_to(&self, url: String) -> Result<(), api::HostNavigateToError> {
		tracing::debug!(%url, "navigate_to");
		if let Some(path) = &self.navigations_log {
			let at = u64::try_from(
				SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
			)
			.expect("milliseconds since the epoch fit in u64");
			record_navigation(path, &url, at).map_err(|error| {
				api::HostNavigateToError::Unknown {
					reason: format!("{:#}", anyhow::Error::new(error)),
				}
			})?;
		}
		emit_notification_event(self.ui.as_ref(), SystemEvent::NavigationRequested { url });
		Ok(())
	}
}

/// Append one `{"url":…,"at":…}` JSON line to the navigation transcript.
///
/// Written before `navigate_to` resolves, so by the time the product's call
/// returns the request is on disk. A write failure fails the call rather than
/// silently dropping the record a test would assert on.
fn record_navigation(path: &Path, url: &str, at: u64) -> Result<(), StorageError> {
	let line = serde_json::to_string(&serde_json::json!({ "url": url, "at": at }))?;
	fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(path)
		.and_then(|mut file| writeln!(file, "{line}"))
		.map_err(|source| StorageError::RecordNavigation { path: path.to_path_buf(), source })
}

#[async_trait::async_trait]
impl Notifications for CliPlatform {
	async fn push_notification(
		&self,
		notification: api::HostPushNotificationRequest,
	) -> Result<api::HostPushNotificationResponse, api::GenericError> {
		let id = self.next_notification_id.fetch_add(1, Ordering::Relaxed);
		let now = u64::try_from(
			SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
		)
		.expect("milliseconds since the epoch fit in u64");
		if let Some(scheduled_at) = notification.scheduled_at.filter(|at| *at > now) {
			{
				let mut pending =
					self.scheduled_notifications.lock().expect("notification mutex poisoned");
				if pending.len() >= 64 {
					return Err(api::GenericError {
						reason: "the CLI notification schedule is full (64 pending notifications)"
							.to_string(),
					});
				}
				pending.insert(id, notification.clone());
			}
			emit_notification_event(
				self.ui.as_ref(),
				SystemEvent::NotificationScheduled {
					id,
					title: notification.title.clone(),
					text: notification.text.clone(),
					scheduled_at,
				},
			);
			let pending = self.scheduled_notifications.clone();
			let ui = self.ui.clone();
			tokio::spawn(async move {
				tokio::time::sleep(Duration::from_millis(scheduled_at.saturating_sub(now))).await;
				let notification = pending.lock().expect("notification mutex poisoned").remove(&id);
				if let Some(notification) = notification {
					emit_notification_event(
						ui.as_ref(),
						SystemEvent::NotificationDelivered {
							id,
							title: notification.title,
							text: notification.text,
							deeplink: notification.deeplink,
						},
					);
				}
			});
		} else {
			emit_notification_event(
				self.ui.as_ref(),
				SystemEvent::NotificationDelivered {
					id,
					title: notification.title,
					text: notification.text,
					deeplink: notification.deeplink,
				},
			);
		}
		Ok(api::HostPushNotificationResponse { id })
	}

	async fn cancel_notification(&self, id: u32) -> Result<(), api::GenericError> {
		if self
			.scheduled_notifications
			.lock()
			.expect("notification mutex poisoned")
			.remove(&id)
			.is_some()
		{
			emit_notification_event(self.ui.as_ref(), SystemEvent::NotificationCancelled { id });
		}
		Ok(())
	}
}

fn emit_notification_event(ui: Option<&UiHandle>, event: SystemEvent) {
	if let Some(ui) = ui {
		ui.event(event);
	} else {
		crate::terminal_ui::output_event(event);
	}
}

#[async_trait::async_trait]
impl PermissionStatusHost for CliPlatform {
	async fn device_permission_status(
		&self,
		_request: api::HostDevicePermissionRequest,
	) -> Result<DevicePermissionStatus, api::GenericError> {
		// A terminal has no OS permission gate, so every capability is
		// `NotApplicable` rather than `Granted`: claiming a grant would assert
		// state this host cannot see, and the stored product decision governs.
		Ok(DevicePermissionStatus::NotApplicable)
	}
}

#[async_trait::async_trait]
impl Permissions for CliPlatform {
	async fn device_permission(
		&self,
		product: &ProductContext,
		request: api::HostDevicePermissionRequest,
	) -> Result<PermissionDecision, api::GenericError> {
		let product_id = &product.product_id;
		Ok(self
			.decide_with(
				"device permission",
				format!("{product_id} requested access to {request}."),
				ApprovalKind::Permission,
			)
			.await)
	}

	async fn remote_permission(
		&self,
		product: &ProductContext,
		request: api::RemotePermissionRequest,
	) -> Result<PermissionDecision, api::GenericError> {
		let product_id = &product.product_id;
		let detail = match &request.permission {
			api::RemotePermission::Remote { .. } => {
				format!(
					"{product_id} requested {request}. This covers all ports on each host, including local services."
				)
			},
			_ => format!("{product_id} requested {request}."),
		};
		Ok(self.decide_with("remote permission", detail, ApprovalKind::Permission).await)
	}
}

#[async_trait::async_trait]
impl truapi::platform::ExtrinsicVersionHost for CliPlatform {
	async fn transaction_extension_versions(
		&self,
	) -> Result<truapi::platform::ExtensionVersionMap, api::GenericError> {
		Ok(self.extension_versions.clone())
	}
}

#[async_trait::async_trait]
impl Features for CliPlatform {
	async fn feature_supported(
		&self,
		request: api::HostFeatureSupportedRequest,
	) -> Result<api::HostFeatureSupportedResponse, api::GenericError> {
		let genesis_hash = match request {
			api::HostFeatureSupportedRequest::Chain { genesis_hash } => genesis_hash,
			api::HostFeatureSupportedRequest::Materials { .. } => {
				return Ok(api::HostFeatureSupportedResponse { supported: false });
			},
		};
		let supported = self
			.served_chains
			.iter()
			.any(|served| served.as_slice() == genesis_hash.as_slice());
		Ok(api::HostFeatureSupportedResponse { supported })
	}
}

impl truapi::platform::AuthPresenter for CliPlatform {
	fn auth_state_changed(&self, state: AuthState) {
		if let AuthState::Connected(info) = &state &&
			let Some(user_id) = storage_user_id(info) &&
			let Err(reason) = self.switch_pairing_user_storage(user_id)
		{
			tracing::warn!(reason = %format!("{:#}", anyhow::Error::new(reason)), %user_id, "could not switch pairing-host user storage");
		}
		let (connection, event) = match &state {
			AuthState::Pairing { deeplink } => {
				("pairing".to_string(), SystemEvent::PairingDeeplink { url: deeplink.clone() })
			},
			AuthState::Authenticating => {
				("authenticating".to_string(), SystemEvent::PairingAuthenticating)
			},
			AuthState::Connected(info) => (
				connected_user_id(info).unwrap_or("connected").to_string(),
				SystemEvent::PairingConnected {
					user_id: connected_user_id(info).map(str::to_string),
				},
			),
			AuthState::Disconnected => {
				("disconnected".to_string(), SystemEvent::PairingDisconnected)
			},
			AuthState::LoginFailed { reason, .. } => {
				("failed".to_string(), SystemEvent::PairingFailed { reason: reason.clone() })
			},
		};
		if let Some(ui) = &self.ui {
			ui.connection(connection);
			ui.event(event);
		} else {
			crate::terminal_ui::output_event(event);
		}
	}
}

fn connected_user_id(info: &SessionUiInfo) -> Option<&str> {
	info.full_username
		.as_deref()
		.filter(|value| !value.is_empty())
		.or_else(|| info.lite_username.as_deref().filter(|value| !value.is_empty()))
}

fn storage_user_id(info: &SessionUiInfo) -> Option<&str> {
	info.lite_username
		.as_deref()
		.filter(|value| !value.is_empty())
		.or_else(|| info.full_username.as_deref().filter(|value| !value.is_empty()))
}

#[async_trait::async_trait]
impl UserConfirmation for CliPlatform {
	async fn confirm_permission(
		&self,
		review: UserConfirmationReview,
	) -> Result<PermissionDecision, api::GenericError> {
		let (action, detail) = approval_summary(&review);
		let policy = if matches!(review, UserConfirmationReview::PreimageSubmit(_)) {
			ApprovalPolicy::Prompt
		} else {
			self.approval_policy()
		};
		Ok(self.decide_with_policy(action, detail, ApprovalKind::Permission, policy).await)
	}

	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, api::GenericError> {
		let (action, detail) = approval_summary(&review);
		let policy = if matches!(
			review,
			UserConfirmationReview::MainPurseChatPayment(_) | UserConfirmationReview::PreimageSubmit(_)
		) {
			ApprovalPolicy::Prompt
		} else {
			self.approval_policy()
		};
		Ok(self.decide_with_policy(action, detail, ApprovalKind::Action, policy).await !=
			PermissionDecision::Deny)
	}
}

/// Names the product that asked, for the reviews that carry one. A relayed
/// request carries no caller, and saying so is more use than naming nobody.
fn asking(calling_product_id: Option<&ProductId>) -> String {
	match calling_product_id {
		Some(product_id) => format!("Product {product_id}"),
		None => "A paired host".to_string(),
	}
}

fn approval_summary(review: &UserConfirmationReview) -> (&'static str, String) {
	match review {
        UserConfirmationReview::SignPayload(SignPayloadReview::Product {
            calling_product_id,
            request,
        }) => (
            "sign payload",
            format!(
                "{} requested a SCALE payload signature for the {} account.",
                asking(calling_product_id.as_ref()),
                request.account.dot_ns_identifier,
            ),
        ),
        UserConfirmationReview::SignPayload(_) => (
            "sign payload",
            "A product requested a SCALE payload signature.".to_string(),
        ),
        UserConfirmationReview::SignRaw(SignRawReview::Product {
            calling_product_id,
            request,
            watermarked: true,
        }) => (
            "sign raw data",
            format!(
                "{} requested a raw-data signature for the {} account. The payload is hidden here.",
                asking(calling_product_id.as_ref()),
                request.account.dot_ns_identifier,
            ),
        ),
        UserConfirmationReview::SignRaw(
            SignRawReview::Product { watermarked: false, .. }
            | SignRawReview::LegacyAccount { watermarked: false, .. },
        ) => (
            "sign unprotected data",
            "Warning: this signature has no transaction-payload protection and may authorize transactions. The payload is hidden here.".to_string(),
        ),
        UserConfirmationReview::SignRaw(_) => (
            "sign raw data",
            "A product requested a raw-data signature. The payload is hidden here.".to_string(),
        ),
        UserConfirmationReview::SignVrf(review) => (
            "sign VRF transcript",
            format!(
                "Product {} requested a VRF signature for the {} account over {} transcript items.",
                review.calling_product_id,
                review.request.account.dot_ns_identifier,
                review.request.items.len()
            ),
        ),
        UserConfirmationReview::StatementStoreProductSign(review) => (
            "sign statement proof",
            format!(
                "{} requested a Statement Store proof signature for the {} account over a {}-byte payload.",
                asking(review.calling_product_id.as_ref()),
                review.account.dot_ns_identifier,
                review.payload.len()
            ),
        ),
        UserConfirmationReview::CreateTransaction(CreateTransactionReview::Product {
            calling_product_id,
            payload,
        }) => (
            "create transaction",
            format!(
                "{} requested a transaction from the {} account.",
                asking(calling_product_id.as_ref()),
                payload.signer.dot_ns_identifier,
            ),
        ),
        UserConfirmationReview::CreateTransaction(_) => (
            "create transaction",
            "A product requested a transaction from one of your accounts.".to_string(),
        ),
		UserConfirmationReview::PreimageSubmit(review) => (
			"allow this upload",
			format!(
				"Product {} wants to upload {} bytes for account {} on Bulletin network {}. \
				 Allow once, or allow automatic uploads of up to {} bytes, {} times per rolling {} seconds. \
				 Revoke with --revoke-automatic-uploads {}.",
				review.product_id,
				review.size,
				hex::encode(review.root_public_key),
				hex::encode(review.genesis_hash),
				review.automatic_max_bytes,
				review.automatic_max_uploads,
				review.automatic_window_seconds,
				review.product_id,
			),
		),
        UserConfirmationReview::AccountAlias(review) => (
            "derive account alias",
            format!(
                "Product {} requested a contextual account alias.",
                review.calling_product_id
            ),
        ),
        UserConfirmationReview::CreateProof(review) => (
            "create account proof",
            format!(
                "Product {} requested a contextual proof bound to {} bytes.",
                review.calling_product_id,
                review.message.len()
            ),
        ),
        UserConfirmationReview::IdentityDisclosure(review) => (
            "share identity",
            format!(
                "Product {} requested your primary identity.",
                review.product_id
            ),
        ),
        UserConfirmationReview::ResourceAllocation(_) => (
            "allocate resources",
            "A product requested host-managed resources.".to_string(),
        ),
        UserConfirmationReview::AccountAccess(review) => (
            "access another product account",
            format!(
                "Product {} requested access to the {} account.",
                review.requesting_product_id, review.target_product_id
            ),
        ),
        UserConfirmationReview::ProductSubtree(review) => (
            "resolve account subtree",
            format!(
                "Product {} requested its account from your device.",
                review.product_id
            ),
        ),
        UserConfirmationReview::NftPurseDrain(review) => (
            "move NFT purse items",
            format!(
                "Product {} requested to move {} item(s) out of purse {}, owned by {}, to {}.",
                review.calling_product_id,
                review.item_count,
                review.from_purse,
                review.owner,
                drain_destination(&review.destination),
            ),
        ),
        UserConfirmationReview::ChatAuthority(review) => (
            "use your Chat identity",
            format!("Allow {} to use your Chat identity to send and receive messages?", review.product_id),
        ),
        UserConfirmationReview::MainPurseChatPayment(review) => (
            "pay from your main purse",
            format!(
                "Product {} asks to pay {}.{:02} Coinage to {}.\nMaximum debit: {}.{:02} Coinage.\nThis approves only this payment, not future spending.",
                review.calling_product_id,
                review.amount_cents / 100,
                review.amount_cents % 100,
                review.recipient_username.as_deref().unwrap_or("the selected Chat contact"),
                review.max_debit_cents / 100,
                review.max_debit_cents % 100,
            ),
        ),
		UserConfirmationReview::ProfileDisclosure(review) => (
			"allow profile sharing",
			format!(
				"Allow {} to share your profile? The people you share with can view it.",
				review.product_id,
			),
		),
		UserConfirmationReview::Calling(review) => (
			"allow calling",
			format!(
				"Allow {} to make and receive calls? Microphone and camera access are separate.",
				review.product_id,
			),
		),
    }
}

fn drain_destination(destination: &NftPurseDrainDestination) -> String {
	match destination {
		NftPurseDrainDestination::Purse { purse } => format!("purse {purse}"),
		NftPurseDrainDestination::ExternalKey { key } => format!("key 0x{}", hex::encode(key)),
		NftPurseDrainDestination::Cheque => "a cheque".to_owned(),
		NftPurseDrainDestination::Refund => "the sender of a deposited cheque".to_owned(),
	}
}

impl ThemeHost for CliPlatform {
	fn subscribe_theme(
		&self,
	) -> BoxStream<'static, Result<api::HostThemeSubscribeItem, api::GenericError>> {
		Box::pin(stream::once(async {
			Ok(api::HostThemeSubscribeItem {
				name: api::ThemeName::Default,
				variant: api::ThemeVariant::Dark,
			})
		}))
	}
}

impl LocaleHost for CliPlatform {
	fn subscribe_locale(
		&self,
	) -> BoxStream<'static, Result<api::HostLocaleSubscribeItem, api::GenericError>> {
		Box::pin(stream::once(async {
			Ok(api::HostLocaleSubscribeItem { language_tag: "en".to_string(), time_zone: None })
		}))
	}
}

impl PreimageHost for CliPlatform {
	fn lookup_preimage(
		&self,
		key: [u8; 32],
	) -> BoxStream<'static, Result<Option<Vec<u8>>, api::GenericError>> {
		self.bulletin.lookup_preimage(key)
	}
}

#[derive(Serialize, Deserialize)]
struct JsonMap {
	values: HashMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductStorageDocument {
	version: u32,
	product_id: ProductId,
	values: HashMap<String, String>,
}

fn load_product_storage(directory: &Path) -> HashMap<ProductId, HashMap<String, Vec<u8>>> {
	let mut products = HashMap::<ProductId, HashMap<String, Vec<u8>>>::new();

	let entries = match fs::read_dir(directory) {
		Ok(entries) => Some(entries),
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
		Err(error) => {
			tracing::warn!(
				path = %directory.display(),
				%error,
				"could not list per-product CLI storage"
			);
			None
		},
	};
	if let Some(entries) = entries {
		for entry in entries.filter_map(Result::ok) {
			let path = entry.path();
			if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
				continue;
			}
			let Some((product_id, values)) = load_product_storage_file(&path) else {
				continue;
			};
			let expected_path = product_storage_path(directory, &product_id);
			if path != expected_path {
				tracing::warn!(
					path = %path.display(),
					expected = %expected_path.display(),
					"ignored product storage with a non-canonical filename"
				);
				continue;
			}
			products.entry(product_id).or_default().extend(values);
		}
	}

	products
}

fn load_product_storage_file(path: &Path) -> Option<(ProductId, HashMap<String, Vec<u8>>)> {
	let text = fs::read_to_string(path)
		.inspect_err(|error| {
			tracing::warn!(path = %path.display(), %error, "could not read product storage");
		})
		.ok()?;
	let document = serde_json::from_str::<ProductStorageDocument>(&text)
		.inspect_err(|error| {
			tracing::warn!(path = %path.display(), %error, "could not decode product storage");
		})
		.ok()?;
	if document.version != 1 {
		tracing::warn!(
			path = %path.display(),
			version = document.version,
			"unsupported product storage version"
		);
		return None;
	}

	let values = document
		.values
		.into_iter()
		.map(|(key, value)| hex::decode(value).map(|bytes| (key, bytes)))
		.collect::<Result<HashMap<_, _>, _>>()
		.inspect_err(|error| {
			tracing::warn!(
				path = %path.display(),
				%error,
				"product storage contains an invalid value"
			);
		})
		.ok()?;
	Some((document.product_id, values))
}

fn save_product_storage(
	directory: &Path,
	product_id: &ProductId,
	values: &HashMap<String, Vec<u8>>,
) -> Result<(), StorageError> {
	fs::create_dir_all(directory).map_err(|source| StorageError::CreateProductDirectory {
		path: directory.to_path_buf(),
		source,
	})?;
	let document = ProductStorageDocument {
		version: 1,
		product_id: product_id.clone(),
		values: values.iter().map(|(key, value)| (key.clone(), hex::encode(value))).collect(),
	};
	let text = serde_json::to_string_pretty(&document)?;
	atomic_write(&product_storage_path(directory, product_id), text.as_bytes())
}

fn product_storage_path(directory: &Path, product_id: &ProductId) -> PathBuf {
	let mut slug = product_id
		.as_str()
		.chars()
		.map(|character| {
			if character.is_ascii_alphanumeric() || matches!(character, '.' | '-') {
				character
			} else {
				'-'
			}
		})
		.take(48)
		.collect::<String>();
	slug = slug.trim_matches(|character| matches!(character, '.' | '-')).to_string();
	if slug.is_empty() {
		slug.push_str("product");
	}
	let digest = Sha256::digest(product_id.as_str().as_bytes());
	directory.join(format!("{slug}--{}.json", hex::encode(digest)))
}

fn read_string_map(path: &Path) -> std::io::Result<HashMap<String, Vec<u8>>> {
	let text = fs::read_to_string(path)?;
	let json = serde_json::from_str::<JsonMap>(&text)
		.map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
	json.values
		.into_iter()
		.map(|(key, value)| {
			hex::decode(value)
				.map(|bytes| (key, bytes))
				.map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
		})
		.collect()
}

/// Replace a persisted value after its contents have reached the filesystem.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
	let parent = match path.parent() {
		Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
		Some(parent) => parent,
		None => return Err(StorageError::MissingParent { path: path.to_path_buf() }),
	};
	fs::create_dir_all(parent).map_err(|source| StorageError::CreateStorageDirectory { source })?;
	let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("storage.json");
	let temporary_id = NEXT_STORAGE_TEMP_ID.fetch_add(1, Ordering::Relaxed);
	let temporary =
		path.with_file_name(format!(".{name}.{}.{temporary_id}.tmp", std::process::id()));
	let mut file = fs::File::create(&temporary)
		.map_err(|source| StorageError::Create { path: temporary.clone(), source })?;
	file.write_all(bytes)
		.map_err(|source| StorageError::Write { path: temporary.clone(), source })?;
	file.sync_all()
		.map_err(|source| StorageError::Sync { path: temporary.clone(), source })?;
	drop(file);
	#[cfg(windows)]
	if path.exists() {
		fs::remove_file(path)
			.map_err(|source| StorageError::Replace { path: path.to_path_buf(), source })?;
	}
	fs::rename(&temporary, path)
		.map_err(|source| StorageError::Persist { path: path.to_path_buf(), source })?;
	#[cfg(unix)]
	fs::File::open(parent)
		.and_then(|directory| directory.sync_all())
		.map_err(|source| StorageError::SyncDirectory { path: parent.to_path_buf(), source })?;
	Ok(())
}

/// Missing is empty. Malformed or unavailable storage must not discard
/// permission generations or let a write overwrite the unreadable store.
fn read_hex_key_map(path: &Path) -> Result<HashMap<Vec<u8>, Vec<u8>>, StorageError> {
	let values = match read_string_map(path) {
		Ok(values) => values,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
		Err(source) => return Err(StorageError::Read { path: path.to_path_buf(), source }),
	};
	let mut decoded = HashMap::with_capacity(values.len());
	for (key, value) in values {
		let key = hex::decode(key).map_err(|error| StorageError::Read {
			path: path.to_path_buf(),
			source: io::Error::new(io::ErrorKind::InvalidData, error),
		})?;
		if decoded.insert(key, value).is_some() {
			return Err(StorageError::Read {
				path: path.to_path_buf(),
				source: io::Error::new(io::ErrorKind::InvalidData, "duplicate core storage key"),
			});
		}
	}
	Ok(decoded)
}

/// Filter old Calling grants by raw storage-key bytes, never by decoding them
/// as the 0.33 enum. Commit the marker atomically with the cleaned map.
fn retire_media_permission_keys(values: &mut HashMap<Vec<u8>, Vec<u8>>) -> bool {
	if values.contains_key(MEDIA_PERMISSION_MIGRATION_KEY) {
		return false;
	}
	values.retain(|key, _| !is_retired_media_permission_key(key));
	values.insert(MEDIA_PERMISSION_MIGRATION_KEY.to_vec(), Vec::new());
	true
}

/// Migrate and checkpoint raw rows before releasing the CLI storage lock.
fn read_migrated_core_storage(path: &Path) -> Result<(HashMap<Vec<u8>, Vec<u8>>, bool), StorageError> {
	let mut values = read_hex_key_map(path)?;
	let chat_changed = migrate_chat_authority_storage_map(&mut values)
		.map_err(|error| StorageError::Read {
			path: path.to_path_buf(),
			source: io::Error::new(io::ErrorKind::InvalidData, error),
		})?;
	let seity_changed = truapi::seity_storage_migration::migrate_core_storage_map(&mut values)
		.map_err(|reason| StorageError::MigrateCoreStorage { path: path.to_owned(), reason })?;
	use truapi::jam_peer_transport::{PERMISSION_MIGRATION_KEY, is_retired_permission_key};
	let jam_changed = !values.contains_key(PERMISSION_MIGRATION_KEY);
	if jam_changed {
		values.retain(|key, _| !is_retired_permission_key(key));
		values.insert(PERMISSION_MIGRATION_KEY.to_vec(), vec![1]);
	}
	let media_changed = retire_media_permission_keys(&mut values);
	Ok((values, chat_changed || seity_changed || jam_changed || media_changed))
}

/// Directory-safe name for one paired identity's storage namespace.
///
/// The connected id is whatever the dotNS identity yields: a lite username
/// when there is one, otherwise the free-form `full_username`. Only the former is
/// guaranteed to satisfy [`crate::sessions::validate_name`], so a display name
/// like `"Tarik Gul"` is rejected on both the space and the capitals.
///
/// Rejecting cannot mean "keep the previous namespace mounted" — that serves one
/// identity out of another's `state_dir`, core storage and product KV. So an
/// unusable id is replaced by the hex SHA-256 of its bytes, which isolates the
/// session regardless of what the chain returns. Hex is `[0-9a-f]`, so the derived
/// name is itself a legal session name and survives the `validate_name` check on
/// the read path in [`read_current_pairing_user`].
fn pairing_storage_name(user_id: &str) -> std::borrow::Cow<'_, str> {
	if crate::sessions::validate_name(user_id).is_ok() {
		return std::borrow::Cow::Borrowed(user_id);
	}
	std::borrow::Cow::Owned(hex::encode(Sha256::digest(user_id.as_bytes())))
}

const CURRENT_PAIRING_USER_FILE: &str = "current-user";

fn read_current_pairing_user(bootstrap_dir: &Path) -> Option<String> {
	let user_id = fs::read_to_string(bootstrap_dir.join(CURRENT_PAIRING_USER_FILE))
		.ok()?
		.trim()
		.to_string();
	crate::sessions::validate_name(&user_id).ok()?;
	Some(user_id)
}

fn persist_current_pairing_user(bootstrap_dir: &Path, user_id: &str) -> Result<(), StorageError> {
	fs::create_dir_all(bootstrap_dir)
		.map_err(|source| StorageError::Create { path: bootstrap_dir.to_path_buf(), source })?;
	let path = bootstrap_dir.join(CURRENT_PAIRING_USER_FILE);
	let temporary =
		bootstrap_dir.join(format!(".{CURRENT_PAIRING_USER_FILE}.{}.tmp", std::process::id()));
	fs::write(&temporary, format!("{user_id}\n"))
		.map_err(|source| StorageError::Write { path: temporary.clone(), source })?;
	fs::rename(&temporary, &path).map_err(|source| StorageError::Persist { path, source })
}

fn save_hex_key_map(path: &Path, values: &HashMap<Vec<u8>, Vec<u8>>) -> Result<(), StorageError> {
	let json = JsonMap {
		values: values.iter().map(|(key, value)| (hex::encode(key), hex::encode(value))).collect(),
	};
	let text = serde_json::to_string_pretty(&json)?;
	atomic_write(path, text.as_bytes())
}

#[cfg(test)]
mod tests;
