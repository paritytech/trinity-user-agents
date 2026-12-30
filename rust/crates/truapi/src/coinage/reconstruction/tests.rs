use core::sync::atomic::Ordering;

use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Asset, Exponent, PrivacyPolicy,
		chain::{AliasState, ChainCoin, RecyclerRing},
		ledger::{
			BlockReads, PurseOrigin, PurseRecord, PurseState, begin_delete, close_purse,
			create_purse, record_observations,
		},
		testing::{
			FakeChain, FixedSeed, INSTALLATION, NOW, TestWallet, chain_params, chain_reader,
			stack_run,
		},
	},
	installation_registry::{DataStoreKeys, testing::registered_installations_at},
	runtime::membership::{MemberInclusion, RingState},
};

mod purses;
mod scans;

/// An installation the seed ran as before the reinstall.
const EARLIER: InstallationId = InstallationId([4; 32]);

/// Another installation of the seed.
const OTHER: InstallationId = InstallationId([6; 32]);

/// Four keys are read at a time, and four empty ones in a row end a first scan. The deep search
/// reads eight more. Two empty purses in a row end the search for unknown ones.
const SHALLOW: ScanConfig = {
	let (two, batch_size) = (NonZeroU32::new(2).unwrap(), NonZeroU32::new(4).unwrap());
	ScanConfig {
		first_scan: IndexScan::UntilGap(GapScanConfig { gap_size: 3, batch_size }),
		deep_search: IndexScan::PastFinishedScans { batches: two, batch_size },
		purse_gap: two,
	}
};

/// A wallet after a reinstall, and what its recovery reads.
struct Bench {
	wallet: TestWallet,
	chain: Arc<FakeChain>,
	reconstructor: Reconstructor,
	/// The registry is read with these only while they live.
	keys: Option<Arc<dyn DataStoreKeys>>,
}

impl Bench {
	/// A new wallet whose registry lists `listed`.
	fn listing(listed: &[InstallationId]) -> Self {
		Self::with_registry(registered_installations_at(NOW, listed))
	}

	fn with_registry(
		(keys, registered): (Arc<dyn DataStoreKeys>, RegisteredInstallations),
	) -> Self {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		let chain: Arc<FakeChain> = Arc::default();
		let reconstructor = Reconstructor::new(ReconstructionDeps {
			store: wallet.db.clone(),
			seed: Arc::new(FixedSeed),
			clock: Arc::new(|| NOW),
			chain: chain_reader(&chain),
			stack_run: stack_run(),
			registered: Some(Arc::new(registered)),
			scan_config: SHALLOW,
		});
		Self { wallet, chain, reconstructor, keys: Some(keys) }
	}

	/// Puts a coin of the layer's instance on chain.
	fn put_coin(&self, coin: Asset) {
		self.chain.best_state.coins.lock().insert(self.account(coin), usable_coin());
	}

	/// Puts the key of `entry`, loaded under `exponent`, on chain.
	fn put_entry(&self, entry: Asset, exponent: i8, inclusion: MemberInclusion) {
		let member = self.asset_keys().member(&entry).unwrap();
		self.chain.best_state.members.lock().insert(member, (exponent, inclusion));
	}

	fn asset_keys(&self) -> AssetKeys {
		block_on(AssetKeys::load(&FixedSeed)).unwrap()
	}

	fn account(&self, coin: Asset) -> [u8; 32] {
		self.asset_keys().coin_account(&coin).unwrap()
	}

	/// Makes every read of coins fail that asks for `coin`, and no other.
	fn fail_read_of(&self, coin: Asset) {
		*self.chain.failing_account.lock() = Some(self.account(coin));
	}

	/// What the core does at a start: it reads the registry and runs the first scans.
	fn start(&self) -> Result<(), ReconstructError> {
		block_on(self.reconstructor.add_registered_installations())?;
		block_on(self.reconstructor.run_first_scans(&chain_params()))
	}

	fn search_deeper(&self) -> Result<(), ReconstructError> {
		block_on(self.reconstructor.run_deep_search(&chain_params()))
	}

	/// The assets that `purse` holds.
	fn assets(&self, purse: PurseId) -> Vec<Asset> {
		self.wallet.view().assets(purse).map(|record| record.asset).collect()
	}

	fn create_purse(&self, name: &'static str) -> PurseId {
		let created = self
			.wallet
			.db
			.write(move |tx| create_purse(tx, name.into(), b"product".to_vec(), 0));
		block_on(created).unwrap()
	}
}

/// A coin of the layer's instance as the chain shows it.
fn usable_coin() -> ChainCoin {
	ChainCoin { instance: 0, value: 5, age: 1, locked_until: None }
}

/// The coin at `index` of `purse` under [`EARLIER`].
fn earlier_coin(purse: PurseId, index: u32) -> Asset {
	Asset::Coin { purse, installation: EARLIER, index }
}

fn earlier_entry(index: u32) -> Asset {
	Asset::Entry { purse: PurseId::MAIN, installation: EARLIER, index }
}
