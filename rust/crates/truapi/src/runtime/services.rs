//! Role-neutral runtime services shared by product-facing runtimes.
//!
//! This module owns only infrastructure that is valid for both pairing hosts
//! and signing hosts. Pairing state, signing state, active sessions, and role
//! controls live on the concrete role objects.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, Mutex, OnceLock, Weak},
};

use async_lock::OnceCell;
use core::future::Future;
use parity_scale_codec::Encode;

#[cfg(not(target_arch = "wasm32"))]
use crate::durable::{DurableTxEngine, DurableWorkObserver};
#[cfg(not(target_arch = "wasm32"))]
use crate::store::{Db, DbError};
use crate::{
	CoreRemoteConfig, CoreRemoteConfigTable, CoreRemoteConfigValue, Spawner,
	chain::ExtrinsicService,
	chain_runtime::{ChainRuntime, HostChainProvider},
	host_logic::statement_store::statement_expiry_elapsed,
	platform::{
		BalancePlatform, ChatPlatform, CoinageWalletHost, ContactsPlatform, CoreStorageKey,
		GamePlatform, HostInfo, MediaPlatform, PaymentPlatform, PermissionAuthorizationRequest,
		PermissionStatusHost, Platform, PocketPlatform, ProductId, ProductStorageScope,
		ScannerPlatform, Stack, TopUpPlatform,
	},
	runtime::{
		bulletin_rpc::BulletinRpc,
		identity::{SessionAccounts, SessionIdentityLookup},
		media::MediaService,
		single_flight::SingleFlight,
		sso_responder_service::DevicePairingObserver,
		statement_allowance,
		statement_store_rpc::StatementStoreRpc,
		worker_manager::WorkerManager,
	},
	unix_time::current_unix_secs,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
	encrypted_storage::EncryptedStorage,
	installation::InstallationProvider,
	materials::Materials,
	nft::{HoldingTracker, NftLedger},
	nft_purse::{NftPurses, NftPursesDeps, StaticReceiveSecret},
	pgas_claims::PgasClaims,
	product_transactions::ProductTransactions,
};
use truapi::latest;

/// Upper bound on the in-core preimage cache. The cache is a bridge until
/// content propagates to the lookup backend, not a store, so it stays small.
const PREIMAGE_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Upper bound on submitted statements kept for their products, across all
/// products of the host.
const STATEMENT_CACHE_MAX_ENTRIES: usize = 64;

