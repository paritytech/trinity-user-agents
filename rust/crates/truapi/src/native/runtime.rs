use std::{
	collections::HashMap,
	sync::{
		Arc, Mutex, OnceLock, Weak,
		atomic::{AtomicBool, Ordering},
	},
};

use crate::{
	logging::{HOST_SINK_DETAIL_MAX_CHARS, truncate_to_chars},
	markers,
	platform::{
		CoinageWalletHost, CoreAdmin, ExecutableKind, PermissionAuthorizationRequest,
		PermissionAuthorizationStatus, ProductContext, ProductId, SigningHostConfig, StackRefresh,
		StackStatus,
	},
	time::{RealTimer, SystemClock},
};
use futures::StreamExt;
use parity_scale_codec::{Compact, Decode, Encode};
use truapi::{Bytes32, latest, v01, versioned::IntoLatest};

use super::{
	materials::{NativeMaterialsObserver, NativeMaterialsResolution, resolve_materials},
	pocket::{NativePocketObserver, card_side, keeping_faces, observe_pocket_cards},
	public_profile::NativePublicProfileObserver,
	reject_undecodable_deeplink,
	renderer::{NativeRendererObserver, NativeSubscription, observe_renderer},
	ws_bridge::{BridgeLogger, SharedWsBridge, WsBridgeEndpoint, WsBridgeStartError},
};
use crate::{
	HostRuntime, ImageError, ImageReference, LoadedImage, PairedSsoPeer,
	PublicProfileResolutionOptions, ResponderExit, SigningHost, Spawner,
	durable::RecoveryError,
	host_internal::{
		permissions::TemporaryPermissions,
		sso_messages::{RemoteMessage, RemoteMessageData, v1},
	},
	host_logic::root_entropy::RootEntropy,
	pocket_cards::{PocketAddError, PocketCardRemoval, PocketCardSide, PocketCards},
	runtime::{AnnouncedPairing, SsoAccountHolderService, sso_remote::sso_message_id},
	store::{Db, core_db_config},
};

#[cfg(doc)]
use super::parse_pairing_deeplink;
use super::{
	callbacks::{
		HostCallbacks, NativeBalanceCallbacks, NativeChatCallbacks, NativeCoinageCallbacks,
		NativeContactsCallbacks, NativeFundingCallbacks, NativeGameCallbacks, NativePaymentCallbacks,
		NativeScannerCallbacks, NativeStackCallbacks, NativeTopUpCallbacks,
	},
	config::{
		BundledStack, HostRuntimeConfig, NativeResolvedHostRuntimeConfig, NativeRuntimeConfigError,
		ProductExecutionConfig,
	},
	errors::{HostRejection, NativeCoreDatabaseError},
	events::NativeEventBus,
	executor::shared_native_executor,
	platform::{
		BalanceCallbackPlatform, CallbackPlatform, ChatCallbackPlatform, ContactsCallbackPlatform,
		FundingCallbackPlatform, GameCallbackPlatform, NativeCoinageCallbackPlatform,
		PaymentCallbackPlatform, ScannerCallbackPlatform, StackCallbackHost, TopUpCallbackPlatform,
	},
};
use super::media::{MediaCallbackPlatform, NativeMediaCallbacks};
#[cfg(doc)]
use crate::WorkerTransition;

mod seity_storage_migration;

/// One persisted canonical permission decision shown by native host settings.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PermissionAuthorizationEntry {
	/// Permission request in its existing canonical storage scope.
	pub request: PermissionAuthorizationRequest,
	/// Persisted decision, including an explicit reset tombstone.
	pub status: PermissionAuthorizationStatus,
}

/// Carries both kinds of core traffic to one host's callbacks.
///
/// The callbacks are held weakly, so a line in flight cannot resurrect a host
/// being torn down, and a host that has gone simply stops receiving.
struct CallbackSink {
	callbacks: std::sync::Weak<dyn HostCallbacks>,
}

impl crate::logging::HostSink for CallbackSink {
	fn log(&self, marker: &str, detail: &str) {
		if let Some(callbacks) = self.callbacks.upgrade() {
			callbacks.on_core_log(marker.to_string(), detail.to_string());
		}
	}

	fn event(&self, marker: &str, attributes: Vec<crate::logging::CoreAttribute>) {
		if let Some(callbacks) = self.callbacks.upgrade() {
			callbacks.on_core_event(marker.to_string(), attributes);
		}
	}
}

/// Process-owned native TrUAPI runtime shared by all executable connections.
#[derive(uniffi::Object)]
pub struct NativeTrUApiHostRuntime {
	runtime: Arc<HostRuntime<SigningHost>>,
	events: Arc<NativeEventBus>,
	spawner: Spawner,
	ws_bridge: Arc<SharedWsBridge>,
	/// The one Worker execution per product; opening another replaces it.
	worker_executions: Mutex<HashMap<ProductId, Weak<NativeProductExecution>>>,
	callbacks: Arc<dyn HostCallbacks>,
	executions: parking_lot::Mutex<Vec<Weak<NativeProductExecution>>>,
	/// The host's top-up engine, once installed, which later statuses are
	/// pushed through.
	top_up: OnceLock<Arc<TopUpCallbackPlatform>>,
	/// The payment engine statuses are pushed to, once installed.
	payments: OnceLock<Arc<PaymentCallbackPlatform>>,
	/// The balance view changes are pushed to, once installed.
	balance: OnceLock<Arc<BalanceCallbackPlatform>>,
	/// The Pocket collection, shared with every product execution.
	pocket: PocketCards,
	/// The stack the runtime runs and the refresh of its descriptor.
	stack_refresh: StackRefresh,
	/// The core database directory, which holds the funding resume marker.
	database_directory: std::path::PathBuf,
	/// Forwards core warnings to the host of this runtime until the runtime drops.
	_host_sink: crate::logging::HostSinkRegistration,
}

impl NativeTrUApiHostRuntime {
	/// Construct a host runtime using built-in Rust custody.
	pub fn with_runtime_config(
		callbacks: Arc<dyn HostCallbacks>,
		runtime_config: HostRuntimeConfig,
	) -> Result<Arc<Self>, NativeRuntimeConfigError> {
		Self::with_runtime_config_and_wallet(callbacks, runtime_config, None)
	}

	fn from_resolved(
		callbacks: Arc<dyn HostCallbacks>,
		runtime_config: NativeResolvedHostRuntimeConfig,
		native_wallet: Option<Arc<dyn NativeCoinageCallbacks>>,
		log_marker: &str,
		log_detail: &str,
	) -> Result<Arc<Self>, NativeRuntimeConfigError> {
		crate::logging::init();
		// Installed before the rest of startup, so the warnings raised on the way
		// up reach this host rather than falling in a gap. A runtime that does
		// not finish starting puts back the sink it displaced as its
		// registration drops, so a failed start cannot silence a host that is
		// already running.
		//
		// Events the core addresses to a host, and its warnings, reach this log
		// regardless of the trace level, which defaults to ERROR and so drops
		// everything the core would otherwise say about itself. The callbacks are
		// held weakly so a line in flight cannot resurrect a host being torn down.
		let host_sink = crate::logging::set_host_sink(Arc::new(CallbackSink {
			callbacks: Arc::downgrade(&callbacks),
		}));
		// Raised through tracing rather than called directly, so a host log
		// carries proof that the layer forwarding to this sink is alive. A host
		// that reaches a later condition and sees nothing can tell a quiet core
		// from a channel that was never wired.
		tracing::info!(
			target: markers::CORE_STARTED.target,
			"truapi {} is logging to this host",
			env!("CARGO_PKG_VERSION"),
		);
		callbacks.on_core_log(log_marker.to_string(), log_detail.to_string());
		let executor = shared_native_executor().map_err(|err| {
			NativeRuntimeConfigError::RuntimeUnavailable { reason: err.to_string() }
		})?;
		futures::executor::block_on(migrate_permission_storage(callbacks.as_ref()))?;
		let directory = &runtime_config.database_directory;
		let unavailable =
			|err: crate::store::DbError| NativeRuntimeConfigError::DatabaseUnavailable {
				reason: format!("{}: {err}", directory.display()),
			};
		let core_db = futures::executor::block_on(Db::open(core_db_config(directory)))
			.map_err(unavailable)?;
		let pocket = futures::executor::block_on(PocketCards::open(
			core_db.clone(),
			runtime_config.pinned_pocket_cards,
		))
		.map_err(unavailable)?;
		let BundledStack { pointer, descriptor, allows_reserved_values } = &runtime_config.stack;
		let stack_refresh = futures::executor::block_on(StackRefresh::load(
			pointer,
			descriptor,
			*allows_reserved_values,
			Box::new(core_db.clone()),
			Arc::new(RealTimer),
			Box::new(SystemClock),
		))?;
		let stack = stack_refresh.stack();
		let signed_instance = stack.coinage().map(|coinage| coinage.instance);
		if let (Some(configured), Some(signed)) = (runtime_config.coinage_instance_id, signed_instance)
			&& configured != signed
		{
			return Err(NativeRuntimeConfigError::Invalid {
				reason: format!("coinage_instance_id {configured} disagrees with signed stack instance {signed}"),
			});
		}
		let signing = SigningHostConfig {
			host: runtime_config.host,
			stack,
			materials_enabled: runtime_config.materials_enabled,
			coinage_instance_id: runtime_config.coinage_instance_id,
		};
		let events = Arc::new(NativeEventBus::default());
		let platform = Arc::new(CallbackPlatform {
			callbacks: callbacks.clone(),
			events: events.clone(),
			storage_events: events.clone(),
			permission_callbacks: callbacks.clone(),
			permission_tld: signing.stack.tld().to_owned(),
		});
		let spawner = executor.spawner();
		let native_wallet = native_wallet.map(|callbacks| -> Arc<dyn CoinageWalletHost> {
			Arc::new(NativeCoinageCallbackPlatform { callbacks })
		});
		let runtime = Arc::new(HostRuntime::<SigningHost>::with_wallet(
			platform.clone(),
			signing,
			spawner.clone(),
			None,
			None,
			native_wallet,
		));
		assert!(
			runtime.set_identity_backend_host(platform.clone()),
			"a freshly built runtime installs its identity backend once"
		);
		assert!(
			runtime.set_permission_status_host(platform.clone()),
			"a freshly built runtime installs its permission status host once"
		);
		assert!(
			runtime.worker_ledger().install_worker_controller(platform.clone()),
			"a freshly built runtime installs its worker controller once"
		);
		assert!(
			runtime.set_durable_work_observer(platform.clone()),
			"a freshly built runtime installs its durable work observer once"
		);
		assert!(
			runtime.set_device_pairing_observer(platform.clone()),
			"a freshly built runtime installs its device pairing observer once"
		);
		assert!(
			runtime.set_core_db(core_db),
			"a freshly built runtime installs its core database once"
		);
		assert!(
			runtime.set_installation_provider(platform.clone()),
			"a freshly built runtime installs its installation provider once"
		);
		assert!(
			runtime.set_encrypted_storage(platform),
			"a freshly built runtime installs its encrypted storage once"
		);
		runtime.start_core_services();
		if let Some(secret) = runtime_config.device_encryption_key {
			futures::executor::block_on(runtime.adopt_device_encryption_key(secret)).map_err(
				|err| NativeRuntimeConfigError::DeviceEncryptionKeyAdoption { reason: err.reason },
			)?;
		}
		if let Some(secret) = runtime_config.local_session_secret {
			futures::executor::block_on(runtime.activate_local_session_with_identity(
				RootEntropy::new(secret),
				runtime_config.local_session_lite_username,
			))
			.map_err(|err| NativeRuntimeConfigError::LocalSessionActivation {
				reason: err.reason,
			})?;
		}
		Ok(Arc::new(Self {
			runtime,
			events,
			callbacks: callbacks.clone(),
			executions: parking_lot::Mutex::new(Vec::new()),
			spawner,
			ws_bridge: Arc::new(SharedWsBridge::new(Arc::new(move |marker, detail| {
				forward_bridge_line(callbacks.as_ref(), marker, detail);
			}))),
			worker_executions: Mutex::new(HashMap::new()),
			top_up: OnceLock::new(),
			payments: OnceLock::new(),
			balance: OnceLock::new(),
			pocket,
			stack_refresh,
			database_directory: runtime_config.database_directory.clone(),
			_host_sink: host_sink,
		}))
	}

