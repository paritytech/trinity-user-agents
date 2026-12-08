//! Role-neutral runtime services shared by product-facing runtimes.
//!
//! This module owns only infrastructure that is valid for both pairing hosts
//! and signing hosts. Pairing state, signing state, active sessions, and role
//! controls live on the concrete role objects.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::{
	collections::VecDeque,
	sync::{Arc, Mutex, OnceLock, Weak},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::durable::{DurableTxEngine, DurableWorkObserver};
#[cfg(not(target_arch = "wasm32"))]
use crate::store::{Db, DbError};
use crate::{
	Spawner,
	chain::ExtrinsicService,
	chain_runtime::{ChainRuntime, HostChainProvider},
	host_logic::{dotns_gateway::DotnsIdentity, worker::WorkerLedger},
	platform::{
		BalancePlatform, ChatPlatform, ContactsPlatform, GamePlatform, HostInfo, PaymentPlatform,
		PermissionAuthorizationRequest,
		CoinageWalletHost, IdentityBackendHost,
		PermissionStatusHost, Platform, PocketPlatform, ScannerPlatform, Stack, TopUpPlatform,
		ProfilePlatform,
	},
	runtime::{
		bulletin_rpc::BulletinRpc, identity::SessionAccounts, product_manifest::ManifestSource,
		media::MediaService,
		single_flight::SingleFlight, sso_responder_service::DevicePairingObserver,
		statement_store_rpc::StatementStoreRpc,
	},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
	encrypted_storage::EncryptedStorage,
	installation::InstallationIdProvider,
	materials::Materials,
	nft::{HoldingTracker, NftLedger},
	nft_purse::{NftPurses, NftPursesDeps, StaticReceiveSecret},
};
use truapi::latest;

/// Upper bound on the in-core preimage cache. The cache is a bridge until
/// content propagates to the lookup backend, not a store, so it stays small.
const PREIMAGE_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Upper bound on accepted statements retained while the remote Statement
/// Store catches up.
const STATEMENT_CACHE_MAX_ENTRIES: usize = 64;

/// dotNS reads running now. Callers asking for the same thing while one runs
/// wait for its answer, so a burst of them reads Asset Hub once, not once each.
#[derive(Clone)]
pub struct DotnsReads {
	/// Root manifest reads, by product label.
	pub root_manifests: SingleFlight<String, Result<Option<String>, ManifestSource>>,
	/// Worker manifest reads, by product label.
	pub worker_manifests: SingleFlight<String, Result<Option<String>, String>>,
	/// Username lookups, by the accounts they read. The keys are never
	/// written to storage or to a log.
	pub identities: SingleFlight<SessionAccounts, Result<Option<DotnsIdentity>, String>>,
}

impl DotnsReads {
	/// Reads spawned through `spawner`.
	pub fn new(spawner: Spawner) -> Self {
		Self {
			root_manifests: SingleFlight::new(spawner.clone()),
			worker_manifests: SingleFlight::new(spawner.clone()),
			identities: SingleFlight::new(spawner),
		}
	}
}

