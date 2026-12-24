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
	io::{IsTerminal, Write},
	path::{Path, PathBuf},
	sync::{
		Arc, Mutex,
		atomic::{AtomicU32, Ordering},
	},
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures::stream::{self, BoxStream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
	io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
	sync::Mutex as AsyncMutex,
};
use truapi::{
	BulletinLookup, latest as api,
	platform::{
		AuthState, ChainProvider, ConfirmationBlock, ConfirmationOrigin, ConfirmationTitle,
		ContentReview, CoreStorage, CoreStorageKey, CreateTransactionReview,
		DevicePermissionStatus, Features, HonourNotice, HonourReview, HonourSheet,
		HonourVoteRemoval, HopProvider, JsonRpcConnection, LocaleHost, NativeChatFileExportRequest,
		NativeChatFilePickRequest, NativeChatFilesHost, NativeChatPickedFile, Navigation,
		NftPurseDrainDestination, Notifications, PermissionDecision, PermissionStatusHost,
		Permissions, PreimageHost, ProductContext, ProductId, ProductStorage, ProductStorageKey,
		ProviderError, SessionUiInfo, SignPayloadReview, SignRawReview, ThemeHost,
		UserConfirmation, UserConfirmationReview,
	},
	v01,
};

use crate::{
	bulletin_lookup::BitswapRpc,
	chain::CliChainProvider,
	chat_files::{self, ChatFiles},
	file_access::{self, FileAccess},
	stack_descriptor::Roles,
	terminal_ui::{ApprovalKind, SystemEvent, UiHandle},
};

/// A persistence failure with its filesystem operation or serialization cause.
#[derive(derive_more::Display, derive_more::From, Debug)]
pub enum StorageError {
	/// The stored value could not be serialized.
	#[display("{_0}")]
	#[from]
	Serialize(serde_json::Error),
	/// A storage directory could not be created.
	#[display("create {}", path.display())]
	Create { path: PathBuf, source: std::io::Error },
	/// A storage file could not be replaced with its new contents.
	#[display("{_0}")]
	#[from]
	Write(file_access::WriteError),
	/// A storage file could not be removed.
	#[display("remove {}", path.display())]
	Remove { path: PathBuf, source: std::io::Error },
	/// The navigation transcript could not be appended.
	#[display("could not record navigation in {}", path.display())]
	RecordNavigation { path: PathBuf, source: std::io::Error },
}