/// dotNS reads running now. Callers asking for the same thing while one runs
/// wait for its answer, so a burst of them reads Asset Hub once, not once each.
#[derive(Clone)]
pub struct DotnsReads {
	/// Root manifest reads, by product label.
	pub root_manifests: SingleFlight<String, Result<Option<String>, String>>,
	/// Worker manifest reads, by product label.
	pub worker_manifests: SingleFlight<String, Result<Option<String>, String>>,
	/// Username lookups, by the accounts they read. The keys are never
	/// written to storage or to a log.
	pub(super) identities: SingleFlight<SessionAccounts, Result<SessionIdentityLookup, String>>,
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
	pub receiving: Arc<crate::runtime::receiving::ReceivingService>,
	pub(crate) native_wallet: Option<Arc<dyn CoinageWalletHost>>,
	profile_platform: OnceLock<Arc<dyn crate::platform::ProfilePlatform>>,
	pub(crate) contact_avatars: crate::runtime::profile::avatars::ContactAvatarPlacements,
	pub(crate) profile_state_gate: futures::lock::Mutex<()>,
	identity_backend: OnceLock<Arc<dyn crate::platform::IdentityBackendHost>>,
	pub contact_labels: crate::runtime::contacts::ContactLabelPlacements,
	pub(crate) permissions: Arc<crate::host_internal::permissions::PermissionAuthority>,
	/// Host identity reported to products via `System::host_info`.
	pub host_info: HostInfo,
	/// Host chat adapter, when the host serves the Chat capability. `None`
	/// makes every product chat call resolve as `Unsupported`.
	pub chat_platform: Option<Arc<dyn ChatPlatform>>,
	/// Host adapter reporting live OS permission state, installed once at
	/// startup by a host that can read it. Unset leaves device grants
	/// resolving from stored state alone.
	permission_status: OnceLock<Arc<dyn PermissionStatusHost>>,
	/// Host Pocket adapter, installed once at startup by a host with a Pocket
	/// surface. Unset leaves every product Pocket call `Unsupported`.
	pocket_platform: OnceLock<Arc<dyn PocketPlatform>>,
	pocket_faces: OnceLock<Arc<dyn crate::PocketFaceStore>>,
	/// Funding sessions shared by every product runtime of this host.
	funding: Arc<crate::runtime::funding::FundingRegistry>,
	/// Funding providers the host offers, kept current against dotNS.
	funding_providers: crate::runtime::funding_providers::FundingProviders,
	/// Recent funding quote answers and the quotes each session was offered.
	funding_quotes: crate::runtime::funding_quotes::FundingQuotes,
	/// Host top-up engine, installed once at startup by a host that claims
	/// funds into the balance. Unset leaves every top-up `Unsupported`.
	top_up_platform: OnceLock<Arc<dyn TopUpPlatform>>,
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
	/// Durable transaction engine over the core database, installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	durable_engine: OnceLock<Arc<DurableTxEngine>>,
	/// PGAS claims through the durable engine, installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	pgas_claims: OnceLock<PgasClaims>,
	/// Products' durable transactions, installed with the durable engine.
	#[cfg(not(target_arch = "wasm32"))]
	product_transactions: OnceLock<ProductTransactions>,
	/// The NFT ledger (purse records and item keys) over the core database,
	/// installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	nft_ledger: OnceLock<NftLedger>,
	/// The materials on the device, over the core database, installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	materials: OnceLock<Materials>,
	/// The core's Remote Config values, installed once at startup by a host
	/// that has any. Unset reads every key's fallback.
	remote_config: OnceLock<Arc<CoreRemoteConfigTable>>,
	/// The secret that opens `Static` NFT cheques, installed with the ledger.
	#[cfg(not(target_arch = "wasm32"))]
	static_receive_secret: OnceLock<Arc<dyn StaticReceiveSecret>>,
	/// Keeps the ledger's holdings in step with the chain, installed with it.
	#[cfg(not(target_arch = "wasm32"))]
	holding_tracker: OnceLock<HoldingTracker>,
	/// Provider of the installation id NFT purse item keys are derived under.
	#[cfg(not(target_arch = "wasm32"))]
	installation_provider: OnceLock<Arc<dyn InstallationProvider>>,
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
	workers: Arc<WorkerManager>,
	/// Shared chainHead-v1 runtime behind the Chain surface.
	pub chain: ChainRuntime,
	/// Builds the core's own extrinsics over `chain`.
	pub extrinsics: Arc<ExtrinsicService>,
	/// People-chain statement store RPC client.
	pub statement_store: StatementStoreRpc,
	/// In-core Bulletin submission over the configured Bulletin chain.
	pub bulletin: BulletinRpc,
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
	/// Statements products submitted, each served to its own product's new
	/// subscriptions until the remote Statement Store reports it or it expires.
	statement_cache: Mutex<StatementCache>,
	/// The move of each product's unscoped product storage values into each
	/// scope, shared by the product's connections so it runs once.
	unscoped_storage_moves: Mutex<HashMap<UnscopedStorageMove, Arc<OnceCell<()>>>>,
	/// Held while the core reads or fixes whose those values are, so it never
	/// fixes them to two different scopes.
	unscoped_storage_owner: async_lock::Mutex<()>,
	/// Task spawner for background runtime work.
	pub spawner: Spawner,
	next_core_instance: AtomicU64,
	/// Host calling backend, installed once at startup by a host that can
	/// place calls. Unset leaves every product `Media` call `Unsupported`.
	media_platform: OnceLock<Arc<dyn MediaPlatform>>,
	/// Locked while a calling permission is checked and acted on, and while it
	/// is changed. Never held while the user is asked.
	pub media_permission_gate: futures::lock::Mutex<()>,
	/// Changes of each product's permissions, including resets of unanswered
	/// ones, so an answer to an older question is dropped. Keyed by the product
	/// and its encoded request.
	permission_revisions: Mutex<HashMap<(ProductId, Vec<u8>), u64>>,
	/// The calling services of live product connections, for revocation.
	media: Mutex<Vec<Weak<MediaService>>>,
}

impl RuntimeServices {
	/// Install the host's calling backend. Returns whether this call
	/// installed it.
	pub fn install_media_platform(&self, platform: Arc<dyn MediaPlatform>) -> bool {
		self.media_platform.set(platform).is_ok()
	}

	/// The host's calling backend, when installed.
	pub fn media_platform(&self) -> Option<Arc<dyn MediaPlatform>> {
		self.media_platform.get().cloned()
	}