/// Infrastructure shared by all product runtimes created from one host role.
pub struct RuntimeServices {
	/// Host platform backing all syscalls.
	pub platform: Arc<dyn Platform>,
	/// Host-owned receiving state survives every product connection closing.
	pub receiving: Arc<crate::runtime::receiving::ReceivingService>,
	/// Permission decisions and prompt cancellation shared by every execution.
	pub(crate) permissions: Arc<crate::host_internal::permissions::PermissionAuthority>,
	/// Host identity reported to products via `System::host_info`.
	pub host_info: HostInfo,
	/// Host chat adapter, when the host serves the Chat capability. `None`
	/// makes every product chat call resolve as `Unsupported`.
	pub chat_platform: Option<Arc<dyn ChatPlatform>>,
	/// Injected native wallet remains the custody owner even when unavailable.
	pub(crate) native_wallet: Option<Arc<dyn CoinageWalletHost>>,
	identity_backend: OnceLock<Arc<dyn IdentityBackendHost>>,
	coinage_instance_override: Option<u32>,
	/// Host adapter reporting live OS permission state, installed once at
	/// startup by a host that can read it. Unset leaves device grants
	/// resolving from stored state alone.
	permission_status: OnceLock<Arc<dyn PermissionStatusHost>>,
	/// Host Pocket adapter, installed once at startup by a host with a Pocket
	/// surface. Unset leaves every product Pocket call `Unsupported`.
	pocket_platform: OnceLock<Arc<dyn PocketPlatform>>,
	validator_platform: OnceLock<Arc<dyn crate::platform::ValidatorPlatform>>,
	/// Funding sessions shared by every product runtime of this host.
	funding: Arc<crate::runtime::funding::FundingRegistry>,
	/// Funding providers the host offers, kept current against dotNS.
	funding_providers: crate::runtime::funding_providers::FundingProviders,
	/// Recent funding quote answers and the quotes each session was offered.
	funding_quotes: crate::runtime::funding_quotes::FundingQuotes,
	/// Host top-up engine, installed once at startup by a host that claims
	/// funds into the balance. Unset leaves every top-up `Unsupported`.
	top_up_platform: OnceLock<Arc<dyn TopUpPlatform>>,
	wallet_top_up: OnceLock<Arc<dyn TopUpPlatform>>,
	/// The host's payment engine, once installed.
	payment_platform: OnceLock<Arc<dyn PaymentPlatform>>,
	/// The host's balance view, once installed.
	balance_platform: OnceLock<Arc<dyn BalancePlatform>>,
	/// Host contacts adapter, installed once at startup by a host with a
	/// contact picker. Unset leaves every product contacts call `Unsupported`.
	contacts_platform: OnceLock<Arc<dyn ContactsPlatform>>,
	/// Contact handles already resolved, shared by every product runtime of
	/// this host and emptied when the host says its contacts changed.
	pub contact_handle_cache: Arc<crate::runtime::contacts::ContactHandleCache>,
	/// Host presenter for product-referenced profiles.
	profile_platform: OnceLock<Arc<dyn ProfilePlatform>>,
	/// Contact avatar layers scoped to each connection.
	pub(crate) contact_avatars: crate::runtime::profile::avatars::ContactAvatarPlacements,
	/// Contact label layers scoped to each connection.
	pub(crate) contact_labels: crate::runtime::contacts::ContactLabelPlacements,
	/// Serializes profile audience edits, publications and received grants.
	pub(crate) profile_state_gate: futures::lock::Mutex<()>,
	/// dotNS reads running now, shared by the callers that overlap them.
	pub dotns_reads: DotnsReads,
	/// Public profile resolution and native cache retention shared by host callers.
	pub public_profiles: Arc<crate::public_profile::PublicProfilesService>,
	/// Host Game adapter, installed once at startup by a host that can hold
	/// reminders. Unset leaves every product Game call `Unsupported`.
	game_platform: OnceLock<Arc<dyn GamePlatform>>,
	/// Host scanner, installed once at startup by a host that can draw a
	/// viewfinder. Unset leaves every product scan `Unsupported`.
	scanner_platform: OnceLock<Arc<dyn ScannerPlatform>>,
	/// Whether a scan is open. Shared by every product runtime of this host,
	/// because the device has one viewfinder.
	scan_open: AtomicBool,
	/// Host observer told when a device finishes pairing with this signing
	/// host. Unset leaves a paired device unannounced.
	device_pairing_observer: OnceLock<Arc<dyn DevicePairingObserver>>,
	/// Core-owned database, installed once at startup by a host that
	/// configured one. Unset makes every durable consumer report
	/// [`DbError::NotConfigured`].
	#[cfg(not(target_arch = "wasm32"))]
	core_db: OnceLock<Db>,
    /// Complete optional capture/RTC/compositor backend; absent is Unsupported.
    media_platform: OnceLock<Arc<dyn crate::platform::MediaPlatform>>,
    /// Serializes Media's final authorization/commit with administrative revocation.
    /// Never held while presenting consent UI.
    pub(crate) media_permission_gate: futures::lock::Mutex<()>,
    /// Invalidates outstanding consent on every permission mutation, including
    /// an undetermined-to-undetermined administrative reset.
    media_permission_revision: AtomicU64,
    /// Live product Media services, without retaining product runtimes.
    media: Mutex<Vec<Weak<MediaService>>>,
	/// Durable transaction engine over the core database, installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	durable_engine: OnceLock<Arc<DurableTxEngine>>,
	/// The NFT ledger (purse records and item keys) over the core database,
	/// installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	nft_ledger: OnceLock<NftLedger>,
	/// The materials on the device, over the core database, installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	materials: OnceLock<Materials>,
	/// Whether the host draws materials, from its configuration.
	materials_enabled: AtomicBool,
	/// The secret that opens `Static` NFT cheques, installed with the ledger.
	#[cfg(not(target_arch = "wasm32"))]
	static_receive_secret: OnceLock<Arc<dyn StaticReceiveSecret>>,
	/// Keeps the ledger's holdings in step with the chain, installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	holding_tracker: OnceLock<HoldingTracker>,
	/// Provider of the installation id NFT purse item keys are derived under.
	#[cfg(not(target_arch = "wasm32"))]
	installation_provider: OnceLock<Arc<dyn InstallationIdProvider>>,
	/// Host storage encrypted at rest, for secrets the core database must not
	/// hold.
	#[cfg(not(target_arch = "wasm32"))]
	encrypted_storage: OnceLock<Arc<dyn EncryptedStorage>>,
	/// Host observer told whether durable work is pending. Unset leaves
	/// recovery to whoever calls it.
	#[cfg(not(target_arch = "wasm32"))]
	durable_work_observer: OnceLock<Arc<dyn DurableWorkObserver>>,
	/// The stack the host runs, fixed for the life of the runtime.
	stack: Stack,
	/// Reference counts per product worker.
	pub worker_ledger: WorkerLedger,
	/// Shared chainHead-v1 runtime behind the Chain surface.
	pub chain: ChainRuntime,
	/// Builds the core's own extrinsics over `chain`.
	pub extrinsics: Arc<ExtrinsicService>,
	/// People-chain statement store RPC client.
	pub statement_store: StatementStoreRpc,
	/// In-core Bulletin submission over the configured Bulletin chain.
	pub bulletin: BulletinRpc,
	/// Serializes persisted upload quota and revocation across product executions.
	pub(crate) automatic_preimage_gate: futures::lock::Mutex<()>,
	/// Runtime metadata and chain state shared by allowance paths, per chain.
	pub chain_context: crate::runtime::statement_allowance::ChainContextCache,
	/// Values from confirmed in-core submissions, served to `lookup_subscribe`
	/// until the host's content backend has them. Byte-bounded, oldest-first.
	preimage_cache: Mutex<PreimageCache>,
	/// Preimages a test host kept instead of submitting. Unbounded, unlike
	/// `preimage_cache`: nothing else holds them, so evicting one would leave
	/// its key unresolvable for the rest of the run.
	#[cfg(feature = "test-host")]
	local_preimages: Mutex<std::collections::HashMap<[u8; 32], Vec<u8>>>,
	/// Confirmed submissions served to new subscriptions until the remote
	/// Statement Store reports them.
	statement_cache: Mutex<StatementCache>,
	/// Task spawner for background runtime work.
	pub spawner: Spawner,
	next_core_instance: AtomicU64,
}