	fn open_product_execution_with_callbacks(
		&self,
		callbacks: Arc<dyn HostCallbacks>,
		chat_callbacks: Option<Arc<dyn NativeChatCallbacks>>,
		game_callbacks: Option<Arc<dyn NativeGameCallbacks>>,
		media_callbacks: Option<Arc<dyn NativeMediaCallbacks>>,
		product: ProductContext,
	) -> Arc<NativeProductExecution> {
		let events = Arc::new(NativeEventBus::default());
		let callback_platform = Arc::new(CallbackPlatform {
			callbacks: callbacks.clone(),
			events: events.clone(),
			storage_events: self.events.clone(),
			permission_callbacks: self.callbacks.clone(),
			permission_tld: self.stack_refresh.stack().tld().to_owned(),
		});
		let permission_status: Arc<dyn crate::platform::PermissionStatusHost> =
			callback_platform.clone();
		let expanded_card: Arc<dyn crate::platform::ExpandedCardHost> = callback_platform.clone();
		let platform: Arc<dyn crate::platform::Platform> = callback_platform;
		let chat: Option<Arc<dyn crate::platform::ChatPlatform>> =
			chat_callbacks.map(|chat| -> Arc<dyn crate::platform::ChatPlatform> {
				Arc::new(ChatCallbackPlatform { chat, events: events.clone() })
			});
		let game: Option<Arc<dyn crate::platform::GamePlatform>> =
			game_callbacks.map(|game| -> Arc<dyn crate::platform::GamePlatform> {
				Arc::new(GameCallbackPlatform { game })
			});
		let media = media_callbacks.map(|callbacks| -> Arc<dyn crate::platform::MediaPlatform> {
			Arc::new(MediaCallbackPlatform { callbacks })
		});
		let execution = Arc::new(NativeProductExecution {
			runtime: self.runtime.clone(),
			product: product.clone(),
			platform,
			chat,
			pocket: self.pocket.clone(),
			game,
			media,
			permission_status,
			expanded_card,
			permission_grants: Arc::new(TemporaryPermissions::default()),
			events,
			shared_events: self.events.clone(),
			spawner: self.spawner.clone(),
			callbacks,
			closed: AtomicBool::new(false),
			chat_connection: Arc::new(crate::runtime::ActionChannel::chat()),
			renderer_connection: Arc::new(crate::runtime::ActionChannel::renderer()),
			renderer_failures: Arc::new(crate::runtime::ActionChannel::renderer_failures()),
			ws_bridge: self.ws_bridge.clone(),
			bridge_token: Mutex::new(None),
			product_control: Arc::new(Mutex::new(None)),
		});
		{
			let mut executions = self.executions.lock();
			executions.retain(|entry| entry.strong_count() != 0);
			executions.push(Arc::downgrade(&execution));
		}

		if product.execution_kind == ExecutableKind::Worker {
			let previous = self
				.worker_executions
				.lock()
				.expect("native worker execution registry mutex poisoned")
				.insert(product.product_id, Arc::downgrade(&execution))
				.and_then(|previous| previous.upgrade());
			if let Some(previous) = previous {
				previous.shutdown();
			}
		}

		execution
	}

	fn close_permission_executions(
		&self,
		product_id: &ProductId,
		request: &PermissionAuthorizationRequest,
	) {
		let account_access =
			matches!(request, PermissionAuthorizationRequest::AccountAccess { .. });
		if account_access {
			self.runtime.forget_account_access_once_for(product_id);
		}
		let executions: Vec<_> = self
			.executions
			.lock()
			.iter()
			.filter_map(Weak::upgrade)
			.filter(|execution| {
				&execution.product.product_id == product_id ||
					(account_access &&
						execution.product.product_id.bare_label() == product_id.bare_label())
			})
			.collect();
		for execution in executions {
			execution.shutdown();
			if &execution.product.product_id != product_id {
				self.callbacks
					.permission_authorizations_changed(execution.product.product_id.clone());
			}
		}
		// Storage notifications precede shutdown; this final notification lets
		// shells dispose WebViews/media owned by now-closed executions.
		self.callbacks.permission_authorizations_changed(product_id.clone());
	}

	async fn permission_storage_keys(
		&self,
	) -> Result<Vec<crate::platform::CoreStorageKey>, HostRejection> {
		self.callbacks
			.core_storage_keys()
			.await?
			.into_iter()
			// Only typed permission rows, never raw migration checkpoints.
			.filter(|encoded| encoded.first() == Some(&2))
			.map(|encoded| {
				let mut input = encoded.as_slice();
				let key = crate::platform::CoreStorageKey::decode(&mut input).map_err(|_| {
					HostRejection::Rejected { reason: "invalid encoded core storage key".into() }
				})?;
				if !input.is_empty() {
					return Err(HostRejection::Rejected {
						reason: "trailing core storage key bytes".into(),
					});
				}
				Ok(key)
			})
			.collect()
	}

	fn require_permission_network(&self, product_id: &ProductId) -> Result<(), HostRejection> {
		let stack = self.stack_refresh.stack();
		if product_id.matches_network(stack.tld()) {
			Ok(())
		} else {
			Err(HostRejection::Rejected {
				reason: format!("Product {product_id} is not on the {} stack", stack.tld()),
			})
		}
	}

	fn require_permission_request_network(
		&self,
		request: &PermissionAuthorizationRequest,
	) -> Result<(), HostRejection> {
		match request {
			PermissionAuthorizationRequest::AccountAccess { target_product_id } => {
				self.require_permission_network(target_product_id)
			},
			_ => Ok(()),
		}
	}

}

async fn retire_legacy_jam_permission_rows(
	callbacks: &dyn HostCallbacks,
) -> Result<(), HostRejection> {
	use crate::jam_peer_transport::{PERMISSION_MIGRATION_KEY, is_retired_permission_key};

	if callbacks.core_storage_read(PERMISSION_MIGRATION_KEY.to_vec()).await?.is_some() {
		return Ok(());
	}
	for key in callbacks.core_storage_keys().await? {
		if is_retired_permission_key(&key) {
			callbacks.core_storage_clear(key).await?;
		}
	}
	callbacks.core_storage_write(PERMISSION_MIGRATION_KEY.to_vec(), vec![1]).await
}

async fn migrate_permission_storage(
	callbacks: &dyn HostCallbacks,
) -> Result<(), NativeRuntimeConfigError> {
	// Serialize startup migrations before any new permission decisions are accepted.
	static MIGRATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
	let _migration = MIGRATION.lock().await;
	migrate_chat_authority_permissions(callbacks).await.map_err(|err| {
		NativeRuntimeConfigError::RuntimeUnavailable {
			reason: format!("could not migrate Chat authority permissions: {err}"),
		}
	})?;
	seity_storage_migration::migrate(callbacks).await.map_err(|err| {
		NativeRuntimeConfigError::RuntimeUnavailable {
			reason: format!("could not migrate Seity profile storage: {err}"),
		}
	})?;
	retire_legacy_jam_permission_rows(callbacks).await.map_err(|err| {
		NativeRuntimeConfigError::RuntimeUnavailable {
			reason: format!("could not migrate JAM peer permissions: {err}"),
		}
	})?;
	retire_legacy_media_permission_rows(callbacks).await.map_err(|err| {
		NativeRuntimeConfigError::RuntimeUnavailable {
			reason: format!("could not migrate Calling permissions: {err}"),
		}
	})
}

async fn retire_legacy_media_permission_rows(
	callbacks: &dyn HostCallbacks,
) -> Result<(), HostRejection> {
	use super::{MEDIA_PERMISSION_MIGRATION_KEY, is_retired_media_permission_key};

	if callbacks.core_storage_read(MEDIA_PERMISSION_MIGRATION_KEY.to_vec()).await?.is_some() {
		return Ok(());
	}
	for key in callbacks.core_storage_keys().await? {
		if is_retired_media_permission_key(&key) {
			callbacks.core_storage_clear(key).await?;
		}
	}
	callbacks.core_storage_write(MEDIA_PERMISSION_MIGRATION_KEY.to_vec(), vec![1]).await
}

/// Raw checkpoint key for the one-time migration of pre-0.33 Chat consent.
pub const CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY: &[u8] = b"chat-authority-permission-tags/v033";
const CHAT_AUTHORITY_TAG: u8 = 9;
const INVALID_DEPLOYED_CHAT_DECISION: &str = "invalid deployed Chat authority decision";

fn is_deployed_chat_authority_key(encoded: &[u8]) -> bool {
	// #1217 stored PermissionAuthorization (2), a SCALE string, then the
	// unit ChatAuthority (4). A 0.33 CrossProductSignature has a required
	// target string and signature kind after the 4, so never admit a tail.
	let [2, encoded_scope @ .., 4] = encoded else {
		return false;
	};
	let mut scope = encoded_scope;
	let Ok(Compact(len)) = Compact::<u32>::decode(&mut scope) else {
		return false;
	};
	scope.len() == len as usize && std::str::from_utf8(scope).is_ok()
}

fn is_deployed_chat_decision(value: &[u8]) -> bool {
	matches!(value, [0] | [1] | [2])
}

