//! [`IndexKeys`]: the keys that a scan reads at one index of a purse.

use core::ops::Range;

use itertools::izip;
use subxt::utils::AccountId32;

use crate::{
	coinage::{Asset, PurseId, assembly::AssetKeys},
	gap_scan::KeyRange,
	installation::InstallationId,
};

/// The coin and the entry at one index of a purse, with the keys that the chain knows them by.
/// Both are read together, so one position covers both.
pub struct IndexKeys {
	/// The coin.
	pub coin: Asset,
	/// The coin's account.
	pub account: AccountId32,
	/// The entry.
	pub entry: Asset,
	/// The entry's member key.
	pub member: [u8; 32],
}

impl KeyRange for AssetKeys {
	type PurseId = PurseId;
	type Key = IndexKeys;

	fn derive_range(
		&self,
		purse: &PurseId,
		installation: InstallationId,
		indices: Range<u32>,
	) -> anyhow::Result<Vec<IndexKeys>> {
		let purse = *purse;
		let accounts = self.derive_coin_accounts(purse, installation, indices.clone())?;
		let members = self.derive_members(purse, installation, indices.clone())?;
		let keys = izip!(indices, accounts, members).map(|(index, account, member)| IndexKeys {
			coin: Asset::Coin { purse, installation, index },
			account,
			entry: Asset::Entry { purse, installation, index },
			member,
		});
		Ok(keys.collect())
	}
}