impl RuntimeServices {
	/// The host reports that `product_id`'s worker stopped without being
	/// asked to. While something holds it, it is started again once the
	/// ledger's backoff for its run of crashes has passed.
	pub fn worker_exited(self: &Arc<Self>, product_id: &crate::platform::ProductId) {
		let Some(wait_ms) = self.worker_ledger.exited(product_id, crate::current_unix_millis())
		else {
			return;
		};
		let services = Arc::downgrade(self);
		let product_id = product_id.clone();
		self.spawner.spawn(async move {
			futures_timer::Delay::new(core::time::Duration::from_millis(wait_ms)).await;
			if let Some(services) = services.upgrade() {
				services.worker_ledger.restart(&product_id);
			}
		});
	}

	/// Build role-neutral runtime services from the platform, the host
	/// identity reported to products, and the stack whose People chain backs
	/// the statement store, whose Bulletin chain takes in-core preimage
	/// submissions, and whose Asset Hub product manifests resolve from.
	pub fn new(
		platform: Arc<dyn Platform>,
		host_info: HostInfo,
		stack: Stack,
		spawner: Spawner,
	) -> Arc<Self> {
		Self::with_platforms(platform, host_info, stack, spawner, None, None)
	}

	/// Same as [`Self::new`], with the host's optional chat and contacts adapters.
	pub fn with_platforms(
		platform: Arc<dyn Platform>,
		host_info: HostInfo,
		stack: Stack,
		spawner: Spawner,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
		contacts_platform: Option<Arc<dyn ContactsPlatform>>,
	) -> Arc<Self> {
		Self::with_wallet(
			platform, host_info, stack, spawner, chat_platform, contacts_platform, None, None,
		)
	}