/// Migrate a raw, lock-held storage snapshot before an atomic checkpoint.
///
/// Returns whether to persist the snapshot. An invalid deployed decision
/// leaves the entire snapshot and its migration marker untouched.
pub fn migrate_chat_authority_storage_map(
	values: &mut HashMap<Vec<u8>, Vec<u8>>,
) -> Result<bool, &'static str> {
	if values.contains_key(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY) {
		return Ok(false);
	}
	let mut legacy = Vec::new();
	for (key, value) in values.iter() {
		if is_deployed_chat_authority_key(key) {
			if !is_deployed_chat_decision(value) {
				return Err(INVALID_DEPLOYED_CHAT_DECISION);
			}
			legacy.push(key.clone());
		}
	}
	for mut key in legacy {
		let value = values.remove(&key).expect("key was collected from this snapshot");
		let tag = key.len() - 1;
		key[tag] = CHAT_AUTHORITY_TAG;
		values.entry(key).or_insert(value);
	}
	values.insert(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY.to_vec(), vec![1]);
	Ok(true)
}

async fn migrate_chat_authority_permissions(
	callbacks: &dyn HostCallbacks,
) -> Result<(), HostRejection> {
	if callbacks.core_storage_read(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY.to_vec()).await?.is_some() {
		return Ok(());
	}
	for key in callbacks.core_storage_keys().await? {
		if !is_deployed_chat_authority_key(&key) {
			continue;
		}
		let Some(value) = callbacks.core_storage_read(key.clone()).await? else {
			continue;
		};
		if !is_deployed_chat_decision(&value) {
			return Err(HostRejection::Rejected { reason: INVALID_DEPLOYED_CHAT_DECISION.into() });
		}
		let mut canonical = key.clone();
		canonical[key.len() - 1] = CHAT_AUTHORITY_TAG;
		// Copy before deleting. On a retry, or if a newer decision already
		// exists, keep the canonical row, including a denial or reset.
		if callbacks.core_storage_read(canonical.clone()).await?.is_none() {
			callbacks.core_storage_write(canonical, value).await?;
		}
		callbacks.core_storage_clear(key).await?;
	}
	callbacks.core_storage_write(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY.to_vec(), vec![1]).await
}

/// A refused pairing call on the signing host's responder side.
///
/// The two variants differ in what the host still owes the peer, which is why
/// they are told apart here rather than by reading `reason`.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum NativePairingError {
	/// The deeplink carries no pairing proposal.
	///
	/// Purely local: nothing was announced, no renewal target was tracked and
	/// no peer is waiting, so there is nothing to undo and nobody to notify.
	#[error("{reason}")]
	UndecodableDeeplink {
		/// Human-readable rejection reason.
		reason: String,
	},
	/// The core refused a call it had already decoded the peer for.
	///
	/// A peer that was announced is still waiting on a
	/// [`NativeTrUApiHostRuntime::notify_pairing_failed`], and a renewal
	/// target tracked for it is still tracked.
	#[error("{reason}")]
	Rejected {
		/// Human-readable rejection reason.
		reason: String,
	},
}

impl From<v01::GenericError> for NativePairingError {
	fn from(error: v01::GenericError) -> Self {
		Self::Rejected { reason: error.reason }
	}
}

/// Handle to a pairing this host has told the peer it is working on, taken
/// back by [`NativeTrUApiHostRuntime::notify_pairing_failed`].
///
/// Opaque on purpose. The value carries the responder statement secret the
/// first notice was signed with, so that the second is signed by the same
/// account even if this host's signer rotates in between. Exposing it as a
/// record would put that secret on the FFI surface for no caller that needs
/// to read it.
///
/// Nothing consumes the handle, so it holds that secret for as long as the
/// host keeps a reference: release it once the pairing settles, on the
/// succeeding path as well as the failing one.
#[derive(uniffi::Object)]
pub struct NativeAnnouncedPairing {
	inner: AnnouncedPairing,
}

#[uniffi::export]
impl NativeTrUApiHostRuntime {
	/// Enumerate durable receiving registrations, including synchronized ones.
	pub async fn receiving_pending(
		&self,
	) -> Result<Vec<crate::platform::ReceivingRegistration>, HostRejection> {
		self.runtime.receiving().pending().await.map_err(HostRejection::from)
	}

	/// Acknowledge exactly the durable revision synchronized by the transport.
	pub async fn receiving_synchronized(
		&self,
		product_id: String,
		revision: u64,
	) -> Result<bool, HostRejection> {
		self.runtime
			.receiving()
			.synchronized(&product_id, revision)
			.await
			.map_err(HostRejection::from)
	}