	/// Tell `media` of later permission revocations, for as long as it lives.
	pub fn register_media(&self, media: &Arc<MediaService>) {
		let mut registry = self.media.lock().expect("media registry mutex poisoned");
		registry.retain(|entry| entry.strong_count() != 0);
		let media = Arc::downgrade(media);
		if !registry.iter().any(|entry| entry.ptr_eq(&media)) {
			registry.push(media);
		}
	}

	/// Counts changes of `product_id`'s `request`; see
	/// [`Self::advance_permission_revision`].
	pub fn permission_revision(
		&self,
		product_id: &ProductId,
		request: &PermissionAuthorizationRequest,
	) -> u64 {
		self.permission_revisions
			.lock()
			.expect("permission revisions mutex poisoned")
			.get(&(product_id.clone(), request.encode()))
			.copied()
			.unwrap_or_default()
	}

	/// Reserve and return a new revision before a permission write, with the
	/// gate held. Questions about other products and permissions stay current.
	pub fn advance_permission_revision(
		&self,
		product_id: &ProductId,
		request: &PermissionAuthorizationRequest,
	) -> u64 {
		let mut revisions =
			self.permission_revisions.lock().expect("permission revisions mutex poisoned");
		let revision = revisions.entry((product_id.clone(), request.encode())).or_default();
		*revision += 1;
		*revision
	}

	/// End `product_id`'s use of what `request` no longer allows, with the
	/// permission gate still held. Nothing new starts once this returns, while
	/// the backend's own cleanup goes on after it.
	pub fn notify_media_permission_revoked(
		&self,
		product_id: &ProductId,
		request: &PermissionAuthorizationRequest,
	) {
		let media = {
			let mut registry = self.media.lock().expect("media registry mutex poisoned");
			registry.retain(|entry| entry.strong_count() != 0);
			registry.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
		};
		// Revocation calls into the host and may drop the last reference to a
		// service, so the registry is not locked here.
		for media in media {
			if media.product_id() == product_id {
				media.permissions_revoked(request);
			}
		}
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
		Self::with_platforms(platform, host_info, stack, spawner, None, None, None)
	}