	/// Compose the wallet only on the signing side.
	#[allow(clippy::too_many_arguments)]
	pub(crate) fn with_wallet(
		platform: Arc<dyn Platform>,
		host_info: HostInfo,
		stack: Stack,
		spawner: Spawner,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
		contacts_platform: Option<Arc<dyn ContactsPlatform>>,
		native_wallet: Option<Arc<dyn CoinageWalletHost>>,
		coinage_instance_override: Option<u32>,
	) -> Arc<Self> {
		let chain_provider = Arc::new(HostChainProvider::new(platform.clone()));
		let chain = ChainRuntime::new(chain_provider, spawner.clone());
		let public_profiles = Arc::new(crate::public_profile::PublicProfilesService::new(
			chain.clone(),
			stack.chains().asset_hub,
			spawner.clone(),
		));
		let statement_store = StatementStoreRpc::new(
			platform.clone(),
			chain.clone(),
			stack.chains().people,
			spawner.clone(),
		);
		let extrinsics = Arc::new(ExtrinsicService::over_chain(chain.clone(), platform.clone()));
		let bulletin = BulletinRpc::new(chain.clone(), extrinsics.clone(), stack.chains().bulletin);
		// The funding registry follows sessions through the services it
		// belongs to, so it is built holding them.
		Arc::new_cyclic(|services| Self {
			receiving: Arc::new(crate::runtime::receiving::ReceivingService::new(
				platform.clone(),
				spawner.clone(),
			)),
			platform,
			permissions: Arc::default(),
			host_info,
			chat_platform,
			native_wallet,
			identity_backend: OnceLock::new(),
			coinage_instance_override,
			permission_status: OnceLock::new(),
			pocket_platform: OnceLock::new(),
			validator_platform: OnceLock::new(),
			funding: Arc::new(crate::runtime::funding::FundingRegistry::new(services.clone())),
			funding_providers: Default::default(),
			funding_quotes: Default::default(),
			top_up_platform: OnceLock::new(),
			wallet_top_up: OnceLock::new(),
			payment_platform: OnceLock::new(),
			balance_platform: OnceLock::new(),
			contacts_platform: contacts_platform.map(OnceLock::from).unwrap_or_default(),
			contact_handle_cache: Default::default(),
			profile_platform: OnceLock::new(),
			contact_avatars: Default::default(),
			contact_labels: Default::default(),
			profile_state_gate: Default::default(),
			dotns_reads: DotnsReads::new(spawner.clone()),
			public_profiles,
			game_platform: OnceLock::new(),
			scanner_platform: OnceLock::new(),
			scan_open: AtomicBool::new(false),
			device_pairing_observer: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			core_db: OnceLock::new(),
            media_platform: OnceLock::new(),
            media_permission_gate: futures::lock::Mutex::new(()),
            media_permission_revision: AtomicU64::new(0),
            media: Mutex::new(Vec::new()),
			#[cfg(not(target_arch = "wasm32"))]
			durable_engine: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			nft_ledger: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			materials: OnceLock::new(),
			materials_enabled: AtomicBool::new(false),
			#[cfg(not(target_arch = "wasm32"))]
			static_receive_secret: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			holding_tracker: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			installation_provider: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			encrypted_storage: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			durable_work_observer: OnceLock::new(),
			stack,
			worker_ledger: WorkerLedger::default(),
			chain,
			extrinsics,
			statement_store,
			bulletin,
			automatic_preimage_gate: futures::lock::Mutex::new(()),
			chain_context: crate::runtime::statement_allowance::ChainContextCache::default(),
			preimage_cache: Mutex::new(PreimageCache::default()),
			#[cfg(feature = "test-host")]
			local_preimages: Mutex::new(std::collections::HashMap::new()),
			statement_cache: Mutex::new(StatementCache::default()),
			spawner,
			next_core_instance: AtomicU64::new(1),
		})
	}

	/// Install the host's live OS permission-status adapter.
	///
	/// Set-once, so a capability cannot be swapped out from under a running
	/// product. Returns whether this call installed it.
	pub fn install_permission_status_host(&self, host: Arc<dyn PermissionStatusHost>) -> bool {
		self.permission_status.set(host).is_ok()
	}

	/// The stack the host runs.
	pub fn stack(&self) -> &Stack {
		&self.stack
	}

	pub(crate) fn install_identity_backend_host(&self, host: Arc<dyn IdentityBackendHost>) -> bool {
		self.identity_backend.set(host).is_ok()
	}

	pub(crate) fn identity_backend_host(&self) -> Option<Arc<dyn IdentityBackendHost>> {
		self.identity_backend.get().cloned()
	}

	pub(crate) fn coinage_instance_id(&self) -> Option<u32> {
		self.stack.coinage().map(|coinage| coinage.instance).or(self.coinage_instance_override)
	}

	pub(crate) fn coinage_available(&self) -> bool {
		self.stack.coinage().is_none_or(|coinage| {
			coinage.chain == "People"
				&& self.coinage_instance_override.is_none_or(|instance| instance == coinage.instance)
		})
	}

	/// The Asset Hub dotNS reads run against.
	///
	/// Fixed by construction, so the chain a grant is adjudicated against
	/// cannot move under a running product.
	pub fn asset_hub_chain_genesis_hash(&self) -> [u8; 32] {
		self.stack.chains().asset_hub
	}

	/// The host's live OS permission-status adapter, when one is installed.
	pub fn permission_status_host(&self) -> Option<Arc<dyn PermissionStatusHost>> {
		self.permission_status.get().cloned()
	}

	/// Install the host's Pocket adapter.
	///
	/// Set-once, like every optional capability, so the card collection cannot
	/// change hands under a running product. Returns whether this call
	/// installed it.
	pub fn install_pocket_platform(&self, platform: Arc<dyn PocketPlatform>) -> bool {
		self.pocket_platform.set(platform).is_ok()
	}