	/// Verify a complete frame against its independently observed chain and topics.
	#[allow(
		clippy::too_many_arguments,
		reason = "Preserve the native receiving API shared with generated host bindings"
	)]
	pub async fn receiving_ingest(
		&self,
		product_id: String,
		revision: u64,
		watch_id: String,
		actual_genesis: String,
		actual_channel: String,
		actual_topics: Vec<String>,
		frame: Vec<u8>,
	) -> Result<Vec<crate::latest::ReceivingEvent>, HostRejection> {
		self.runtime
			.receiving()
			.ingest(
				&product_id,
				revision,
				watch_id,
				actual_genesis,
				actual_channel,
				actual_topics,
				frame,
			)
			.await
			.map_err(HostRejection::from)
	}

	/// Decode and authenticate a raw SCALE statement before receiving its frame.
	pub async fn receiving_ingest_statement(
		&self,
		product_id: String,
		revision: u64,
		watch_id: String,
		actual_genesis: String,
		statement: Vec<u8>,
	) -> Result<Vec<crate::latest::ReceivingEvent>, HostRejection> {
		self.runtime
			.receiving()
			.ingest_statement(&product_id, revision, watch_id, actual_genesis, statement)
			.await
			.map_err(HostRejection::from)
	}

	/// Reserve display after foreground grace, rechecking receipts and authority.
	pub async fn receiving_prepare_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Option<crate::latest::ReceivingEvent>, HostRejection> {
		self.runtime
			.receiving()
			.prepare_display(&product_id, revision, event_id)
			.await
			.map_err(HostRejection::from)
	}

	/// Validate a click before loading the verified product, without enqueueing it.
	pub async fn receiving_validate_activation(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Option<crate::latest::ReceivingEvent>, HostRejection> {
		self.runtime
			.receiving()
			.validate_activation(&product_id, revision, event_id)
			.await
			.map_err(HostRejection::from)
	}

	/// Clear a reservation only after explicit display failure, not an unknown outcome.
	pub async fn receiving_cancel_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<(), HostRejection> {
		self.runtime
			.receiving()
			.cancel_display(&product_id, revision, event_id)
			.await
			.map_err(HostRejection::from)
	}

	/// Record actual platform display, not enrollment or ingestion.
	pub async fn receiving_confirm_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<(), HostRejection> {
		self.runtime
			.receiving()
			.confirm_display(&product_id, revision, event_id)
			.await
			.map_err(HostRejection::from)
	}

	/// Resolve a click only under current trusted authority, without launching URLs.
	pub async fn receiving_activate(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Option<crate::latest::ReceivingEvent>, HostRejection> {
		self.runtime
			.receiving()
			.activate(&product_id, revision, event_id)
			.await
			.map_err(HostRejection::from)
	}

	/// Revoke locally before logout or destructive account erasure.
	pub async fn receiving_revoke(&self, product_id: String) -> Result<(), HostRejection> {
		self.runtime.receiving().revoke(&product_id).await.map_err(HostRejection::from)
	}

	/// Queue synchronization after the host durably rotates its selected transport.
	pub async fn receiving_mark_transport_changed(
		&self,
		product_id: String,
	) -> Result<(), HostRejection> {
		self.runtime
			.receiving()
			.mark_transport_changed(&product_id)
			.await
			.map_err(HostRejection::from)
	}
	/// Install the host's funding overlay. Set-once; answers whether this
	/// call installed it. Call it before opening any product execution.
	pub fn set_funding_callbacks(&self, callbacks: Arc<dyn NativeFundingCallbacks>) -> bool {
		let platform = Arc::new(FundingCallbackPlatform {
			funding: callbacks,
			database_directory: self.database_directory.clone(),
		});
		self.runtime.set_funding_feed(platform.clone()) &&
			self.runtime.set_funding_platform(platform)
	}

	/// Open a funding session on the host's own behalf, as the Balance
	/// card does, and show the overlay. Answers the session id, or `None`
	/// when the user dismissed it.
	pub async fn open_funding(
		&self,
		direction: v01::FundingDirection,
		amount: Option<u128>,
	) -> Result<Option<String>, HostRejection> {
		Ok(self.runtime.open_funding(direction, amount).await?)
	}

	/// Funding session `intent` as the core holds it in full; see
	/// [`HostRuntime::funding_session`].
	pub fn funding_session(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding::FundingSession> {
		self.runtime.funding_session(&intent)
	}

	/// Whether funding session `intent` is still open, so its overlay can be
	/// shown again. `false` once it ended, even while the core still pushes
	/// it until acknowledged, and for a session it does not hold in full.
	pub fn funding_session_open(&self, intent: String) -> bool {
		self.runtime
			.funding_session(&intent)
			.is_some_and(|session| !session.is_terminal())
	}

	/// Funding session `intent`'s progress now, while the core holds it in
	/// full.
	pub fn funding_progress(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding::FundingProgress> {
		self.runtime.funding_progress(&intent)
	}

	/// What funding session `intent`'s overlay offers, while it is up.
	pub fn funding_options(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding_providers::FundingOptions> {
		self.runtime.funding_options(&intent)
	}

	/// Why `amount` (balance units) cannot go ahead in funding session
	/// `intent`, if it cannot: more than `spendable` on a withdrawal, then
	/// what every provider's refusal of this same amount said, then the
	/// amount limits the session's options show.
	pub fn funding_amount_issue(
		&self,
		intent: String,
		amount: u128,
		spendable: Option<u128>,
	) -> Option<crate::platform::FundingAmountIssue> {
		self.runtime.funding_amount_issue(&intent, amount, spendable)
	}

	/// Show the screen funding session `intent`'s provider asked for, after
	/// `provider_frame_requested`. Answers whether one was waiting.
	pub fn open_provider_frame(&self, intent: String) -> bool {
		self.runtime.open_provider_frame(&intent)
	}

	/// Whether funding session `intent`'s provider waits for its screen to be
	/// opened, so the host can show the notice again after redrawing.
	pub fn funding_frame_waiting(&self, intent: String) -> bool {
		self.runtime.funding_frame_waiting(&intent)
	}

	/// Funding session `intent`'s latest quote list, while its overlay is up.
	pub fn funding_quotes(&self, intent: String) -> Option<crate::platform::FundingQuoteList> {
		self.runtime.funding_quotes(&intent)
	}

	/// The funding sessions the host has heard of that the core holds in
	/// full, with their progress now, newest opened first.
	pub fn funding_entries(&self) -> Vec<crate::host_logic::funding::FundingBookEntry> {
		self.runtime.funding_entries()
	}

	/// Offer the funding providers the remote configuration names; see
	/// [`HostRuntime::set_funding_provider_config`].
	pub fn set_funding_provider_config(&self, published_names: Vec<String>) {
		self.runtime.set_funding_provider_config(published_names);
	}

	/// Every ended funding session, as summaries newest first. The host
	/// reads it whenever it shows history.
	pub fn funding_history(&self) -> Vec<crate::host_logic::funding::FundingSessionSummary> {
		self.runtime.funding_history()
	}

	/// Ended funding session `intent`'s summary, held in full or compacted,
	/// including a cancel that moved no money, which `funding_history`
	/// leaves out.
	pub fn funding_summary(
		&self,
		intent: String,
	) -> Option<crate::host_logic::funding::FundingSessionSummary> {
		self.runtime.funding_summary(&intent)
	}

	/// Record that the host told the user how ended session `intent` went;
	/// until then it is handed over again on each resume.
	pub async fn acknowledge_funding_session(&self, intent: String) -> Result<bool, HostRejection> {
		Ok(self.runtime.acknowledge_funding_session(&intent).await?)
	}

	/// Cancel funding session `intent` at the user's request, whatever it
	/// went through so far, and say what that did. While its overlay is up
	/// the core drops `present_funding`, which the host answers by taking the
	/// overlay down, and the session is gone (`Cancelled`). Once started, it ends
	/// when no provider serves it; otherwise the provider is asked
	/// (`Requested`), and before money moved a second cancel ends it. After
	/// money moved the provider may answer with an offer, read from the
	/// session's `cancel` and answered with `confirm_funding_cancel`.
	/// `TooLate` asks the host to tell the user the balance was already
	/// credited; an ended session answers `Refused`.
	pub async fn cancel_funding(
		&self,
		intent: String,
	) -> Result<crate::host_logic::funding::CancelOutcome, HostRejection> {
		Ok(self.runtime.cancel_funding(&intent).await?)
	}

	/// Answer the provider's cancel offer on funding session `intent`, which
	/// the host showed from the session's `cancel`: accept it on `terms`, the
	/// fee and refund shown, or decline it with `None`.
	pub async fn confirm_funding_cancel(
		&self,
		intent: String,
		terms: Option<crate::host_logic::funding::CancelTerms>,
	) -> Result<crate::host_logic::funding::CancelConfirmation, HostRejection> {
		Ok(self.runtime.confirm_funding_cancel(&intent, terms).await?)
	}

	/// Install the host's top-up engine. Set-once; answers whether this call
	/// installed it. Push what each followed top-up reports with
	/// [`Self::notify_top_up_status`].
	pub fn set_top_up_callbacks(&self, callbacks: Arc<dyn NativeTopUpCallbacks>) -> bool {
		let platform = Arc::new(TopUpCallbackPlatform::new(callbacks, self.spawner.clone()));
		self.runtime.set_top_up_platform(platform.clone()) && self.top_up.set(platform).is_ok()
	}

	/// Push a status the engine reported for `product_id`'s top-up `id`,
	/// which the core asked to follow through `follow_top_up`. `MyApp.dot`
	/// names the same top-up as `myapp.dot`.
	///
	/// Returns a `Result` so a `product_id` UniFFI cannot parse throws in Swift
	/// and Kotlin.
	pub fn notify_top_up_status(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
		status: v01::HostPaymentTopUpStatusSubscribeItem,
	) -> Result<(), HostRejection> {
		if let Some(platform) = self.top_up.get() {
			platform.notify_status(product_id, id, status);
		}
		Ok(())
	}

	/// Install the host's payment engine. Set-once; answers whether this
	/// call installed it. Push what each followed payment reports with
	/// [`Self::notify_payment_status`].
	pub fn set_payment_callbacks(&self, callbacks: Arc<dyn NativePaymentCallbacks>) -> bool {
		let platform = Arc::new(PaymentCallbackPlatform::new(callbacks, self.spawner.clone()));
		self.runtime.set_payment_platform(platform.clone()) && self.payments.set(platform).is_ok()
	}

	/// Push a status the engine reported for `product_id`'s payment `id`,
	/// which the core asked to follow through `follow_payment`. `MyApp.dot`
	/// names the same payment as `myapp.dot`.
	///
	/// Returns a `Result` so a `product_id` UniFFI cannot parse throws in Swift
	/// and Kotlin.
	pub fn notify_payment_status(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
		status: v01::HostPaymentStatusSubscribeItem,
	) -> Result<(), HostRejection> {
		if let Some(platform) = self.payments.get() {
			platform.notify_status(product_id, id, status);
		}
		Ok(())
	}

	/// Install the host's balance view. Set-once; answers whether this call
	/// installed it. Push each balance with [`Self::notify_balance`].
	pub fn set_balance_callbacks(&self, callbacks: Arc<dyn NativeBalanceCallbacks>) -> bool {
		let platform = Arc::new(BalanceCallbackPlatform::new(callbacks, self.spawner.clone()));
		self.runtime.set_balance_platform(platform.clone()) && self.balance.set(platform).is_ok()
	}

	/// Push the user's spendable balance, a decimal string of CASH units,
	/// while the core follows it through `follow_balance`. The balance is the
	/// user's, so one call reaches every product following it that still
	/// holds balance access.
	pub fn notify_balance(&self, available: u128) {
		if let Some(platform) = self.balance.get() {
			platform.notify_balance(available);
		}
	}

	/// Ask every funding provider to price `amount` for session `intent`, on
	/// the rail, asset, network and country the last `select_funding_options`
	/// named; card and bank take the fiat asset `FundingOptions.asset` shows.
	/// Each list is announced through `funding_changed` with `Quotes` and read
	/// with `funding_quotes`, which answers only this request's list. It is
	/// asked for again every minute until the session is handed to a
	/// provider, ends or leaves the overlay, another amount or selection is
	/// asked, or a selection names another route. Asking what the running
	/// request prices keeps it. Returns the request id, `None` while the
	/// selection names no asset or `amount` is zero.
	pub fn get_funding_quote(&self, intent: String, amount: u128) -> Option<u64> {
		self.runtime.request_funding_quotes(&intent, amount)
	}

	/// Start session `intent` on the best quote of request `request_id` once
	/// every provider answered it, as `select_funding_provider` would; at
	/// once when it already has. The start is announced with `Session`. A new
	/// `get_funding_quote`, `select_funding_options`,
	/// `cancel_funding_auto_start` or a list with no usable quote disarms it.
	pub fn start_funding_when_quoted(&self, intent: String, request_id: u64) {
		self.runtime.start_funding_when_quoted(&intent, request_id);
	}

	/// Disarm `start_funding_when_quoted` for session `intent`, as the user
	/// goes back from its quotes and the session stays open.
	/// `cancel_funding` disarms it too.
	pub fn cancel_funding_auto_start(&self, intent: String) {
		self.runtime.cancel_funding_auto_start(&intent);
	}

	/// Whether the host offers any funding provider; announced through
	/// `funding_changed` with `Providers` when it may have changed.
	pub fn funding_available(&self) -> bool {
		self.runtime.funding_available()
	}

	/// Report what the user picked so far in session `intent`'s overlay. The
	/// countries and amount limits it leads to are announced through
	/// `funding_changed` with `Options`. A selection naming another rail,
	/// asset, network or country than the active quote request withdraws it:
	/// `funding_quotes` answers `None`, announced with `Quotes`.
	pub fn select_funding_options(
		&self,
		intent: String,
		selection: crate::host_logic::funding_providers::FundingSelection,
	) {
		self.runtime.select_funding_options(&intent, selection);
	}

	/// Hand open funding session `intent` to the provider the user chose, by
	/// product id, on the quote it was chosen by.
	pub async fn select_funding_provider(
		&self,
		intent: String,
		provider_id: ProductId,
		quote_id: String,
	) -> Result<bool, HostRejection> {
		Ok(self.runtime.select_funding_provider(&intent, &provider_id, &quote_id).await?)
	}
}

#[uniffi::export]
impl NativeTrUApiHostRuntime {
	/// Construct one host-level runtime and optionally activate its local session.
	/// Native custody is fixed at construction. Omitting it uses the Rust wallet.
	#[uniffi::constructor(name = "with_runtime_config", default(native_wallet = None))]
	pub fn with_runtime_config_and_wallet(
		callbacks: Arc<dyn HostCallbacks>,
		runtime_config: HostRuntimeConfig,
		native_wallet: Option<Arc<dyn NativeCoinageCallbacks>>,
	) -> Result<Arc<Self>, NativeRuntimeConfigError> {
		let runtime_config: NativeResolvedHostRuntimeConfig = runtime_config.try_into()?;
		Self::from_resolved(
			callbacks,
			runtime_config,
			native_wallet,
			markers::NATIVE_HOST_RUNTIME_BOOT.target,
			"host runtime ready",
		)
	}

	/// Root account currently selected by the native authority.
	pub fn current_session_public_key(&self) -> Option<Bytes32> {
		self.runtime.current_session_public_key()
	}

	/// Bulletin network selected by the runtime serving product uploads.
	pub fn current_bulletin_genesis(&self) -> Option<Bytes32> {
		Some(self.runtime.bulletin_genesis())
	}

	/// Inspect consent without opening a product execution.
	pub async fn permission_authorization_status(
		&self,
		product_id: ProductId,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, HostRejection> {
		self.require_permission_network(&product_id)?;
		self.require_permission_request_network(&request)?;
		Ok(self.runtime.permission_authorization_status(&product_id, request).await?)
	}

	/// Enumerate existing core decisions, including resets. Does not prompt
	/// and does not substitute the host application's OS permission state.
	pub async fn permission_authorizations(
		&self,
		product_id: ProductId,
	) -> Result<Vec<PermissionAuthorizationEntry>, HostRejection> {
		use crate::{
			host_internal::permissions::{authorization_key, stored_authorization_status},
			platform::{CoreStorageKey, StoredPermissionRequest},
		};
		self.require_permission_network(&product_id)?;
		let admin = self.runtime.product_admin(ProductContext::new(product_id.clone()));
		let connection = admin.product_runtime().connection();
		let scope = connection.permissions_service().scope();
		let _mutation = scope.mutation.lock().await;
		let storage = connection.services().platform.as_ref();
		let mut entries = std::collections::BTreeMap::new();
		for key in self.permission_storage_keys().await? {
			let CoreStorageKey::PermissionAuthorization { scope, request } = &key else {
				continue;
			};
			let request = match request {
				StoredPermissionRequest::AccountAccess { target }
					if scope == product_id.bare_label() =>
				{
					let Ok(target_product_id) =
						ProductId::from_name(target, self.stack_refresh.stack().tld())
					else {
						continue;
					};
					PermissionAuthorizationRequest::AccountAccess { target_product_id }
				},
				StoredPermissionRequest::Device(permission) if scope == product_id.as_str() => {
					PermissionAuthorizationRequest::Device(*permission)
				},
				StoredPermissionRequest::Remote(remote) if scope == product_id.as_str() => {
					PermissionAuthorizationRequest::Remote(remote.clone())
				},
				StoredPermissionRequest::IdentityDisclosure if scope == product_id.as_str() => {
					PermissionAuthorizationRequest::IdentityDisclosure
				},
				StoredPermissionRequest::ProfileDisclosure if scope == product_id.as_str() => {
					PermissionAuthorizationRequest::ProfileDisclosure
				},
				StoredPermissionRequest::ChatAuthority if scope == product_id.as_str() => {
					PermissionAuthorizationRequest::ChatAuthority
				},
				StoredPermissionRequest::StatementStoreAllowance { derivation_index }
					if scope == product_id.as_str() =>
				{
					PermissionAuthorizationRequest::StatementStoreAllowance {
						derivation_index: derivation_index.clone(),
					}
				},
				StoredPermissionRequest::Calling { network, account } if scope == product_id.as_str() => {
					PermissionAuthorizationRequest::Calling { network: *network, account: *account }
				},
				_ => continue,
			};
			if key != authorization_key(&product_id, &request) {
				continue;
			}
			let encoded = key.encode();
			if let Some(status) = stored_authorization_status(storage, key).await? {
				entries.insert(encoded, PermissionAuthorizationEntry { request, status });
			}
		}
		Ok(entries.into_values().collect())
	}

	/// Canonical owners; account-access owners may be bare product labels,
	/// matching their existing subtree-wide key format.
	pub async fn permission_authorization_products(&self) -> Result<Vec<String>, HostRejection> {
		let mut products = std::collections::BTreeSet::new();
		for key in self.permission_storage_keys().await? {
			if let crate::platform::CoreStorageKey::PermissionAuthorization { scope, .. } = key {
				products.insert(scope);
			}
		}
		Ok(products.into_iter().collect())
	}

	/// Capture before a legacy prompt, then use the conditional setter.
	pub fn permission_authorization_revision(
		&self,
		product_id: ProductId,
	) -> Result<u64, HostRejection> {
		self.require_permission_network(&product_id)?;
		let product = ProductContext::new(product_id);
		Ok(self
			.runtime
			.product_admin(product)
			.product_runtime()
			.connection()
			.permissions_service()
			.scope()
			.revision())
	}

	/// Explicit settings edit. Revocation cancels pending prompts and live
	/// executions matching the permission's existing product/request scope.
	pub async fn set_permission_authorization_status(
		&self,
		product_id: ProductId,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), HostRejection> {
		self.require_permission_network(&product_id)?;
		self.require_permission_request_network(&request)?;
		let product = ProductContext::new(product_id);
		let admin = self.runtime.product_admin(product.clone());
		if matches!(request, PermissionAuthorizationRequest::AutomaticPreimageSubmit { .. }) {
			return Ok(admin.set_permission_authorization_status(request, status).await?);
		}
		let calling = matches!(request, PermissionAuthorizationRequest::Calling { .. });
		let result = if calling || matches!(request, PermissionAuthorizationRequest::ChatAuthority) {
			admin.set_permission_authorization_status(request.clone(), status).await
		} else {
			admin
				.product_runtime()
				.connection()
				.permissions_service()
				.set_canonical_authorization_status(&request, status)
				.await
		}
		.map_err(Into::into);
		if !calling && status != PermissionAuthorizationStatus::Authorized {
			self.close_permission_executions(&product.product_id, &request);
		}
		result
	}

	/// Atomically commit a legacy prompt only if no settings edit superseded
	/// it. Allow grants share a revision across a bundle; denial/reset advances
	/// it exactly once and invalidates one-use grants.
	pub async fn set_permission_authorization_status_if_current(
		&self,
		product_id: ProductId,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
		revision: u64,
	) -> Result<bool, HostRejection> {
		self.require_permission_network(&product_id)?;
		self.require_permission_request_network(&request)?;
		let product = ProductContext::new(product_id);
		let admin = self.runtime.product_admin(product.clone());
		let result = admin
			.product_runtime()
			.connection()
			.permissions_service()
			.commit_if_current(&request, status, revision)
			.await;
		if status != PermissionAuthorizationStatus::Authorized && !matches!(result, Ok(false)) {
			if matches!(request, PermissionAuthorizationRequest::Calling { .. }) {
				admin.refresh_permission_authorization(request).await?;
			} else {
				self.close_permission_executions(&product.product_id, &request);
			}
		}
		result.map_err(Into::into)
	}

	/// Import only absent legacy decisions under the same mutation fence as
	/// native prompts/settings. Existing canonical values and resets win.
	pub async fn import_permission_authorizations(
		&self,
		product_id: ProductId,
		entries: Vec<PermissionAuthorizationEntry>,
	) -> Result<Vec<PermissionAuthorizationEntry>, HostRejection> {
		self.require_permission_network(&product_id)?;
		for entry in &entries {
			self.require_permission_request_network(&entry.request)?;
		}
		let product = ProductContext::new(product_id);
		let admin = self.runtime.product_admin(product.clone());
		for entry in entries {
			admin
				.product_runtime()
				.connection()
				.permissions_service()
				.import_authorization_status(&entry.request, entry.status)
				.await?;
		}
		self.permission_authorizations(product.product_id).await
	}

	/// Install the host's contacts adapter, which owns the contact list and
	/// draws the picker.
	///
	/// Set-once, so the picker cannot change hands under a running product.
	/// Answers whether this call installed it. Call it before opening any
	/// product execution; a runtime without one answers `contacts.pick` with
	/// `Unsupported`.
	pub fn set_contacts_callbacks(&self, callbacks: Arc<dyn NativeContactsCallbacks>) -> bool {
		self.runtime
			.set_contacts_platform(Arc::new(ContactsCallbackPlatform { contacts: callbacks }))
	}

	/// Install the host's scanner before opening any product execution.
	/// Set-once: answers whether this call installed it.
	pub fn set_scanner_callbacks(&self, callbacks: Arc<dyn NativeScannerCallbacks>) -> bool {
		self.runtime
			.set_scanner_platform(Arc::new(ScannerCallbackPlatform { scanner: callbacks }))
	}

	/// Install the host's HTTP client for the stack's descriptor and its
	/// stack status observer, and start refreshing the descriptor in the
	/// background. Reports the current status to `callbacks` first.
	///
	/// Set-once: answers whether this call installed them. A runtime without
	/// them stays on the copy it started from.
	///
	/// The refresh holds `callbacks` until this runtime drops. Hold the
	/// runtime weakly from them: a strong reference keeps it, and its
	/// refresh, running after the host builds a new one.
	pub fn set_stack_callbacks(&self, callbacks: Arc<dyn NativeStackCallbacks>) -> bool {
		self.stack_refresh
			.start(Box::new(StackCallbackHost { stack: callbacks }), &self.spawner)
	}

	/// The stack the runtime runs: its verified descriptor, whether it is
	/// stale or has shut down, and whether a newer copy waits for the next
	/// start.
	pub fn stack_status(&self) -> StackStatus {
		self.stack_refresh.status()
	}

	/// Fetch the stack's descriptor now instead of when the copy is an hour
	/// old, as when the app returns to the foreground or a chain answers with
	/// another genesis hash. Returns at once; the result arrives through
	/// [`NativeStackCallbacks::stack_changed`]. Nothing is fetched until
	/// [`Self::set_stack_callbacks`] installed the callbacks.
	pub fn refresh_stack(&self) {
		self.stack_refresh.refresh_now();
	}

	/// Tell the core the host's contacts changed. Call it whenever a contact
	/// is removed or blocked, so a handle the core cached stops resolving.
	pub fn notify_contacts_changed(&self) {
		self.runtime.notify_contacts_changed();
	}

    /// Read the active signing wallet's authenticated directory for host-owned UI.
    pub async fn get_native_chat_contacts(
        &self,
    ) -> Result<crate::runtime::NativeChatContactsSnapshot, HostRejection> {
        self.runtime
            .get_native_chat_contacts()
            .await
            .map_err(HostRejection::from)
    }

	/// Open a connection-scoped execution with immutable trusted context.
	/// `chat_callbacks` installs the host's Chat adapter; hosts without the
	/// Chat modality pass `None`. `game_callbacks` does the same for game
	/// reminders.
	///
	/// Returns a `Result` so an `execution_config.product_id` UniFFI cannot
	/// parse throws in Swift and Kotlin.
	pub fn open_product_execution(
		&self,
		callbacks: Arc<dyn HostCallbacks>,
		chat_callbacks: Option<Arc<dyn NativeChatCallbacks>>,
		game_callbacks: Option<Arc<dyn NativeGameCallbacks>>,
		media_callbacks: Option<Arc<dyn NativeMediaCallbacks>>,
		execution_config: ProductExecutionConfig,
	) -> Result<Arc<NativeProductExecution>, NativeRuntimeConfigError> {
		Ok(self.open_product_execution_with_callbacks(
			callbacks,
			chat_callbacks,
			game_callbacks,
			media_callbacks,
			execution_config.into(),
		))
	}

	/// Take one reference on the product's worker for a modality holder. The
	/// first one requests [`WorkerTransition::Start`]; pair every call with
	/// one [`Self::release_worker`].
	pub fn acquire_worker(&self, product_id: ProductId) {
		self.runtime.worker_ledger().acquire(&product_id);
	}

	/// Report that the product's worker stopped running without being asked
	/// to: it crashed or the system killed it. While references remain, the
	/// host is asked through [`HostCallbacks::request_worker_transition`] to
	/// start it again.
	pub fn worker_exited(&self, product_id: ProductId) {
		self.runtime.worker_exited(&product_id);
	}

	/// Release one reference. The last one requests [`WorkerTransition::Stop`].
	/// Releasing with none held is a no-op.
	pub fn release_worker(&self, product_id: ProductId) {
		self.runtime.worker_ledger().release(&product_id);
	}

	/// Forget one product: revoke its grants and Allow once answers, then
	/// remove its values from product storage through
	/// [`HostCallbacks::clear_product_storage`]. The wallet session and
	/// other products are kept.
	///
	/// Stop the product's executions first: a value a running execution
	/// writes after the clear is kept.
	pub async fn clear_product_state(&self, product_id: ProductId) -> Result<(), HostRejection> {
		self.runtime
			.clear_product_state(&product_id)
			.await
			.map_err(|error| HostRejection::Rejected { reason: error.reason })
	}

	/// Tell the pairing host behind `deeplink` that allowance allocation is
	/// under way, so it leaves its QR screen while the allocation runs.
	///
	/// Answering at all needs this host's own statement-store allowance, so
	/// register the `WalletSso` renewal target first. The peer's own device
	/// statement account is the other target, read with
	/// [`parse_pairing_deeplink`] and tracked before
	/// [`Self::establish_pairing`] runs; the allocation this notice covers is
	/// what that call waits on. The returned handle is owed a
	/// [`Self::notify_pairing_failed`] if the pairing then fails: the peer has
	/// dropped its QR and waits without a deadline of its own. No handle comes
	/// back on [`NativePairingError::UndecodableDeeplink`], which is refused
	/// before anything reaches the peer.
	pub async fn notify_pairing_allowance_allocation(
		&self,
		deeplink: String,
	) -> Result<Arc<NativeAnnouncedPairing>, NativePairingError> {
		reject_undecodable_deeplink(&deeplink)?;
		self.runtime
			.notify_pairing_allowance_allocation(&deeplink)
			.await
			.map(|inner| Arc::new(NativeAnnouncedPairing { inner }))
			.map_err(NativePairingError::from)
	}

	/// Tell a pairing host that already dropped its QR why pairing stopped.
	///
	/// Takes the handle from [`Self::notify_pairing_allowance_allocation`], so
	/// the notice is signed by the account that already reached that peer even
	/// if this host's signer has rotated since.
	pub async fn notify_pairing_failed(
		&self,
		announced: Arc<NativeAnnouncedPairing>,
		reason: String,
	) -> Result<(), NativePairingError> {
		self.runtime
			.notify_pairing_failed(&announced.inner, reason)
			.await
			.map_err(NativePairingError::from)
	}

	/// Answer a pairing host's handshake deeplink, without serving the session
	/// it opens.
	///
	/// The answer is signed by this host's own SSO statement identity, so the
	/// `WalletSso` renewal target has to be allocated for it to reach the
	/// Statement Store at all. The peer's device statement account is the
	/// other tracked target, since this host allocates the allowance the peer
	/// authors its own session statements under; read it from the deeplink
	/// with [`parse_pairing_deeplink`]. A pairing that fails after that leaves
	/// the peer's target to untrack again, unless the device was already
	/// paired and the target still carries a live pairing. That is what
	/// [`NativePairingError::Rejected`] means here;
	/// [`NativePairingError::UndecodableDeeplink`] never reached the peer and
	/// leaves nothing tracked.
	///
	/// A device that pairs here is reported to
	/// [`HostCallbacks::device_paired`]. Serving the session is
	/// [`Self::resume_pairing`], which the host calls with the peer it
	/// persisted.
	pub async fn establish_pairing(&self, deeplink: String) -> Result<(), NativePairingError> {
		reject_undecodable_deeplink(&deeplink)?;
		self.runtime
			.establish_pairing(&deeplink)
			.await
			.map_err(NativePairingError::from)
	}

	/// Serve a paired host's SSO session until it ends.
	///
	/// Runs for the life of the session, so call it off the host's main
	/// thread. Only [`ResponderExit::PeerDisconnected`] authorizes dropping
	/// the stored pairing; after [`ResponderExit::SubscriptionEnded`] or an
	/// error the peer is still paired and the call can be made again.
	pub async fn resume_pairing(
		&self,
		peer: PairedSsoPeer,
	) -> Result<ResponderExit, NativePairingError> {
		self.runtime
			.resume_pairing(peer)
			.await
			.map_err(|error| NativePairingError::Rejected { reason: error.to_string() })
	}

	/// Tell a paired host this signing host is ending their SSO session.
	///
	/// Submits the disconnect notice and nothing else. The local side is the
	/// caller's: cancel that peer's [`Self::resume_pairing`] task, which
	/// otherwise keeps answering a host this one no longer considers paired,
	/// and untrack its device statement account, which otherwise keeps being
	/// renewed every period. Dropping the stored pairing alone leaves both
	/// running.
	pub async fn disconnect_paired_host(
		&self,
		peer: PairedSsoPeer,
	) -> Result<(), NativePairingError> {
		self.runtime
			.disconnect_paired_host(peer)
			.await
			.map_err(NativePairingError::from)
	}

	/// Core-owned logout for the process-wide authentication session.
	pub fn disconnect(&self) {
		futures::executor::block_on(self.runtime.disconnect_session());
	}

    /// Refresh exactly one product's stored policy after another host core writes it.
    pub async fn refresh_permission_authorization(
        &self,
        product_id: ProductId,
        request: PermissionAuthorizationRequest,
    ) -> Result<(), HostRejection> {
        self.runtime
            .refresh_permission_authorization(&product_id, request)
            .await?;
        Ok(())
    }

	/// Record the accounts a renewal pass should keep allowed. The ledger
	/// persists, so this only has to be called when the set changes, not on
	/// every launch. Renewal has nothing to do until at least one target is
	/// tracked.
	pub fn track_statement_renewal_targets(
		&self,
		targets: Vec<crate::runtime::StatementRenewalTarget>,
	) -> Result<(), HostRejection> {
		futures::executor::block_on(self.runtime.track_statement_renewal_targets(targets))
			.map_err(HostRejection::from)
	}

	/// Every account the ledger tracks, in the order it was tracked.
	///
	/// Needs no active session. Slots per period are finite, so a host that
	/// tracked a wrong or stale account can see it here and drop it with
	/// [`Self::untrack_statement_renewal_account`].
	pub fn statement_renewal_targets(
		&self,
	) -> Result<Vec<crate::runtime::TrackedStatementRenewalTarget>, HostRejection> {
		futures::executor::block_on(self.runtime.statement_renewal_targets())
			.map_err(HostRejection::from)
	}

	/// Root public key the active identity records its fixed entries under.
	///
	/// Needs an active session, and fails with `Disconnected` without one.
	/// An entry from [`Self::statement_renewal_targets`] whose owner is this
	/// key, or which has no owner at all, is one a pass will renew; any other
	/// is one a pass will prune.
	pub fn statement_renewal_owner_key(&self) -> Result<Bytes32, HostRejection> {
		self.runtime.statement_renewal_owner_key().map_err(HostRejection::from)
	}

	/// Read this device's X25519 encryption secret, the key behind
	/// `SessionUiInfo.deviceEncPublicKey` that the host's own chat and device
	/// sync encrypt with.
	pub fn device_encryption_key(&self) -> Result<Bytes32, HostRejection> {
		Ok(futures::executor::block_on(self.runtime.device_encryption_key())?)
	}

	/// Stop renewing one fixed statement account, returning whether the ledger
	/// held it.
	///
	/// Scoped to the active identity, so it never removes an entry another
	/// identity promised. Needs an active session to resolve that identity.
	pub fn untrack_statement_renewal_account(
		&self,
		account_id: Bytes32,
	) -> Result<bool, HostRejection> {
		futures::executor::block_on(self.runtime.untrack_statement_renewal_account(&account_id))
			.map_err(HostRejection::from)
	}

	/// Run one renewal pass now and report what each tracked target got.
	///
	/// This is the entry point for hosts whose process cannot stay alive
	/// between periods: drive it from WorkManager or BGTaskScheduler rather
	/// than [`Self::start_statement_allowance_renewal`]. It submits extrinsics
	/// and blocks until they are included, so call it from a background thread.
	///
	/// Needs an active session, which is the whole difficulty of the scheduled
	/// case: an OS-woken cold start has none until the host restores one, and
	/// the pass then fails with the bare reason `Disconnected`. Restore the
	/// session before calling, and treat that reason as "not ready" rather than
	/// as a renewal failure. [`Self::start_statement_allowance_renewal`] does
	/// not need this care; its loop skips a tick with no session and retries.
	pub fn renew_statement_allowances(
		&self,
	) -> Result<crate::statement_allowance::renewal::StatementRenewalReport, HostRejection> {
		futures::executor::block_on(self.runtime.renew_statement_allowances())
			.map_err(HostRejection::from)
	}

	/// Start the in-process renewal loop, for hosts that stay resident. Mobile
	/// hosts should schedule [`Self::renew_statement_allowances`] instead,
	/// because a suspended process stops ticking. Idempotent; the loop ends
	/// when this runtime is dropped.
	pub fn start_statement_allowance_renewal(&self) {
		self.runtime.start_statement_allowance_renewal();
	}

	/// The in-process loop's own cadence: at most an hour, tightening to land
	/// just after the next period boundary.
	///
	/// The hourly cap is a retry rhythm, not a statement about when work is
	/// due. An allowance stays usable for `Resources.StmtStoreGraceWindow` past
	/// its boundary, 48 hours on `paseo-next-v2`, so a host scheduling one OS
	/// wake-up per period has ample slack and should treat any value under an
	/// hour as the boundary approaching, rather than requesting a wake every
	/// hour for a pass that will almost always report `AlreadyAllocated`.
	pub fn next_statement_renewal_delay(&self) -> std::time::Duration {
		self.runtime.next_statement_renewal_delay()
	}

	/// The most recent pass the in-process renewal loop ran.
	///
	/// `None` until a pass has run, which is "not yet" rather than healthy.
	/// [`Self::start_statement_allowance_renewal`] has no return value, so a host
	/// driving the loop reads its result here: `slots_exhausted` on the last pass
	/// means a period filled up and an allowance went unrenewed, which is the one
	/// outcome retrying cannot fix and a person may need telling about.
	pub fn last_statement_renewal_report(
		&self,
	) -> Option<crate::statement_allowance::renewal::StatementRenewalReport> {
		self.runtime.last_statement_renewal_report()
	}

	/// Activate or replace the process-wide local signing session.
	pub fn activate_local_session(
		&self,
		secret: Vec<u8>,
		lite_username: Option<String>,
	) -> Result<(), HostRejection> {
		futures::executor::block_on(
			self.runtime
				.activate_local_session_with_identity(RootEntropy::new(secret), lite_username),
		)
		.map_err(Into::into)
	}

	/// Reports the core database's SQLite version, schema version and file
	/// path.
	pub async fn core_database_status(
		&self,
	) -> Result<crate::store::DbStatus, NativeCoreDatabaseError> {
		self.runtime.core_database_status().await.map_err(Into::into)
	}

	/// Observes public profile metadata until resolution completes or fails.
	///
	/// Options control forced lookups and stale stored values. Failures follow any
	/// emitted value. Cancelling the subscription aborts resolution.
	pub fn observe_public_profile(
		&self,
		username: String,
		options: PublicProfileResolutionOptions,
		observer: Arc<dyn NativePublicProfileObserver>,
	) -> Arc<NativeSubscription> {
		let mut stream = self.runtime.observe_public_profile(&username, options);
		self.spawner.spawn_observation(async move {
			while let Some(item) = stream.next().await {
				match item {
					Ok(profile) => observer.on_profile(profile),
					Err(error) => return observer.on_error(error),
				}
			}
			observer.on_complete();
		})
	}

	/// The image `reference` names, read from Bulletin over the core's own connection and
	/// checked against its CID and the image policy. Dropping the future stops the load.
	pub async fn load_image(&self, reference: ImageReference) -> Result<LoadedImage, ImageError> {
		self.runtime.load_image(reference).await
	}

	/// Follow the resolved materials of `tree` in `context`, a saved face or a preview:
	/// `observer` gets it now and after each change, until cancelled. A node
	/// that falls back is logged. Unless `float_filterable`, the shaders filter
	/// 32-bit float images themselves.
	pub fn resolve_materials(
		&self,
		tree: truapi::latest::RendererNode,
		context: truapi::latest::RenderContext,
		float_filterable: bool,
		observer: Box<dyn NativeMaterialsObserver>,
	) -> Arc<NativeMaterialsResolution> {
		let failures = Box::new(|_| {});
		resolve_materials(
			&self.runtime,
			tree,
			context,
			float_filterable,
			observer.into(),
			failures,
			&self.spawner,
		)
	}

	/// Follow the Pocket collection: `observer` gets every card now and
	/// after each change, until the subscription is cancelled.
	pub fn observe_pocket_cards(
		&self,
		observer: Arc<dyn NativePocketObserver>,
	) -> Arc<NativeSubscription> {
		observe_pocket_cards(&self.pocket, observer, &self.spawner)
	}

	/// Add a card the user approved, with the face they approved it by. An id
	/// or title a product could not use is refused.
	pub async fn add_pocket_card(
		&self,
		product_id: ProductId,
		card_id: String,
		title: String,
		face: truapi::latest::RendererNode,
	) -> Result<(), PocketAddError> {
		self.pocket.add(product_id, card_id, title, face).await
	}

	/// Remove a card on the user's behalf, unless it is pinned.
	pub async fn remove_pocket_card(
		&self,
		product_id: ProductId,
		card_id: String,
	) -> Result<PocketCardRemoval, NativeCoreDatabaseError> {
		Ok(self.pocket.remove(product_id, card_id).await?)
	}

	/// The newest face kept for one side of a card, if one is.
	pub async fn pocket_card_face(
		&self,
		product_id: ProductId,
		card_id: String,
		side: PocketCardSide,
	) -> Result<Option<truapi::latest::RendererNode>, NativeCoreDatabaseError> {
		Ok(self.pocket.face(product_id, card_id, side).await?)
	}

	/// Decides durable transactions from the chain until none is live, then
	/// returns. Await it from the background task
	/// [`HostCallbacks::durable_work_changed`] asks for; an error means
	/// recovery stopped early and the task should be retried. Dropping the
	/// future stops it.
	pub async fn run_durable_recovery(&self) -> Result<(), RecoveryError> {
		self.runtime.run_durable_recovery().await
	}

	/// Bind externally owned SSO transport to its current wallet activation.
	pub fn open_sso_service(
		&self,
		own_statement_account_id: Bytes32,
		own_encryption_public_key: Bytes32,
	) -> Result<Arc<SsoAccountHolderService>, HostRejection> {
		self.runtime
			.open_sso_service(own_statement_account_id, own_encryption_public_key)
			.map(Arc::new)
			.map_err(|error| HostRejection::Rejected { reason: error.to_string() })
	}

	/// Build the SCALE-encoded `Disconnected` message a wallet posts over a
	/// session it is ending. Each call carries a fresh opaque message id,
	/// like every outgoing SSO message; receivers detect disconnect by
	/// message variant, not id. Posting and record cleanup stay with the
	/// wallet.
	pub fn prepare_disconnect_request(&self) -> Vec<u8> {
		RemoteMessage {
			message_id: sso_message_id(),
			data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
		}
		.encode()
	}

	/// Notify the shared chain adapter of one JSON-RPC response.
	pub fn notify_chain_response(&self, connection_id: u32, json: String) {
		self.events.notify_chain_response(connection_id, json);
	}

	/// Notify the shared chain adapter that a connection closed.
	pub fn notify_chain_closed(&self, connection_id: u32) {
		self.events.notify_chain_closed(connection_id);
	}
}

/// One native executable connection opened from a process-owned host runtime.
#[derive(uniffi::Object)]
pub struct NativeProductExecution {
	runtime: Arc<HostRuntime<SigningHost>>,
	product: ProductContext,
	platform: Arc<dyn crate::platform::Platform>,
	chat: Option<Arc<dyn crate::platform::ChatPlatform>>,
	pocket: PocketCards,
	game: Option<Arc<dyn crate::platform::GamePlatform>>,
	media: Option<Arc<dyn crate::platform::MediaPlatform>>,
	/// The same `CallbackPlatform` as `platform`, kept separately because
	/// `Arc<dyn Platform>` cannot be downcast to the optional capability.
	permission_status: Arc<dyn crate::platform::PermissionStatusHost>,
	/// The same `CallbackPlatform`, so a Widget's call reaches this execution's callbacks.
	expanded_card: Arc<dyn crate::platform::ExpandedCardHost>,
	/// One-use grants follow this execution across its product and admin connections.
	permission_grants: Arc<TemporaryPermissions>,
	events: Arc<NativeEventBus>,
	/// Host-runtime events back the process-wide services shared by every
	/// product execution (chain, Statement Store, and Bulletin). Native
	/// responses must reach this bus as well as the execution-scoped bus.
	shared_events: Arc<NativeEventBus>,
	spawner: Spawner,
	callbacks: Arc<dyn HostCallbacks>,
	/// Single Chat action buffer shared with every product connection this
	/// execution opens; survives bridge restarts until [`Self::shutdown`].
	chat_connection:
		Arc<crate::runtime::ActionChannel<truapi::versioned::chat::HostChatActionSubscribeItem>>,
	/// Single renderer action buffer shared with every product connection this
	/// execution opens; survives bridge restarts until [`Self::shutdown`].
	renderer_connection: Arc<
		crate::runtime::ActionChannel<truapi::versioned::renderer::HostRendererActionSubscribeItem>,
	>,
	/// The `Materials` nodes that fell back in this execution's bodies, shared
	/// with every product connection it opens.
	renderer_failures: Arc<
		crate::runtime::ActionChannel<
			truapi::versioned::renderer::HostRendererFailureSubscribeItem,
		>,
	>,
	closed: AtomicBool,
	ws_bridge: Arc<SharedWsBridge>,
	bridge_token: Mutex<Option<String>>,
	product_control: Arc<Mutex<Option<crate::ProductRuntimeControl>>>,
}

impl NativeProductExecution {
	fn adapters(&self) -> crate::host_core::ConnectionAdapters {
		crate::host_core::ConnectionAdapters {
			platform: self.platform.clone(),
			chat_platform: self.chat.clone(),
			contacts_platform: None,
			profile_platform: None,
			permission_status: Some(self.permission_status.clone()),
			permission_grants: self.permission_grants.clone(),
			chat: self.chat_connection.clone(),
			renderer: self.renderer_connection.clone(),
			renderer_failures: self.renderer_failures.clone(),
			pocket_platform: Some(Arc::new(self.pocket.clone())),
			media_platform: self.media.clone(),
			validator_platform: None,
			expanded_card: Some(self.expanded_card.clone()),
			game_platform: self.game.clone(),
			scanner_platform: None,
		}
	}

	fn admin(&self) -> crate::HostAdmin {
		self.runtime.product_admin_with(self.product.clone(), self.adapters())
	}

	fn require_chat(&self) -> Result<(), crate::ProductRuntimeError> {
		if self.closed.load(Ordering::Acquire) {
			return Err(crate::ProductRuntimeError::Closed);
		}
		crate::runtime::chat_platform_for(
			self.product.execution_kind,
			self.runtime.has_active_session(),
			self.chat.as_ref(),
		)
		.map(drop)
	}

	fn require_renderer(&self) -> Result<(), crate::ProductRuntimeError> {
		if self.closed.load(Ordering::Acquire) {
			return Err(crate::ProductRuntimeError::Closed);
		}
		crate::runtime::renderer_access_for(self.product.execution_kind)
	}

	fn stop_bridge(&self) {
		// Release the token lock before waiting for connection cancellation.
		let token = self.bridge_token.lock().expect("native product bridge mutex poisoned").take();
		if let Some(token) = token {
			self.ws_bridge.revoke(&token);
		}
		*self.product_control.lock().expect("native product control mutex poisoned") = None;
	}
}

#[uniffi::export]
impl NativeProductExecution {
	/// Authorize one native operation using this execution's saved and one-use permissions.
	pub async fn authorize_remote_permission(
		&self,
		request: truapi::latest::RemotePermissionRequest,
	) -> Result<bool, HostRejection> {
		if self.closed.load(Ordering::Acquire) {
			return Err(HostRejection::Rejected {
				reason: "product execution is closed".to_string(),
			});
		}
		let response = self
			.admin()
			.product_runtime()
			.authorize_remote_permission(&truapi::CallContext::default(), request.into())
			.await
			.map_err(|error| HostRejection::Rejected { reason: format!("{error:?}") })?;
		if self.closed.load(Ordering::Acquire) {
			return Err(HostRejection::Rejected {
				reason: "product execution is closed".to_string(),
			});
		}
		Ok(response.into_latest().granted)
	}

	/// Authorize one device capability that the host's web view gates itself,
	/// such as WebKit's motion request, using this execution's saved and
	/// one-use permissions.
	pub async fn authorize_device_permission(
		&self,
		request: truapi::latest::HostDevicePermissionRequest,
	) -> Result<bool, HostRejection> {
		if self.closed.load(Ordering::Acquire) {
			return Err(HostRejection::Rejected {
				reason: "product execution is closed".to_string(),
			});
		}
		let response = self
			.admin()
			.product_runtime()
			.authorize_device_permission(&truapi::CallContext::default(), request.into())
			.await
			.map_err(|error| HostRejection::Rejected { reason: format!("{error:?}") })?;
		if self.closed.load(Ordering::Acquire) {
			return Err(HostRejection::Rejected {
				reason: "product execution is closed".to_string(),
			});
		}
		Ok(response.into_latest().granted)
	}

	/// Update the canonical decision through this execution's shared authority.
	pub fn set_permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
		status: PermissionAuthorizationStatus,
	) -> Result<(), HostRejection> {
		if self.closed.load(Ordering::Acquire) {
			return Err(HostRejection::Rejected { reason: "product execution is closed".into() });
		}
		let admin = self.admin();
		futures::executor::block_on(admin.set_permission_authorization_status(request, status))
			.map_err(Into::into)
	}

    /// Canonical context used by this execution's core permission/storage scope.
    pub fn product_context(&self) -> ProductContext {
        self.product.clone()
    }

    /// Resolve the current authority-derived Calling settings slot, without
    /// consent UI, backend initialization or signaling.
    pub async fn calling_permission_authorization_request(
        &self,
    ) -> Result<PermissionAuthorizationRequest, HostRejection> {
        if self.closed.load(Ordering::Acquire) {
            return Err(HostRejection::Rejected {
                reason: "Product execution is closed".into(),
            });
        }
        Ok(self.admin().calling_permission_authorization_request().await?)
    }

	/// Read a product-scoped permission authorization without prompting.
	///
	/// A device capability resolves the host application's OS gate as well as
	/// storage, which means calling `device_permission_status` on the host. It
	/// is async for that reason: blocking a thread on a host callback
	/// deadlocks any implementation that hops to the same thread to answer.
	pub async fn permission_authorization_status(
		&self,
		request: PermissionAuthorizationRequest,
	) -> Result<PermissionAuthorizationStatus, HostRejection> {
		Ok(self.admin().permission_authorization_status(request).await?)
	}

	/// Whether administration or lifecycle teardown closed this execution.
	pub fn is_closed(&self) -> bool {
		self.closed.load(Ordering::Acquire)
	}

    /// Re-read stored product authorization without prompting or OS queries.
    pub async fn refresh_permission_authorization(
        &self,
        request: PermissionAuthorizationRequest,
    ) -> Result<(), HostRejection> {
        self.admin().refresh_permission_authorization(request).await?;
        Ok(())
    }

	/// Read the active session's X25519 chat identity private key, or `None`
	/// when no session is active.
	pub fn session_chat_identity_key(&self) -> Result<Option<Bytes32>, HostRejection> {
		Ok(futures::executor::block_on(self.admin().get_session_chat_identity_key())?)
	}

	/// Resolve a product's hard-subtree public key for hosts naming the account
	/// a review will sign with. Answers from the cache, the persisted slot, or
	/// the Account Holder, and `timeout_ms` bounds that wait. Exceeding it is
	/// an error; `None` means no active session.
	pub fn product_subtree_public_key(
		&self,
		product_id: ProductId,
		timeout_ms: Option<u32>,
	) -> Result<Option<Bytes32>, HostRejection> {
		Ok(futures::executor::block_on(
			self.admin().get_product_subtree_public_key(&product_id, timeout_ms),
		)?)
	}

	/// Push a host theme replacement to this execution's subscriptions.
	pub fn notify_theme_changed(&self, theme: v01::HostThemeSubscribeItem) {
		self.events.notify_theme_changed(theme);
	}

	/// Push a host locale replacement to this execution's subscriptions.
	pub fn notify_locale_changed(&self, locale: crate::latest::HostLocaleSubscribeItem) {
		self.events.notify_locale_changed(locale);
	}

	/// Push a preimage lookup replacement to this execution's subscriptions.
	pub fn notify_preimage_changed(&self, key: Vec<u8>, value: Option<Vec<u8>>) {
		self.events.notify_preimage_changed(&key, value);
	}

	/// Push a host storage change to the product's subscriptions for `key`.
	///
	/// Storage is one namespace per product rather than per execution, so this
	/// reaches every execution of the product, not only this one.
	pub fn notify_storage_changed(&self, key: String, value: Option<Vec<u8>>) {
		self.shared_events.notify_storage_changed(&key, value);
	}

	/// Notify this execution's chain adapter of one JSON-RPC response.
	pub fn notify_chain_response(&self, connection_id: u32, json: String) {
		self.shared_events.notify_chain_response(connection_id, json.clone());
		self.events.notify_chain_response(connection_id, json);
	}

	/// Notify this execution's chain adapter that a connection closed.
	///
	/// The connection belongs to exactly one of the two buses, so both are
	/// offered the close and only the owner reacts. A miss is reported as an
	/// early close once, against this execution's own bus, because that is the
	/// bus whose connects this execution's ids race. Bumping both would fail
	/// unrelated connects on the shared bus for every close an execution makes.
	pub fn notify_chain_closed(&self, connection_id: u32) {
		let shared = self.shared_events.close_chain_if_registered(connection_id);
		let scoped = self.events.close_chain_if_registered(connection_id);
		if !shared && !scoped {
			self.events.note_early_chain_close();
		}
	}

	/// Push a complete native Chat room-list replacement to this execution.
	pub fn notify_chat_rooms_changed(&self, rooms: Vec<v01::ChatRoom>) {
		self.events.notify_chat_rooms_changed(rooms);
	}

	/// Publish one native Chat action, buffering it until the product
	/// connection subscribes.
	pub fn publish_chat_action(
		&self,
		action: v01::HostChatActionSubscribeItem,
	) -> Result<(), crate::ProductRuntimeError> {
		self.require_chat()?;
		self.chat_connection.publish(action.into())
	}

	/// Ask the product to draw one body, delivering each replacement tree to
	/// `observer` until the returned subscription is cancelled. A Pocket
	/// card's newest face is also kept, so the card has it offline.
	pub fn render(
		&self,
		request: truapi::latest::ProductRendererRenderRequest,
		observer: Arc<dyn NativeRendererObserver>,
	) -> Result<Arc<NativeSubscription>, crate::ProductRuntimeError> {
		self.require_renderer()?;
		let control = self
			.product_control
			.lock()
			.expect("native product control mutex poisoned")
			.clone()
			.ok_or(crate::ProductRuntimeError::NotConnected)?;
		let card = card_side(&request.context);
		let stream = control.render(request)?;
		let observer = match card {
			Some((card_id, side)) => keeping_faces(
				self.pocket.clone(),
				self.product.product_id.clone(),
				card_id,
				side,
				observer,
				&self.spawner,
			),
			None => observer,
		};
		Ok(observe_renderer(stream, observer, self.spawner.clone()))
	}

	/// Follow the resolved materials of `tree`, a body this execution's product rendered in
	/// `context`: `observer` gets it now and after each change, until
	/// cancelled. A node that falls back is logged and reported to the product
	/// through `Renderer::failure_subscribe`. Unless `float_filterable`, the
	/// shaders filter 32-bit float images themselves.
	pub fn resolve_materials(
		&self,
		tree: latest::RendererNode,
		context: latest::RenderContext,
		float_filterable: bool,
		observer: Box<dyn NativeMaterialsObserver>,
	) -> Arc<NativeMaterialsResolution> {
		let channel = self.renderer_failures.clone();
		let reported = context.clone();
		let failures = Box::new(move |failure: crate::NodeFallback| {
			let item = failure.report(reported.clone());
			// A product that never subscribes fills the buffer, and later
			// reports are dropped: the device log still has them.
			let _ = channel.publish(item.into());
		});
		resolve_materials(
			&self.runtime,
			tree,
			context,
			float_filterable,
			observer.into(),
			failures,
			&self.spawner,
		)
	}

	/// Publish one action triggered inside a product-rendered body, buffering
	/// it until the product connection subscribes.
	pub fn publish_renderer_action(
		&self,
		item: truapi::latest::HostRendererActionSubscribeItem,
	) -> Result<(), crate::ProductRuntimeError> {
		self.require_renderer()?;
		self.renderer_connection.publish(item.into())
	}

	/// Permanently shut down this executable and all of its connection state.
	///
	/// This is named `shutdown` rather than `close` because UniFFI Kotlin
	/// objects already implement `AutoCloseable.close()` for releasing the
	/// foreign object handle.
	pub fn shutdown(&self) {
		if self.closed.swap(true, Ordering::AcqRel) {
			return;
		}
		self.stop_bridge();
		self.permission_grants.clear();
		self.chat_connection.close();
		self.renderer_connection.close();
		self.renderer_failures.close();
	}
}

/// Hands one bridge line to `callbacks`, if the table lists its marker.
///
/// The bridge raises its markers straight at the host rather than through the
/// tracing layer, so the table check and the detail cap the layer applies are
/// applied here instead. Both bridge loggers route through this, the listener's
/// and each execution's. An unlisted marker is dropped, because nothing
/// downstream knows what its detail carries.
pub(crate) fn forward_bridge_line(callbacks: &dyn HostCallbacks, marker: &str, detail: &str) {
	if markers::class_of(marker).is_none() {
		return;
	}
	callbacks.on_core_log(
		marker.to_string(),
		truncate_to_chars(detail, HOST_SINK_DETAIL_MAX_CHARS).to_string(),
	);
}

#[uniffi::export]
impl NativeProductExecution {
	/// Register this execution with its own token on the host's shared listener.
	/// `bind_port` applies only when the listener first starts.
	pub fn start_ws_bridge(&self, bind_port: u16) -> Result<WsBridgeEndpoint, WsBridgeStartError> {
		if self.closed.load(Ordering::Acquire) {
			return Err(WsBridgeStartError::Io("product execution is closed".to_string()));
		}
		let mut guard = self.bridge_token.lock().expect("native product bridge mutex poisoned");
		if guard.is_some() {
			return Err(WsBridgeStartError::AlreadyRunning);
		}
		let logger: BridgeLogger = {
			let callbacks = self.callbacks.clone();
			Arc::new(move |marker: &str, detail: &str| {
				forward_bridge_line(callbacks.as_ref(), marker, detail);
			})
		};
		let runtime = self.runtime.clone();
		let product = self.product.clone();
		let adapters = self.adapters();
		let product_control = self.product_control.clone();
		let runtime_factory = Arc::new(move |sink| {
			let product_runtime =
				runtime.product_runtime_with(product.clone(), adapters.clone(), sink);
			*product_control.lock().expect("native product control mutex poisoned") =
				Some(product_runtime.control());
			product_runtime
		});
		let endpoint = self.ws_bridge.register(bind_port, runtime_factory, logger)?;
		*guard = Some(endpoint.token.clone());
		Ok(endpoint)
	}

	/// Revoke this execution's bridge registration while leaving it reusable.
	pub fn stop_ws_bridge(&self) {
		self.stop_bridge();
	}
}

#[uniffi::export]
impl NativeTrUApiHostRuntime {
	/// Rebind the shared bridge listener on its port, keeping every
	/// execution's endpoint valid. iOS reclaims a suspended app's listening
	/// sockets, so call this each time the app returns to the foreground.
	pub fn relisten_ws_bridge(&self) {
		self.ws_bridge.relisten();
	}
}

impl Drop for NativeProductExecution {
	fn drop(&mut self) {
		self.shutdown();
	}
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod permission_tests;
