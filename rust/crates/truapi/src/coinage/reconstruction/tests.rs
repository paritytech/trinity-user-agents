use core::sync::atomic::Ordering;

use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Asset, PrivacyPolicy,
		chain::{AliasState, ChainCoin},
		ledger::{
			PurseRecord, PurseState, begin_delete, close_purse, create_purse,
			initialize_on_first_start, purse_backup,
		},
		testing::{
			FakeChain, FixedSeed, INSTALLATION, NOW, TestWallet, chain_params, stack_run,
			started_store,
		},
	},
	installation::load_or_create_installation,
	installation_registry::{DataStoreKeys, testing::registered_installations},
	runtime::membership::{GENESIS, MemberInclusion, RingState},
	store::open_memory_core_db,
};

mod purses;
mod scans;

/// An installation the seed ran as before the reinstall.
const EARLIER: InstallationId = InstallationId([4; 32]);

/// Another earlier installation.
const OTHER: InstallationId = InstallationId([6; 32]);

/// Four indices are read at a time, and four empty ones in a row end a default scan. A
/// deep scan reads eight more. Two empty purses in a row end the walk.
const SHALLOW: ScanConfig = {
	let four = NonZeroU32::new(4).unwrap();
	let two = NonZeroU32::new(2).unwrap();
	ScanConfig {
		recovery: IndexScan::UntilGap(GapScanConfig { gap_size: 3, batch_size: four }),
		deep: IndexScan::Batches { count: two, batch_size: four },
		purse_gap: two,
	}
};

const DEEP_WALK: ReconstructionScope =
	ReconstructionScope { purses: Purses::Walk, depth: ScanDepth::Deep };

/// A wallet after a reinstall, and what its reconstructions read.
struct Bench {
	wallet: TestWallet,
	chain: Arc<FakeChain>,
	deps: ReconstructionDeps,
	/// The registry reads with these only while they live.
	keys: Option<Arc<dyn DataStoreKeys>>,
}

impl Bench {
	/// A fresh wallet whose registry lists `listed`.
	fn listing(listed: &[InstallationId]) -> Self {
		Self::over(TestWallet::new(PrivacyPolicy::fastest()), listed)
	}

	fn over(wallet: TestWallet, listed: &[InstallationId]) -> Self {
		let chain: Arc<FakeChain> = Arc::default();
		let (keys, registered) = registered_installations(listed);
		let deps = ReconstructionDeps {
			store: wallet.db.clone(),
			seed: Arc::new(FixedSeed),
			chain: chain.clone(),
			members: chain.clone(),
			people_genesis: GENESIS,
			stack_run: stack_run(),
			registered: Some(Arc::new(registered)),
			scan_config: SHALLOW,
		};
		Self { wallet, chain, deps, keys: Some(keys) }
	}

	/// Puts a coin of the layer's instance on chain.
	fn put_coin(&self, coin: Asset) {
		self.put_coin_of_instance(coin, 0);
	}

	fn put_coin_of_instance(&self, coin: Asset, instance: u32) {
		let on_chain = ChainCoin { instance, value: 5, age: 1, locked_until: None };
		self.chain.best_state.coins.lock().insert(self.account(coin), on_chain);
	}

	/// Puts the key of `entry`, loaded under `exponent`, on chain.
	fn put_entry(&self, entry: Asset, exponent: i8, inclusion: MemberInclusion) {
		let member = asset_keys(&self.deps).member(&entry).unwrap();
		self.chain.best_state.members.lock().insert(member, (exponent, inclusion));
	}

	fn account(&self, coin: Asset) -> [u8; 32] {
		asset_keys(&self.deps).coin_account(&coin).unwrap()
	}

	/// Makes every read of coins fail that asks for `coin`, and no other.
	fn fail_read_of(&self, coin: Asset) {
		*self.chain.failing_account.lock() = Some(self.account(coin));
	}

	/// Observes nothing but the heads, at the time `now`.
	fn observe_heads(&self, best: u32, finalized: u32, now: u64) {
		let at = ledger::BlockRef { number: best, hash: [1; 32] };
		let reads = ledger::BlockReads { at, finalized, run: stack_run(), reads: Vec::new() };
		let store = &self.wallet.db;
		let observed = store.write(move |tx| ledger::record_observations(tx, &reads, now, 255));
		block_on(observed).unwrap();
	}

	fn reconstruct(&self, scope: &ReconstructionScope) -> Result<(), ReconstructError> {
		block_on(reconstruct(&self.deps, scope, &chain_params(), NOW))
	}

	/// The assets that `purse` holds.
	fn assets(&self, purse: PurseId) -> Vec<Asset> {
		self.wallet.view().assets(purse).map(|record| record.asset).collect()
	}

	fn is_first_scan_done(&self, installation: InstallationId) -> bool {
		let view = self.wallet.view();
		let mut installations = view.installations().iter();
		installations.any(|(id, progress)| *id == installation && progress.first_scan_done)
	}
}

fn asset_keys(deps: &ReconstructionDeps) -> AssetKeys {
	block_on(load_keys(deps)).unwrap()
}

/// The coin at `index` of `purse` under [`EARLIER`].
fn earlier_coin(purse: PurseId, index: u32) -> Asset {
	Asset::Coin { purse, installation: EARLIER, index }
}

fn earlier_entry(index: u32) -> Asset {
	Asset::Entry { purse: PurseId::MAIN, installation: EARLIER, index }
}