	/// Install protected validator custody once, before creating connections.
	pub fn install_validator_platform(&self, platform: Arc<dyn crate::platform::ValidatorPlatform>) -> bool {
		self.validator_platform.set(platform).is_ok()
	}

	/// The host's protected validator custody adapter, when installed.
	pub fn validator_platform(&self) -> Option<Arc<dyn crate::platform::ValidatorPlatform>> {
		self.validator_platform.get().cloned()
	}

	/// Funding sessions shared by every product runtime of this host.
	pub fn funding(&self) -> &Arc<crate::runtime::funding::FundingRegistry> {
		&self.funding
	}

	/// The funding providers the host offers.
	pub fn funding_providers(&self) -> &crate::runtime::funding_providers::FundingProviders {
		&self.funding_providers
	}

	/// Recent quote answers and the quotes each session was offered.
	pub fn funding_quotes(&self) -> &crate::runtime::funding_quotes::FundingQuotes {
		&self.funding_quotes
	}

	/// Install the host's top-up engine. Set-once; returns whether this call
	/// installed it.
	pub fn install_top_up_platform(&self, platform: Arc<dyn TopUpPlatform>) -> bool {
		let installed = self.top_up_platform.set(platform).is_ok();
		// Funding sessions waiting on the engine can be followed now.
		self.funding.wake();
		installed
	}

	pub(crate) fn install_wallet_top_up<H: crate::runtime::AccountHolder>(&self, holder: &Arc<H>) {
		let _ = self.wallet_top_up.set(super::wallet_top_up::WalletTopUps::new(holder, self.spawner.clone()));
	}

	/// The host's top-up engine, when one is installed.
	pub fn top_up_platform(&self) -> Option<Arc<dyn TopUpPlatform>> {
		self.top_up_platform.get().or_else(|| self.wallet_top_up.get()).cloned()
	}

	/// Install the host's payment engine. Set-once; returns whether this
	/// call installed it.
	pub fn install_payment_platform(&self, platform: Arc<dyn PaymentPlatform>) -> bool {
		let installed = self.payment_platform.set(platform).is_ok();
		// Funding sessions waiting on the engine can be followed now.
		self.funding.wake();
		installed
	}

	/// The host's payment engine, when one is installed.
	pub fn payment_platform(&self) -> Option<Arc<dyn PaymentPlatform>> {
		self.payment_platform.get().cloned()
	}

	/// Install the host's balance view. Set-once; returns whether this call
	/// installed it.
	pub fn install_balance_platform(&self, platform: Arc<dyn BalancePlatform>) -> bool {
		self.balance_platform.set(platform).is_ok()
	}

	/// The host's balance view, when one is installed.
	pub fn balance_platform(&self) -> Option<Arc<dyn BalancePlatform>> {
		self.balance_platform.get().cloned()
	}

	/// The host's Pocket adapter, when one is installed.
	pub fn pocket_platform(&self) -> Option<Arc<dyn PocketPlatform>> {
		self.pocket_platform.get().cloned()
	}

	/// Install the host's Game adapter.
	///
	/// Set-once, like every optional capability, so reminders cannot change
	/// hands under a running product. Returns whether this call installed it.
	pub fn install_game_platform(&self, platform: Arc<dyn GamePlatform>) -> bool {
		self.game_platform.set(platform).is_ok()
	}

	/// The host's Game adapter, when one is installed.
	pub fn game_platform(&self) -> Option<Arc<dyn GamePlatform>> {
		self.game_platform.get().cloned()
	}

	/// Install the host's contacts adapter. Answers whether this call was the
	/// one that installed it.
	pub fn install_contacts_platform(&self, platform: Arc<dyn ContactsPlatform>) -> bool {
		self.contacts_platform.set(platform).is_ok()
	}

	/// The host's contacts adapter, when one is installed.
	pub fn contacts_platform(&self) -> Option<Arc<dyn ContactsPlatform>> {
		self.contacts_platform.get().cloned()
	}

	/// Install the host presenter, which cannot change during a runtime's life.
	pub fn install_profile_platform(&self, platform: Arc<dyn ProfilePlatform>) -> bool {
		self.profile_platform.set(platform).is_ok()
	}

	/// The host presenter, when served.
	pub fn profile_platform(&self) -> Option<Arc<dyn ProfilePlatform>> {
		self.profile_platform.get().cloned()
	}

	/// Forget handles, labels and avatars belonging to the preceding wallet session.
	pub fn contacts_session_changed(&self) {
		self.contact_handle_cache.clear();
		self.contact_labels.session_changed(self.contact_handle_cache.generation(), &self.spawner);
		self.contact_avatars.session_changed(self.contact_handle_cache.generation(), &self.spawner);

	}

	/// Forget cached handles and redraw handle-based avatars from current contacts.
	pub fn invalidate_contacts(&self) {
		self.contact_handle_cache.clear();
		self.contact_avatars.contacts_changed(&self.spawner);
	}

