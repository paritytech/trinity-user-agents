//! The keys a scan reads: at each index of a purse, one of a coin and one of an entry.

use core::ops::Range;

use crate::{
	coinage::{
		Asset, PurseId,
		assembly::{AssemblyError, AssetKeys},
	},
	gap_scan::KeyRange,
	installation::InstallationId,
};

/// The coin and the entry at one index of a purse under one installation, with the keys
/// the chain knows them by. Both are read together, so one position covers both.
pub struct IndexKeys {
	/// The coin.
	pub coin: Asset,
	/// The coin's account.
	pub account: [u8; 32],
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
		let accounts = self.coin_accounts(purse, installation, indices.clone())?;
		let keys = |(index, account)| {
			let coin = Asset::Coin { purse, installation, index };
			let entry = Asset::Entry { purse, installation, index };
			Ok(IndexKeys { coin, account, entry, member: self.member(&entry)? })
		};
		Ok(indices.zip(accounts).map(keys).collect::<Result<_, AssemblyError>>()?)
	}
}