impl std::error::Error for StorageError {
	fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
		match self {
			Self::Serialize(source) => std::error::Error::source(source),
			Self::Write(source) => std::error::Error::source(source),
			Self::Create { source, .. } |
			Self::Remove { source, .. } |
			Self::RecordNavigation { source, .. } => Some(source),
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

/// Headless-host platform shared by both roles.
pub struct CliPlatform {
	chain: Arc<CliChainProvider>,
	/// Genesis hashes of the chains this host serves, which
	/// `Features::feature_supported` answers from.
	served_chains: Roles<[u8; 32]>,
	extension_versions: truapi::platform::ExtensionVersionMap,
	product_storage: Mutex<HashMap<ProductId, HashMap<String, Vec<u8>>>>,
	core_storage: Mutex<HashMap<Vec<u8>, Vec<u8>>>,
	/// Device-scoped core slots, kept outside the per-user namespaces that
	/// [`Self::switch_pairing_user_storage`] swaps. Peers address this install
	/// by the key held here, so a user switch must not regenerate it.
	device_storage: Mutex<HashMap<Vec<u8>, Vec<u8>>>,
	product_storage_dir: Mutex<Option<PathBuf>>,
	core_storage_path: Mutex<Option<PathBuf>>,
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
	/// Navigation transcript for destinations accepted by the core.
	navigations_log: Option<PathBuf>,
	ui: Option<UiHandle>,
	/// Serializes interactive CLI prompts so concurrent confirmations don't
	/// interleave on stdin.
	prompt_lock: AsyncMutex<()>,
	/// Decisions for confirmation actions, by action label, from
	/// `TRUAPI_APPROVE_ACTIONS` and `TRUAPI_DECLINE_ACTIONS`. They apply before
	/// the approval policy, so an end-to-end suite can answer an Honour sheet.
	#[cfg(feature = "test-host")]
	action_decisions: HashMap<String, PermissionDecision>,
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
				if let Err(err) = file_access::create_dir_all(&paths.state_dir, FileAccess::Private)
				{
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
		let product_storage = product_storage_dir.as_deref().map_or_default(load_product_storage);
		let core_storage = core_storage_path.as_deref().map_or_default(load_hex_key_map);
		// Anchored to the role-level bootstrap directory rather than the active
		// user's, so switching users keeps this install's device identity.
		let device_storage_path = storage.as_ref().map(|paths| {
			let directory = paths
				.pairing_scope
				.as_ref()
				.map(|scope| scope.bootstrap_dir.clone())
				.unwrap_or_else(|| paths.state_dir.clone());
			if let Err(err) = file_access::create_dir_all(&directory, FileAccess::Private) {
				tracing::warn!(
					path = %directory.display(),
					%err,
					"could not create CLI device storage dir"
				);
			}
			directory.join("device-storage.json")
		});
		let device_storage = device_storage_path.as_deref().map_or_default(load_hex_key_map);

		let chain = Arc::new(CliChainProvider::new(network));
		let bitswap = BitswapRpc::new(Arc::clone(&chain), network.genesis().bulletin);
		Arc::new(Self {
			chain,
			served_chains: network.genesis(),
			extension_versions: network.extension_versions(),
			product_storage: Mutex::new(product_storage),
			core_storage: Mutex::new(core_storage),
			device_storage: Mutex::new(device_storage),
			product_storage_dir: Mutex::new(product_storage_dir),
			core_storage_path: Mutex::new(core_storage_path),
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
			#[cfg(feature = "test-host")]
			action_decisions: parse_action_decisions(
				&std::env::var("TRUAPI_APPROVE_ACTIONS").unwrap_or_default(),
				&std::env::var("TRUAPI_DECLINE_ACTIONS").unwrap_or_default(),
			),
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

	/// Honour decisions and spending from the main purse always prompt.
	fn policy_for(&self, review: &UserConfirmationReview) -> ApprovalPolicy {
		match review {
			UserConfirmationReview::Honour(_) | UserConfirmationReview::MainPurseChatPayment(_) => {
				ApprovalPolicy::Prompt
			},
			_ => self.approval_policy(),
		}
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

	fn persist_device_storage(&self) -> Result<(), StorageError> {
		let Some(path) = self.device_storage_path.as_deref() else {
			return Ok(());
		};
		let storage = self.device_storage.lock().expect("device storage mutex poisoned");
		save_hex_key_map(path, &storage)
	}

	/// Saves the core storage of the user mounted now. The path stays locked
	/// until the save is done, so a user switch cannot move the storage to
	/// another directory in between.
	fn persist_core_storage(&self) -> Result<(), StorageError> {
		let path = self.core_storage_path.lock().expect("core storage path mutex poisoned");
		let Some(path) = path.as_deref() else {
			return Ok(());
		};
		let storage = self.core_storage.lock().expect("core storage mutex poisoned");
		save_hex_key_map(path, &storage)
	}

	/// Current identity-owned state directory (or the pairing bootstrap before
	/// a user has connected).
	pub fn state_dir(&self) -> Option<PathBuf> {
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

	/// Mounts the directory of the pairing user whose account has the root
	/// public key `account`. The directory is named by the account, so a
	/// username that changes, as after a stack wipe, keeps its storage, and
	/// another account that gets the username has its own.
	fn switch_pairing_user_storage(&self, account: truapi::Bytes32) -> Result<(), StorageError> {
		let Some(scope) = &self.pairing_scope else {
			return Ok(());
		};
		let user_id = hex::encode(account);
		let user_id = user_id.as_str();
		let target_state = scope.network_dir.join(format!("{user_id}_pairing_host"));
		let current_state = self.state_dir.lock().expect("state path mutex poisoned").clone();
		if current_state.as_ref() == Some(&target_state) {
			persist_current_pairing_user(&scope.bootstrap_dir, user_id)?;
			return Ok(());
		}

		file_access::create_dir_all(&target_state, FileAccess::Private)
			.map_err(|source| StorageError::Create { path: target_state.clone(), source })?;
		let target_product_dir = target_state.join("storage");
		let target_core_path = target_state.join("core-storage.json");
		let migrating_bootstrap = current_state.as_ref() == Some(&scope.bootstrap_dir);

		// A fresh login writes these values before its account's directory is
		// mounted. Carry only that pairing bootstrap across namespaces; permissions,
		// allowances, and product KV remain isolated to their previous user.
		let transient_keys = [
			CoreStorageKey::AuthSession,
			CoreStorageKey::SessionTimes,
			CoreStorageKey::PairingDeviceIdentity,
			CoreStorageKey::LastProcessedPairingStatement,
		]
		.map(|key| Self::core_key(&key));
		let mut target_products = load_product_storage(&target_product_dir);
		if migrating_bootstrap {
			target_products.extend(
				self.product_storage.lock().expect("product storage mutex poisoned").clone(),
			);
			for (product_id, values) in &target_products {
				save_product_storage(&target_product_dir, product_id, values)?;
			}
		}
		let (written, left_behind) = {
			// Keep the same path -> storage lock order used by persistence so
			// an auth transition cannot deadlock with a concurrent core write.
			let mut core_storage_path =
				self.core_storage_path.lock().expect("core storage path mutex poisoned");
			let mut core_storage = self.core_storage.lock().expect("core storage mutex poisoned");
			let mut target_core = load_hex_key_map(&target_core_path);
			target_core.extend(
				core_storage
					.iter()
					.filter(|(key, _)| migrating_bootstrap || transient_keys.contains(key))
					.map(|(key, value)| (key.clone(), value.clone())),
			);
			// The account's directory and `current-user` take the values before
			// the directory they leave gives them up, so a switch cut short
			// leaves them in both, never in neither. The account is mounted
			// even when that write fails, so it is never served another's
			// storage.
			let written = save_hex_key_map(&target_core_path, &target_core)
				.and_then(|()| persist_current_pairing_user(&scope.bootstrap_dir, user_id));
			let previous_path = core_storage_path.replace(target_core_path);
			let mut previous = std::mem::replace(&mut *core_storage, target_core);
			previous.retain(|key, _| !transient_keys.contains(key));
			let left_behind = previous_path
				.filter(|_| written.is_ok() && !migrating_bootstrap)
				.map(|path| (path, previous));
			(written, left_behind)
		};
		*self.product_storage.lock().expect("product storage mutex poisoned") = target_products;
		*self.product_storage_dir.lock().expect("product storage path mutex poisoned") =
			Some(target_product_dir);
		*self.state_dir.lock().expect("state path mutex poisoned") = Some(target_state);
		if let Some((path, values)) = left_behind &&
			let Err(reason) = save_hex_key_map(&path, &values)
		{
			tracing::warn!(reason = %format!("{:#}", anyhow::Error::new(reason)), path = %path.display(), "could not take the session out of the pairing-host directory left behind");
		}
		written
	}

	pub async fn decide(&self, action: &str, detail: String) -> bool {
		let decision = self
			.decide_with(self.approval_policy(), action, detail, ApprovalKind::Action)
			.await;
		decision != PermissionDecision::Deny
	}

	async fn decide_with(
		&self,
		policy: ApprovalPolicy,
		action: &str,
		detail: String,
		kind: ApprovalKind,
	) -> PermissionDecision {
		let decision = match (self.action_decision(action), policy) {
			(Some(decision), _) => decision,
			(None, ApprovalPolicy::AutoAccept) => {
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
			(None, ApprovalPolicy::Prompt) => {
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

	#[cfg(feature = "test-host")]
	fn action_decision(&self, action: &str) -> Option<PermissionDecision> {
		self.action_decisions.get(action).copied()
	}

	#[cfg(not(feature = "test-host"))]
	fn action_decision(&self, _action: &str) -> Option<PermissionDecision> {
		None
	}
}

/// Decisions by action label. `approve_list` and `decline_list` are
/// comma-separated labels, and a label in both is declined.
#[cfg(feature = "test-host")]
fn parse_action_decisions(
	approve_list: &str,
	decline_list: &str,
) -> HashMap<String, PermissionDecision> {
	let mut decisions = HashMap::new();
	// Declined labels go in last, so they replace an approval of the same label.
	for (labels, decision) in
		[(approve_list, PermissionDecision::AllowOnce), (decline_list, PermissionDecision::Deny)]
	{
		for label in labels.split(',').map(str::trim).filter(|label| !label.is_empty()) {
			decisions.insert(label.to_owned(), decision);
		}
	}
	decisions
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
			"Product {:?} requests attachments for {:?}. Select at most {} file(s).",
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
			"Product {:?} requests export of a {}-byte attachment from {:?}.",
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

/// The product whose store holds `key`.
fn storage_owner(key: &str) -> Result<ProductId, v01::HostLocalStorageReadError> {
	ProductStorageKey::owner_of(key).ok_or_else(|| v01::HostLocalStorageReadError::Unknown {
		reason: format!("{key:?} is not a product storage key"),
	})
}

#[async_trait::async_trait]
impl ProductStorage for CliPlatform {
	async fn read(&self, key: String) -> Result<Option<Vec<u8>>, v01::HostLocalStorageReadError> {
		let owner = storage_owner(&key)?;
		Ok(self
			.product_storage
			.lock()
			.expect("product storage mutex poisoned")
			.get(&owner)
			.and_then(|values| values.get(&key))
			.cloned())
	}

	async fn write(
		&self,
		key: String,
		value: Vec<u8>,
	) -> Result<(), v01::HostLocalStorageReadError> {
		let owner = storage_owner(&key)?;
		let mut storage = self.product_storage.lock().expect("product storage mutex poisoned");
		let values = storage.entry(owner.clone()).or_default();
		values.insert(key, value);
		self.persist_product_storage(&owner, values)?;
		Ok(())
	}

	async fn clear(&self, key: String) -> Result<(), v01::HostLocalStorageReadError> {
		let owner = storage_owner(&key)?;
		let mut storage = self.product_storage.lock().expect("product storage mutex poisoned");
		let values = storage.entry(owner.clone()).or_default();
		values.remove(&key);
		self.persist_product_storage(&owner, values)?;
		Ok(())
	}

	async fn keys(&self, prefix: String) -> Result<Vec<String>, v01::HostLocalStorageReadError> {
		let owner = storage_owner(&prefix)?;
		let storage = self.product_storage.lock().expect("product storage mutex poisoned");
		let Some(values) = storage.get(&owner) else {
			return Ok(Vec::new());
		};
		Ok(values.keys().filter(|key| key.starts_with(&prefix)).cloned().collect())
	}

	async fn clear_product(
		&self,
		product_id: ProductId,
	) -> Result<(), v01::HostLocalStorageReadError> {
		let mut storage = self.product_storage.lock().expect("product storage mutex poisoned");
		storage.remove(&product_id);
		self.remove_product_storage(&product_id)?;
		Ok(())
	}

	fn subscribe_storage(
		&self,
		key: String,
	) -> BoxStream<'static, Result<api::HostLocalStorageChangeItem, api::GenericError>> {
		// TODO: current value only; the CLI never pushes later changes. Needs a
		// per-key broadcast off write/clear for cross-context storage sync.
		let value = ProductStorageKey::owner_of(&key).and_then(|owner| {
			self.product_storage
				.lock()
				.expect("product storage mutex poisoned")
				.get(&owner)
				.and_then(|values| values.get(&key))
				.cloned()
		});
		Box::pin(stream::once(async move { Ok(api::HostLocalStorageChangeItem { value }) }))
	}
}

#[async_trait::async_trait]
impl CoreStorage for CliPlatform {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, api::GenericError> {
		let store =
			if Self::is_device_scoped(&key) { &self.device_storage } else { &self.core_storage };
		Ok(store
			.lock()
			.expect("core storage mutex poisoned")
			.get(&Self::core_key(&key))
			.cloned())
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), api::GenericError> {
		let device_scoped = Self::is_device_scoped(&key);
		{
			let store = if device_scoped { &self.device_storage } else { &self.core_storage };
			store
				.lock()
				.expect("core storage mutex poisoned")
				.insert(Self::core_key(&key), value);
		}
		if device_scoped { self.persist_device_storage() } else { self.persist_core_storage() }?;
		Ok(())
	}

	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), api::GenericError> {
		let device_scoped = Self::is_device_scoped(&key);
		{
			let store = if device_scoped { &self.device_storage } else { &self.core_storage };
			store.lock().expect("core storage mutex poisoned").remove(&Self::core_key(&key));
		}
		if device_scoped { self.persist_device_storage() } else { self.persist_core_storage() }?;
		Ok(())
	}

	async fn compare_exchange_core_storage(
		&self,
		key: CoreStorageKey,
		expected: Option<Vec<u8>>,
		replacement: Vec<u8>,
		_notify_on_success: bool,
	) -> Result<bool, api::GenericError> {
		let device_scoped = Self::is_device_scoped(&key);
		{
			let store = if device_scoped { &self.device_storage } else { &self.core_storage };
			let mut values = store.lock().expect("core storage mutex poisoned");
			let key = Self::core_key(&key);
			if values.get(&key) != expected.as_ref() {
				return Ok(false);
			}
			values.insert(key, replacement);
		}
		if device_scoped { self.persist_device_storage() } else { self.persist_core_storage() }?;
		Ok(true)
	}

	/// Nothing to do: a changed permission is read again only to end calls,
	/// and this host serves none.
	fn core_storage_changed(&self, _key: CoreStorageKey) {}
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
				self.approval_policy(),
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
		Ok(self
			.decide_with(
				self.approval_policy(),
				"remote permission",
				detail,
				ApprovalKind::Permission,
			)
			.await)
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
			let Err(reason) = self.switch_pairing_user_storage(info.public_key)
		{
			let account = hex::encode(info.public_key);
			tracing::warn!(reason = %format!("{:#}", anyhow::Error::new(reason)), %account, "could not switch pairing-host user storage");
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

#[async_trait::async_trait]
impl UserConfirmation for CliPlatform {
	async fn confirm_permission(
		&self,
		review: UserConfirmationReview,
	) -> Result<PermissionDecision, api::GenericError> {
		let (action, detail) = approval_summary(&review);
		Ok(self
			.decide_with(self.policy_for(&review), action, detail, ApprovalKind::Permission)
			.await)
	}

	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, api::GenericError> {
		let (action, detail) = approval_summary(&review);
		let decision = self
			.decide_with(self.policy_for(&review), action, detail, ApprovalKind::Action)
			.await;
		Ok(decision != PermissionDecision::Deny)
	}
}

/// Names the product asking, by the rule every host titles its prompt with.
fn asking(review: &UserConfirmationReview) -> String {
	match review.asking_product() {
		Some(product_id) => format!("Product {product_id}"),
		None => "A connected app".to_string(),
	}
}

fn approval_summary(review: &UserConfirmationReview) -> (&'static str, String) {
	match review {
        UserConfirmationReview::SignPayload(SignPayloadReview::Product { request, .. }) => (
            "sign payload",
            format!(
                "{} requested a SCALE payload signature for the {} account.",
                asking(review),
                request.account.dot_ns_identifier,
            ),
        ),
        UserConfirmationReview::SignPayload(_) => (
            "sign payload",
            "A product requested a SCALE payload signature.".to_string(),
        ),
        UserConfirmationReview::SignRaw(SignRawReview::Product {
            request,
            watermarked: true,
            ..
        }) => (
            "sign raw data",
            format!(
                "{} requested a raw-data signature for the {} account. The payload is hidden here.",
                asking(review),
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
        UserConfirmationReview::StatementStoreProductSign(statement) => (
            "sign statement proof",
            format!(
                "{} requested a Statement Store proof signature for the {} account over a {}-byte payload.",
                asking(review),
                statement.account.dot_ns_identifier,
                statement.payload.len()
            ),
        ),
        UserConfirmationReview::CreateTransaction(CreateTransactionReview::Product {
            payload,
            ..
        }) => (
            "create transaction",
            format!(
                "{} requested a transaction from the {} account.",
                asking(review),
                payload.signer.dot_ns_identifier,
            ),
        ),
        UserConfirmationReview::CreateTransaction(_) => (
            "create transaction",
            "A product requested a transaction from one of your accounts.".to_string(),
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
            "use Chat identity authority",
            format!(
                "Product {} requested permission to bind its device account to your wallet Chat identity and encrypt or decrypt Chat routing data.",
                review.product_id
            ),
        ),
        UserConfirmationReview::MainPurseChatPayment(review) => (
            "pay from your main purse",
            format!(
                "Product {:?} requests {}.{:02} Coinage for {:?} (identity 0x{}).\nMaximum main-purse debit: {}.{:02} Coinage.\nChain genesis: 0x{}.\nCoinage asset: {}.\nPayment operation: 0x{}.\nThis approves only this payment, not future spending.",
                review.calling_product_id,
                review.amount_cents / 100,
                review.amount_cents % 100,
                review.recipient_username.as_deref().unwrap_or("unnamed recipient"),
                hex::encode(review.recipient_identity),
                review.max_debit_cents / 100,
                review.max_debit_cents % 100,
                hex::encode(review.genesis_hash),
                review.coinage_instance_id.map_or_else(|| "legacy single asset".to_string(), |id| format!("instance {id}")),
                hex::encode(review.operation_id),
            ),
        ),
        UserConfirmationReview::ProfileDisclosure(review) => (
            "share your profile with your Chat contacts",
            format!(
                "Product {} requested permission to share a reference to your profile with every Chat contact. Contacts who receive it can read that profile.",
                review.product_id
            ),
        ),
        UserConfirmationReview::Content(content) => {
            ("confirm call", format!("{} requested {}", asking(review), content_summary(content)))
        },
        UserConfirmationReview::Honour(review) => describe_honour_review(review),
        UserConfirmationReview::Calling(review) => (
            "allow calling",
            format!(
                "Allow calls in {}. Microphone and camera access are separate choices.",
                review.product_id,
            ),
        ),
    }
}

/// What a review the core rendered asks for, followed by its details.
fn content_summary(content: &ContentReview) -> String {
	let ConfirmationTitle::Call { pallet_name, call_name } = &content.title;
	let ConfirmationOrigin::ProductAccount(account) = &content.origin;
	let details: Vec<&str> = content
		.blocks
		.iter()
		.map(|ConfirmationBlock::Text(text)| text.as_str())
		.collect();
	format!(
		"{pallet_name}.{call_name} from the {} account.\n\n{}",
		account.dot_ns_identifier,
		details.join("\n"),
	)
}

/// The label and the text of an Honour sheet. Approving a notice
/// acknowledges why the request was not submitted.
fn describe_honour_review(review: &HonourReview) -> (&'static str, String) {
	let subject = match &review.subject {
		api::HonourSubject::DotNs(name) => name.to_string(),
		api::HonourSubject::Tag(tag) => format!("#{tag}"),
		api::HonourSubject::Item { scope, id } => format!("{scope}/{id}"),
	};
	let (label, requested) = match review.action {
		api::HonourAction::Vote(direction) => {
			("cast Honour vote", format!("to vote {} on {subject}", direction_word(direction)))
		},
		api::HonourAction::Clear => {
			("clear Honour vote", format!("to clear your vote on {subject}"))
		},
	};
	let request_line = format!("Product {} requested {requested}.", review.calling_product_id);
	match &review.sheet {
		HonourSheet::Notice { reason } => (
			"acknowledge Honour notice",
			format!("{request_line} Not submitted: {}.", notice_text(reason)),
		),
		HonourSheet::Confirm { removal } => {
			let removal_text = match removal {
				None => String::new(),
				Some(HonourVoteRemoval::SameSubject { direction, vote_time }) => format!(
					" It removes your vote {} on it, cast at Unix time {vote_time}.",
					direction_word(*direction)
				),
				Some(HonourVoteRemoval::OtherSubject { direction, vote_time }) => format!(
					" It removes your vote {} on another subject, cast at Unix time {vote_time}.",
					direction_word(*direction)
				),
			};
			(label, format!("{request_line}{removal_text}"))
		},
	}
}

fn direction_word(direction: api::HonourDirection) -> &'static str {
	match direction {
		api::HonourDirection::Up => "up",
		api::HonourDirection::Down => "down",
	}
}

fn notice_text(reason: &HonourNotice) -> String {
	match reason {
		HonourNotice::AlreadyVoted => "you already voted on it".to_owned(),
		HonourNotice::ChangeTooSoon { available_at } => {
			format!("you can change your vote from Unix time {available_at}")
		},
		HonourNotice::NoPointAvailable { available_at } => {
			format!("you can vote again from Unix time {available_at}")
		},
		HonourNotice::NotVoted => "you have no vote on it".to_owned(),
		HonourNotice::ClearTooSoon { available_at } => {
			format!("you can clear your vote from Unix time {available_at}")
		},
		HonourNotice::InProgress => "a vote on it is in progress".to_owned(),
		HonourNotice::NotEligible => "only verified people can vote".to_owned(),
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

/// One product's stored values. Version 2 keys each value by the key the core
/// hands the host, which names its wallet. Version 1 keys each by the
/// product's own key, which the core reads as an unscoped key.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductStorageDocument {
	version: u32,
	product_id: ProductId,
	values: HashMap<String, String>,
}

const PRODUCT_STORAGE_DOCUMENT_VERSION: u32 = 2;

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
	// A version 1 document keys each value by the product's own key, which
	// the core reads under the product's unscoped key and moves into a scope.
	let key_prefix = match document.version {
		1 => ProductStorageKey::unscoped_owner_prefix(&document.product_id),
		PRODUCT_STORAGE_DOCUMENT_VERSION => String::new(),
		version => {
			tracing::warn!(path = %path.display(), version, "unsupported product storage version");
			return None;
		},
	};

	let values = document
		.values
		.into_iter()
		.map(|(key, value)| hex::decode(value).map(|bytes| (format!("{key_prefix}{key}"), bytes)))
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
	let document = ProductStorageDocument {
		version: PRODUCT_STORAGE_DOCUMENT_VERSION,
		product_id: product_id.clone(),
		values: values.iter().map(|(key, value)| (key.clone(), hex::encode(value))).collect(),
	};
	let text = serde_json::to_string_pretty(&document)?;
	let path = product_storage_path(directory, product_id);
	file_access::write_atomically(&path, text.as_bytes(), FileAccess::Private)?;
	Ok(())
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

/// Extension appended to a storage file that could not be read, so its contents
/// survive for manual recovery.
const UNREADABLE_SUFFIX: &str = "unreadable";

/// Load a storage file, treating an unreadable one as empty.
///
/// `read_string_map` collects into a `Result`, so one undecodable value fails the
/// whole file. Returning an empty map on that would be silently destructive: the
/// caller's next write persists the empty map over the file, taking every intact
/// entry with it — including keys this run never touched. So the file is first
/// moved aside to `<name>.unreadable`, which keeps the data recoverable and makes
/// the warning actionable.
fn load_string_map(path: &Path) -> HashMap<String, Vec<u8>> {
	match read_string_map(path) {
		Ok(values) => values,
		Err(err) if err.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
		Err(err) => {
			let preserved = path.with_extension(UNREADABLE_SUFFIX);
			match fs::rename(path, &preserved) {
				Ok(()) => {
					tracing::warn!(
						path = %path.display(),
						preserved = %preserved.display(),
						%err,
						"could not read CLI storage; moved it aside and started empty"
					)
				},
				Err(rename_err) => {
					tracing::warn!(
						path = %path.display(),
						%err,
						%rename_err,
						"could not read CLI storage, and could not move it aside; \
						 the next write will overwrite it"
					)
				},
			}
			HashMap::new()
		},
	}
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

fn save_string_map(path: &Path, values: &HashMap<String, Vec<u8>>) -> Result<(), StorageError> {
	let json = JsonMap {
		values: values.iter().map(|(key, value)| (key.clone(), hex::encode(value))).collect(),
	};
	let text = serde_json::to_string_pretty(&json)?;
	file_access::write_atomically(path, text.as_bytes(), FileAccess::Private)?;
	Ok(())
}

fn load_hex_key_map(path: &Path) -> HashMap<Vec<u8>, Vec<u8>> {
	load_string_map(path)
		.into_iter()
		.filter_map(|(key, value)| hex::decode(key).ok().map(|decoded| (decoded, value)))
		.collect()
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
	let path = bootstrap_dir.join(CURRENT_PAIRING_USER_FILE);
	file_access::write_atomically(&path, format!("{user_id}\n").as_bytes(), FileAccess::Private)?;
	Ok(())
}

fn save_hex_key_map(path: &Path, values: &HashMap<Vec<u8>, Vec<u8>>) -> Result<(), StorageError> {
	let keyed: HashMap<String, Vec<u8>> =
		values.iter().map(|(key, value)| (hex::encode(key), value.clone())).collect();
	save_string_map(path, &keyed)
}

#[cfg(test)]
mod tests;