	/// Install the host's scanner. Answers whether this call was the one that
	/// installed it.
	pub fn install_scanner_platform(&self, platform: Arc<dyn ScannerPlatform>) -> bool {
		self.scanner_platform.set(platform).is_ok()
	}

	/// The host's scanner, when one is installed.
	pub fn scanner_platform(&self) -> Option<Arc<dyn ScannerPlatform>> {
		self.scanner_platform.get().cloned()
	}

	/// Claim the one open scan, or `None` while another holds it. Dropping the
	/// claim frees it, so a cancelled or failed scan cannot keep it.
	pub fn claim_scan(&self) -> Option<ScanClaim<'_>> {
		self.scan_open
			.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
			.ok()
			.map(|_| ScanClaim(&self.scan_open))
	}

	/// Install the host's device-pairing observer.
	///
	/// Set-once, like every optional capability, so the surface that announces
	/// a new device cannot change hands between two pairings. Returns whether
	/// this call installed it.
	pub fn install_device_pairing_observer(
		&self,
		observer: Arc<dyn DevicePairingObserver>,
	) -> bool {
		self.device_pairing_observer.set(observer).is_ok()
	}

	/// The host's device-pairing observer, when one is installed.
	pub fn device_pairing_observer(&self) -> Option<Arc<dyn DevicePairingObserver>> {
		self.device_pairing_observer.get().cloned()
	}

	/// Install the core database, which also stores the funding sessions.
	///
	/// Set-once, so durable state cannot move to another file under a running
	/// consumer. Returns `None` if a database was already installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub(crate) fn install_core_db(&self, db: Db) -> Option<()> {
		self.core_db.set(db.clone()).ok()?;
		self.public_profiles.install_db(db.clone())?;
		self.funding.install_db(db).then_some(())
	}

	/// The core database.
	#[cfg(not(target_arch = "wasm32"))]
	pub(crate) fn core_db(&self) -> Result<Db, DbError> {
		self.core_db.get().cloned().ok_or(DbError::NotConfigured)
	}

    /// Install the complete Media backend once, before serving products.
    pub(crate) fn install_media_platform(
        &self,
        platform: Arc<dyn crate::platform::MediaPlatform>,
    ) -> bool {
        self.media_platform.set(platform).is_ok()
    }

    /// The complete host Media backend, when installed.
    pub(crate) fn media_platform(&self) -> Option<Arc<dyn crate::platform::MediaPlatform>> {
        self.media_platform.get().cloned()
    }

    pub(crate) fn register_media(&self, media: &Arc<MediaService>) {
        let mut registry = self.media.lock().expect("media registry mutex poisoned");
        registry.retain(|entry| entry.strong_count() != 0);
        let media = Arc::downgrade(media);
        if !registry.iter().any(|entry| entry.ptr_eq(&media)) {
            registry.push(media);
        }
    }

    pub(crate) fn media_permission_revision(&self) -> u64 {
        self.media_permission_revision.load(Ordering::Acquire)
    }

    /// Reserve a fresh revision before a permission write while holding the
    /// gate. Exhaustion fails closed rather than wrapping to an old prompt.
    pub(crate) fn advance_media_permission_revision(&self) -> Result<(), latest::GenericError> {
        self.media_permission_revision
            .try_update(Ordering::AcqRel, Ordering::Acquire, |revision| revision.checked_add(1))
            .map(|_| ())
            .map_err(|_| latest::GenericError {
                reason: "Permission revision exhausted".into(),
            })
    }

    /// Called after a successful administrative denial/reset, with the permission
    /// gate still held. Each service synchronously fences matching resources
    /// before arranging asynchronous backend cleanup.
    pub(crate) fn notify_media_permission_revoked(
        &self,
        product_id: &str,
        request: &PermissionAuthorizationRequest,
    ) {
        for media in self.media_for_product(product_id) {
            media.permissions_revoked(request);
        }
    }

    pub(super) fn notify_media_calling_authorized(
        &self,
        product_id: &str,
        request: &PermissionAuthorizationRequest,
    ) {
        if !matches!(request, PermissionAuthorizationRequest::Calling { .. }) { return; }
        for media in self.media_for_product(product_id) {
            media.refresh_granted_calling(request.clone());
        }
    }

    fn media_for_product(&self, product_id: &str) -> Vec<Arc<MediaService>> {
        let mut media = {
            let mut registry = self.media.lock().expect("media registry mutex poisoned");
            registry.retain(|entry| entry.strong_count() != 0);
            registry.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        };
        // Dropping the last strong service can invoke the host spawner.
        media.retain(|media| media.product_id() == product_id);
        media
    }

	/// Install the durable transaction engine. Set-once, like the database it
	/// runs on. Returns whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_durable_engine(&self, engine: Arc<DurableTxEngine>) -> bool {
		self.durable_engine.set(engine).is_ok()
	}

	/// The durable transaction engine, once the core database is installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn durable_engine(&self) -> Option<Arc<DurableTxEngine>> {
		self.durable_engine.get().cloned()
	}

	/// Install the materials on the device. Set-once, like the database they
	/// are kept in. Returns whether this call installed them.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_materials(&self, materials: Materials) -> bool {
		self.materials.set(materials).is_ok()
	}

	/// The materials on the device, once installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn materials(&self) -> Option<Materials> {
		self.materials.get().cloned()
	}

	/// Let the host draw materials, as its configuration asks.
	pub fn enable_materials(&self) {
		self.materials_enabled.store(true, Ordering::Relaxed);
	}

	/// Whether the host draws materials at all.
	pub fn materials_enabled(&self) -> bool {
		self.materials_enabled.load(Ordering::Relaxed)
	}

	/// Whether the host draws materials of format `version` requiring
	/// `features`.
	pub fn draws_materials(&self, version: u32, features: &[String]) -> bool {
		#[cfg(not(target_arch = "wasm32"))]
		{
			crate::materials::draws(self.materials_enabled(), version, features)
		}
		#[cfg(target_arch = "wasm32")]
		{
			let _ = (version, features);
			false
		}
	}

	/// The resolved materials of `tree` in `context`, its shaders in
	/// `language`, filtering 32-bit float images themselves unless
	/// `float_filterable`. Each node that falls back reaches `failures` once. Until the materials
	/// are installed over a core database, every node draws plain.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn resolve_materials(
		&self,
		tree: &latest::RendererNode,
		context: &latest::RenderContext,
		language: crate::ShaderLanguage,
		float_filterable: bool,
		failures: Box<dyn Fn(crate::NodeFallback) + Send + Sync>,
	) -> crate::MaterialsResolution {
		let Some(materials) = self.materials() else {
			tracing::warn!("no core database, so every material node draws plain");
			return crate::MaterialsResolution::plain(tree, context, failures);
		};
		let enabled = self.materials_enabled();
		let settings = crate::materials::ResolveSettings { enabled, language, float_filterable };
		materials.resolve(tree, context, settings, failures)
	}

	/// Install the NFT ledger. Set-once, like the database it runs on.
	/// Returns whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_nft_ledger(&self, ledger: NftLedger) -> bool {
		self.nft_ledger.set(ledger).is_ok()
	}

	/// Install the secret that opens `Static` NFT cheques. Set-once; returns
	/// whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_static_receive_secret(&self, secret: Arc<dyn StaticReceiveSecret>) -> bool {
		self.static_receive_secret.set(secret).is_ok()
	}

	/// Install the tracker of NFT holdings, which runs for as long as the
	/// services live. Set-once; returns whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_holding_tracker(&self, tracker: HoldingTracker) -> bool {
		self.holding_tracker.set(tracker).is_ok()
	}

	/// Install the provider of the installation id. Set-once; returns
	/// whether this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_installation_provider(&self, provider: Arc<dyn InstallationIdProvider>) -> bool {
		self.installation_provider.set(provider).is_ok()
	}

	/// The provider of the installation id, once installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn installation_provider(&self) -> Option<Arc<dyn InstallationIdProvider>> {
		self.installation_provider.get().cloned()
	}

	/// Install the host storage encrypted at rest. Set-once; returns whether
	/// this call installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_encrypted_storage(&self, storage: Arc<dyn EncryptedStorage>) -> bool {
		self.encrypted_storage.set(storage).is_ok()
	}

	/// The host storage encrypted at rest, once installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn encrypted_storage(&self) -> Option<Arc<dyn EncryptedStorage>> {
		self.encrypted_storage.get().cloned()
	}

	/// NFT purses, once their ledger, the encrypted storage and the static
	/// receive secret are installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn nft_purses(&self) -> Option<NftPurses> {
		let ledger = self.nft_ledger.get().cloned()?;
		let db = self.core_db.get().cloned()?;
		let encrypted = self.encrypted_storage.get().cloned()?;
		let static_secret = self.static_receive_secret.get().cloned()?;
		let statements = Arc::new(self.statement_store.clone());
		Some(NftPurses::new(NftPursesDeps { ledger, db, encrypted, static_secret, statements }))
	}

	/// Install the host's durable work observer. Returns whether this call
	/// installed it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_durable_work_observer(&self, observer: Arc<dyn DurableWorkObserver>) -> bool {
		self.durable_work_observer.set(observer).is_ok()
	}

	/// The host's durable work observer, when one is installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn durable_work_observer(&self) -> Option<Arc<dyn DurableWorkObserver>> {
		self.durable_work_observer.get().cloned()
	}

	/// Allocate the next per-product-runtime id, used to scope chain follow
	/// operation ids within the shared host runtime.
	pub fn next_core_instance(&self) -> u64 {
		self.next_core_instance.fetch_add(1, Ordering::Relaxed)
	}

	/// Store a preimage value under its key for later lookup hits.
	pub fn cache_preimage(&self, key: [u8; 32], value: Vec<u8>) {
		self.preimage_cache
			.lock()
			.expect("preimage cache mutex poisoned")
			.insert(key, value);
	}

	/// Keep a preimage a test host did not submit, for the rest of the run.
	#[cfg(feature = "test-host")]
	pub fn keep_local_preimage(&self, key: [u8; 32], value: Vec<u8>) {
		self.local_preimages
			.lock()
			.expect("local preimage store mutex poisoned")
			.insert(key, value);
	}

	/// Return a cached preimage value for `key`, if present.
	pub fn cached_preimage(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
		#[cfg(feature = "test-host")]
		if let Some(value) = self
			.local_preimages
			.lock()
			.expect("local preimage store mutex poisoned")
			.get(key)
		{
			return Some(value.clone());
		}
		self.preimage_cache.lock().expect("preimage cache mutex poisoned").get(key)
	}

	/// Retain a remotely accepted statement for read-after-write consistency.
	pub fn cache_statement(&self, statement: latest::SignedStatement) {
		self.statement_cache
			.lock()
			.expect("statement cache mutex poisoned")
			.insert(statement);
	}

	/// Return accepted statements matching a Statement Store topic filter.
	pub fn cached_statements(
		&self,
		kind: crate::host_logic::statement_store::TopicFilterKind,
		topics: &[[u8; 32]],
	) -> Vec<latest::SignedStatement> {
		self.statement_cache
			.lock()
			.expect("statement cache mutex poisoned")
			.matching(kind, topics)
	}

	/// Drop bridge entries once a remote subscription reports them.
	pub fn mark_statements_visible(&self, statements: &[latest::SignedStatement]) {
		self.statement_cache
			.lock()
			.expect("statement cache mutex poisoned")
			.remove_all(statements);
	}
}