	/// Same as [`Self::new`], with the host's optional chat, contacts and
	/// native wallet adapters.
	#[allow(clippy::too_many_arguments)]
	pub fn with_platforms(
		platform: Arc<dyn Platform>,
		host_info: HostInfo,
		stack: Stack,
		spawner: Spawner,
		chat_platform: Option<Arc<dyn ChatPlatform>>,
		contacts_platform: Option<Arc<dyn ContactsPlatform>>,
		native_wallet: Option<Arc<dyn CoinageWalletHost>>,
	) -> Arc<Self> {
		let chain_provider = Arc::new(HostChainProvider::new(platform.clone()));
		let chain = ChainRuntime::new(chain_provider, spawner.clone());
		let chain = match crate::stack::checks(&stack) {
			Some(checks) => chain.checking_genesis(checks.genesis_check()),
			None => chain,
		};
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
			native_wallet,
			profile_platform: OnceLock::new(),
			contact_avatars: Default::default(),
			profile_state_gate: Default::default(),
			identity_backend: OnceLock::new(),
			contact_labels: Default::default(),
			contact_handle_cache: Default::default(),
			permissions: Default::default(),
			platform,
			host_info,
			chat_platform,
			permission_status: OnceLock::new(),
			pocket_platform: OnceLock::new(),
			pocket_faces: OnceLock::new(),
			funding: Arc::new(crate::runtime::funding::FundingRegistry::new(services.clone())),
			funding_providers: Default::default(),
			funding_quotes: Default::default(),
			top_up_platform: OnceLock::new(),
			payment_platform: OnceLock::new(),
			balance_platform: OnceLock::new(),
			contacts_platform: contacts_platform.map_or_default(OnceLock::from),
			dotns_reads: DotnsReads::new(spawner.clone()),
			public_profiles,
			game_platform: OnceLock::new(),
			scanner_platform: OnceLock::new(),
			scan_open: AtomicBool::new(false),
			device_pairing_observer: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			core_db: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			durable_engine: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			pgas_claims: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			product_transactions: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			nft_ledger: OnceLock::new(),
			#[cfg(not(target_arch = "wasm32"))]
			materials: OnceLock::new(),
			remote_config: OnceLock::new(),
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
			workers: WorkerManager::new(spawner.clone()),
			chain,
			extrinsics,
			statement_store,
			bulletin,
			chain_context: crate::runtime::statement_allowance::ChainContextCache::default(),
			preimage_cache: Mutex::new(PreimageCache::default()),
			#[cfg(feature = "test-host")]
			local_preimages: Mutex::new(std::collections::HashMap::new()),
			statement_cache: Mutex::new(StatementCache::default()),
			unscoped_storage_moves: Mutex::new(HashMap::new()),
			unscoped_storage_owner: async_lock::Mutex::new(()),
			spawner,
			next_core_instance: AtomicU64::new(1),
			media_platform: OnceLock::new(),
			media_permission_gate: futures::lock::Mutex::new(()),
			permission_revisions: Mutex::new(HashMap::new()),
			media: Mutex::new(Vec::new()),
		})
	}

	/// Install the host's live OS permission-status adapter.
	///
	/// Set-once, so a capability cannot be swapped out from under a running
	/// product. Returns whether this call installed it.
	pub fn install_permission_status_host(&self, host: Arc<dyn PermissionStatusHost>) -> bool {
		self.permission_status.set(host).is_ok()
	}

	/// People's `NetworkSuffix`, read over `people`, the People chain's client.
	///
	/// The suffix also goes to the stack's checks, which report one that is
	/// not the stack's `tld`. Over a client the host routes by another chain's
	/// genesis hash, that chain's suffix is returned and does not go to the
	/// checks.
	///
	/// Fails when the read fails or the chain holds no suffix of one to
	/// sixteen bytes. A failed read changes nothing the checks report: a
	/// suffix reported before stays reported.
	pub async fn people_network_suffix(
		&self,
		people: &statement_allowance::ChainClient,
	) -> Result<Vec<u8>, statement_allowance::StatementAllowanceError> {
		let suffix = statement_allowance::slot::read_network_suffix(people.rpc()).await?;
		if people.configured_genesis_hash() == self.stack.chains().people &&
			let Some(checks) = crate::stack::checks(&self.stack)
		{
			checks.people_suffix_answered(&suffix);
		}
		Ok(suffix)
	}

	/// The worker manager shared by host claims and core operations.
	pub fn workers(&self) -> &Arc<WorkerManager> {
		&self.workers
	}

	/// The stack the host runs.
	pub fn stack(&self) -> &Stack {
		&self.stack
	}

	/// Whether `product_id` gets every `RemotePermission` without a prompt:
	/// a privileged product under an id the stack serves, or a funding
	/// provider the host lists, for as long as it lists it. Stored decisions
	/// don't change this.
	///
	/// Only remote permissions follow this. Everything else the host trusts a
	/// product with, such as consent and the `Context` manifest scope, follows
	/// [`Stack::trusts`].
	pub fn has_trusted_remote_permissions(&self, product_id: &ProductId) -> bool {
		self.stack.trusts(product_id) || self.funding_providers.lists(product_id)
	}

	/// The Asset Hub dotNS reads run against.
	///
	/// Fixed by construction, so the chain a grant is adjudicated against
	/// cannot move under a running product.
	pub fn asset_hub_chain_genesis_hash(&self) -> [u8; 32] {
		self.stack.chains().asset_hub
	}

	/// The People chain native Chat and the identity backend run against.
	pub fn people_chain_genesis_hash(&self) -> [u8; 32] {
		self.stack.chains().people
	}

	pub(crate) fn install_identity_backend_host(
		&self,
		host: Arc<dyn crate::platform::IdentityBackendHost>,
	) -> bool {
		self.identity_backend.set(host).is_ok()
	}

	pub(crate) fn identity_backend_host(
		&self,
	) -> Option<Arc<dyn crate::platform::IdentityBackendHost>> {
		self.identity_backend.get().cloned()
	}

	/// Install the profile presenter once for this host.
	pub(crate) fn install_profile_platform(
		&self,
		platform: Arc<dyn crate::platform::ProfilePlatform>,
	) -> bool {
		self.profile_platform.set(platform).is_ok()
	}

	pub(crate) fn profile_platform(&self) -> Option<Arc<dyn crate::platform::ProfilePlatform>> {
		self.profile_platform.get().cloned()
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

	/// The host's top-up engine, when one is installed.
	pub fn top_up_platform(&self) -> Option<Arc<dyn TopUpPlatform>> {
		self.top_up_platform.get().cloned()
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

	/// Invalidate handle resolutions; host label layers refresh their live directory view.
	pub fn invalidate_contacts(&self) {
		self.contact_handle_cache.clear();
	}

	/// Forget handles, labels and avatars belonging to the preceding wallet session.
	pub fn contacts_session_changed(&self) {
		self.invalidate_contacts();
		self.contact_labels
			.session_changed(self.contact_handle_cache.generation(), &self.spawner);
		self.contact_avatars
			.session_changed(self.contact_handle_cache.generation(), &self.spawner);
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

	/// Install the host's face store once, returning whether this call installed it.
	pub fn install_pocket_face_store(&self, store: Arc<dyn crate::PocketFaceStore>) -> bool {
		self.pocket_faces.set(store).is_ok()
	}

	/// The optional store shared by this host's Pocket renders.
	pub fn pocket_face_store(&self) -> Option<&dyn crate::PocketFaceStore> {
		self.pocket_faces.get().map(Arc::as_ref)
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

	/// Install the PGAS claims of the durable engine. Set-once, like the
	/// engine they register with. Returns whether this call installed them.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_pgas_claims(&self, claims: PgasClaims) -> bool {
		self.pgas_claims.set(claims).is_ok()
	}

	/// The PGAS claims of the durable engine, once it is installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn pgas_claims(&self) -> Option<PgasClaims> {
		self.pgas_claims.get().cloned()
	}

	/// Install products' durable transactions. Set-once, like the engine they
	/// register with. Returns whether this call installed them.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn install_product_transactions(&self, transactions: ProductTransactions) -> bool {
		self.product_transactions.set(transactions).is_ok()
	}

	/// Products' durable transactions, once the durable engine is installed.
	/// Only a signing host installs them.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn product_transactions(&self) -> Option<&ProductTransactions> {
		self.product_transactions.get()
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

	/// Install the core's Remote Config values.
	///
	/// Set-once, so every reader follows the table the host fills. Returns
	/// whether this call installed them.
	pub fn install_remote_config(&self, remote_config: Arc<CoreRemoteConfigTable>) -> bool {
		self.remote_config.set(remote_config).is_ok()
	}

	/// What `key` reads, as [`CoreRemoteConfigTable::value`] answers.
	///
	/// Its [`CoreRemoteConfig::default_value`] until
	/// [`Self::install_remote_config`] has run.
	pub fn remote_config_value(&self, key: CoreRemoteConfig) -> CoreRemoteConfigValue {
		match self.remote_config.get() {
			Some(table) => table.value(key),
			None => key.default_value(),
		}
	}

	/// Whether the host draws materials at all.
	pub fn materials_enabled(&self) -> bool {
		self.remote_config_value(CoreRemoteConfig::MaterialsEnabled) ==
			CoreRemoteConfigValue::Bool(true)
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
	pub fn install_installation_provider(&self, provider: Arc<dyn InstallationProvider>) -> bool {
		self.installation_provider.set(provider).is_ok()
	}

	/// The provider of the installation id, once installed.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn installation_provider(&self) -> Option<Arc<dyn InstallationProvider>> {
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

	/// Runs `move_values`, which moves `product_id`'s unscoped product storage
	/// values into `scope`, until it succeeds once for every connection of the
	/// product.
	pub async fn move_unscoped_storage_once<F>(
		&self,
		product_id: &ProductId,
		scope: ProductStorageScope,
		move_values: impl FnOnce() -> F,
	) -> Result<(), latest::HostLocalStorageWriteError>
	where
		F: Future<Output = Result<(), latest::HostLocalStorageWriteError>>,
	{
		let moved = self
			.unscoped_storage_moves
			.lock()
			.expect("unscoped storage moves mutex poisoned")
			.entry(UnscopedStorageMove { product_id: product_id.clone(), scope })
			.or_default()
			.clone();
		moved.get_or_try_init(move_values).await.map(|_| ())
	}

	/// The scope the unscoped product storage values belong to, fixed to
	/// `current` the first time the core asks. `None` when the slot holds an
	/// owner this core cannot read, such as one a later release recorded, so
	/// those values stay where they are.
	///
	/// Read from [`CoreStorageKey::UnscopedProductStorageOwner`] on each call
	/// rather than kept in memory, so a host that keeps core storage apart
	/// per user answers from the store it has selected.
	pub async fn unscoped_storage_owner(
		&self,
		current: ProductStorageScope,
	) -> Result<Option<ProductStorageScope>, latest::HostLocalStorageWriteError> {
		use parity_scale_codec::{DecodeAll, Encode};

		let core_storage_failed =
			|reason: String| latest::HostLocalStorageWriteError::Unknown { reason };
		let _deciding = self.unscoped_storage_owner.lock().await;
		let key = CoreStorageKey::UnscopedProductStorageOwner;
		let stored = self
			.platform
			.read_core_storage(key.clone())
			.await
			.map_err(|error| core_storage_failed(error.reason))?;
		if let Some(stored) = stored {
			let owner = ProductStorageScope::decode_all(&mut stored.as_slice());
			if let Err(error) = &owner {
				tracing::warn!(%error, "unscoped product storage has an unreadable owner");
			}
			return Ok(owner.ok());
		}
		self.platform
			.write_core_storage(key, current.encode())
			.await
			.map_err(|error| core_storage_failed(error.reason))?;
		Ok(Some(current))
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

	/// Keep a statement `product` submitted, so its own subscriptions show it
	/// before the Statement Store does.
	pub fn cache_statement(&self, product: &ProductId, statement: latest::SignedStatement) {
		self.statement_cache.lock().expect("statement cache mutex poisoned").insert(
			product.clone(),
			statement,
			current_unix_secs(),
		);
	}

	/// The unexpired statements `product` submitted that match a Statement
	/// Store topic filter. Statements another product submitted are left out.
	pub fn cached_statements(
		&self,
		product: &ProductId,
		kind: crate::host_logic::statement_store::TopicFilterKind,
		topics: &[[u8; 32]],
	) -> Vec<latest::SignedStatement> {
		self.statement_cache.lock().expect("statement cache mutex poisoned").matching(
			product,
			kind,
			topics,
			current_unix_secs(),
		)
	}

	/// Drop kept statements once a remote subscription reports them, whichever
	/// product submitted them: the Statement Store serves them from then on.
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

/// One product's unscoped product storage values, moving into one scope.
#[derive(PartialEq, Eq, Hash)]
struct UnscopedStorageMove {
	product_id: ProductId,
	scope: ProductStorageScope,
}

/// A statement and the product that submitted it.
struct SubmittedStatement {
	product: ProductId,
	statement: latest::SignedStatement,
}

/// Entry-bounded, insertion-ordered statements products submitted, each shown
/// to its own product's subscriptions until the Statement Store reports it or
/// it expires.
///
/// A kept statement is not proof a store holds it: one the submit response
/// reported as `Broadcast` is kept like one it reported as `Stored`, so the
/// product sees what it submitted either way and no other product does.
#[derive(Default)]
struct StatementCache {
	entries: VecDeque<SubmittedStatement>,
}

impl StatementCache {
	/// Keeps `statement` for `product`. One already past its expiry is not
	/// kept, so it never pushes a live entry out of the bound.
	fn insert(&mut self, product: ProductId, statement: latest::SignedStatement, now: u64) {
		self.drop_expired(now);
		if statement.expiry.is_some_and(|expiry| statement_expiry_elapsed(expiry, now)) {
			return;
		}
		self.entries
			.retain(|entry| entry.product != product || entry.statement != statement);
		self.entries.push_back(SubmittedStatement { product, statement });
		while self.entries.len() > STATEMENT_CACHE_MAX_ENTRIES {
			self.entries.pop_front();
		}
	}

	fn matching(
		&mut self,
		product: &ProductId,
		kind: crate::host_logic::statement_store::TopicFilterKind,
		topics: &[[u8; 32]],
		now: u64,
	) -> Vec<latest::SignedStatement> {
		self.drop_expired(now);
		self.entries
			.iter()
			.filter(|entry| &entry.product == product)
			.map(|entry| &entry.statement)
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
			.retain(|cached| !statements.iter().any(|visible| visible == &cached.statement));
	}

	/// Drops the statements whose expiry passed. One without an expiry stays.
	fn drop_expired(&mut self, now: u64) {
		self.entries.retain(|entry| {
			!entry
				.statement
				.expiry
				.is_some_and(|expiry| statement_expiry_elapsed(expiry, now))
		});
	}
}

/// The open scan. Frees the slot when dropped.
pub struct ScanClaim<'a>(&'a AtomicBool);

impl Drop for ScanClaim<'_> {
	fn drop(&mut self) {
		self.0.store(false, Ordering::Release);
	}
}

#[cfg(test)]
mod tests;