/// Byte-bounded, insertion-ordered preimage cache.
#[derive(Default)]
struct PreimageCache {
	entries: VecDeque<([u8; 32], Vec<u8>)>,
	total_bytes: usize,
}

impl PreimageCache {
	fn insert(&mut self, key: [u8; 32], value: Vec<u8>) {
		if value.len() > PREIMAGE_CACHE_MAX_BYTES {
			return;
		}
		if let Some(index) = self.entries.iter().position(|(existing, _)| *existing == key) {
			let (_, old) = self.entries.remove(index).expect("index in range");
			self.total_bytes -= old.len();
		}
		self.total_bytes += value.len();
		self.entries.push_back((key, value));
		while self.total_bytes > PREIMAGE_CACHE_MAX_BYTES {
			let Some((_, evicted)) = self.entries.pop_front() else {
				break;
			};
			self.total_bytes -= evicted.len();
		}
	}

	fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
		self.entries
			.iter()
			.find(|(existing, _)| existing == key)
			.map(|(_, value)| value.clone())
	}
}

/// Entry-bounded, insertion-ordered Statement Store propagation bridge.
#[derive(Default)]
struct StatementCache {
	entries: VecDeque<latest::SignedStatement>,
}

impl StatementCache {
	fn insert(&mut self, statement: latest::SignedStatement) {
		if let Some(index) = self.entries.iter().position(|existing| existing == &statement) {
			self.entries.remove(index);
		}
		self.entries.push_back(statement);
		while self.entries.len() > STATEMENT_CACHE_MAX_ENTRIES {
			self.entries.pop_front();
		}
	}

	fn matching(
		&self,
		kind: crate::host_logic::statement_store::TopicFilterKind,
		topics: &[[u8; 32]],
	) -> Vec<latest::SignedStatement> {
		self.entries
			.iter()
			.filter(|statement| match kind {
				crate::host_logic::statement_store::TopicFilterKind::MatchAll => {
					topics.iter().all(|topic| statement.topics.contains(topic))
				},
				crate::host_logic::statement_store::TopicFilterKind::MatchAny => {
					topics.iter().any(|topic| statement.topics.contains(topic))
				},
			})
			.cloned()
			.collect()
	}

	fn remove_all(&mut self, statements: &[latest::SignedStatement]) {
		self.entries
			.retain(|cached| !statements.iter().any(|visible| visible == cached));
	}
}

/// The open scan. Frees the slot when dropped.
pub struct ScanClaim<'a>(&'a AtomicBool);

impl Drop for ScanClaim<'_> {
	fn drop(&mut self) {
		self.0.store(false, Ordering::Release);
	}
}
