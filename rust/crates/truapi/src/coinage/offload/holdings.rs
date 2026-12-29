//! [`Holdings`]: what the purse of an offload can give, now and later.

use super::OffloadPlanner;
use crate::coinage::{
	Asset, HeldBackSpend,
	classification::{
		Arriving, AssetClass, ClassifiedAsset, EntryClass, HeldBack, Selectability, classify_purse,
		find_ready_time,
	},
	ledger::AssetRecord,
};

/// What the purse of an offload holds, by how the offload can use it. An asset that it can
/// never use is in none of the lists.
#[derive(Default)]
pub struct Holdings {
	/// The entries that can be unloaded now.
	pub usable_entries: Vec<AssetRecord>,
	/// The entries that become usable at a known time, in Unix seconds, each with that time.
	waiting_entries: Vec<(AssetRecord, u64)>,
	/// The entries that become usable at a time that nobody knows, for example because no
	/// block shows them yet.
	pub arriving_entries: Vec<AssetRecord>,
	/// The coins that can be recycled now.
	pub recyclable_coins: Vec<AssetRecord>,
	/// The coins that no block shows yet, or that are locked.
	pub arriving_coins: Vec<AssetRecord>,
}

/// How an offload can use an entry.
enum EntryUse {
	Now,
	At(u64),
	Later,
	Never,
}

impl Holdings {
	/// Every entry that is there or will be, the usable ones first.
	pub fn all_entries(&self) -> Vec<AssetRecord> {
		let waiting = self.waiting_entries.iter().map(|(entry, _)| *entry).collect();
		[self.usable_entries.clone(), waiting, self.arriving_entries.clone()].concat()
	}

	/// When the first of the entries that wait for a known time is usable, in Unix seconds.
	pub fn first_ready_at(&self) -> Option<u64> {
		self.waiting_entries.iter().map(|(_, ready_at)| *ready_at).min()
	}

	fn add_entry(&mut self, entry: AssetRecord, usable: EntryUse) {
		match usable {
			EntryUse::Now => self.usable_entries.push(entry),
			EntryUse::At(ready_at) => self.waiting_entries.push((entry, ready_at)),
			EntryUse::Later => self.arriving_entries.push(entry),
			EntryUse::Never => {},
		}
	}

	/// An offload takes a coin that is due for recycling or past the age limit too, as both
	/// apps do, because it recycles the coin anyway. Every other payment leaves such a coin
	/// alone.
	fn add_coin(&mut self, coin: AssetRecord, selectability: Selectability) {
		match selectability {
			Selectability::Now |
			Selectability::HeldBack(_) |
			Selectability::Arriving(Arriving::AgeCutoff) => self.recyclable_coins.push(coin),
			Selectability::Arriving(_) => self.arriving_coins.push(coin),
			Selectability::Never => {},
		}
	}
}

impl OffloadPlanner<'_> {
	/// What the purse of the offload holds.
	pub fn holdings(&self) -> Holdings {
		let mut holdings = Holdings::default();
		for asset in classify_purse(self.facts, self.offload.from) {
			match asset.class() {
				AssetClass::Entry(_) => {
					holdings.add_entry(*asset.record(), self.find_entry_use(&asset));
				},
				AssetClass::Coin(_) => holdings.add_coin(*asset.record(), asset.selectability()),
			}
		}
		holdings
	}

	fn find_entry_use(&self, entry: &ClassifiedAsset) -> EntryUse {
		if self.is_held_by_another(entry) {
			return EntryUse::Later;
		}
		let asset = &entry.record().asset;
		match entry.selectability() {
			Selectability::Now => EntryUse::Now,
			Selectability::HeldBack(_) if self.takes_held_back() => EntryUse::Now,
			Selectability::HeldBack(HeldBack::MinimumWait) => {
				find_ready_time(asset, self.facts).map_or(EntryUse::Later, EntryUse::At)
			},
			Selectability::HeldBack(HeldBack::RingBelowThreshold)
				if self.is_unloaded_count_unknown(asset) =>
			{
				EntryUse::Later
			},
			Selectability::Arriving(_) => EntryUse::Later,
			Selectability::HeldBack(_) | Selectability::Never => EntryUse::Never,
		}
	}

	/// Whether another operation holds `entry`. It may come back when that one fails.
	fn is_held_by_another(&self, entry: &ClassifiedAsset) -> bool {
		let class = entry.class();
		matches!(class, AssetClass::Entry(EntryClass::InUse(holder)) if holder != self.key)
	}

	/// Whether nobody knows how many members of the entry's ring are unloaded. No rule can
	/// tell then when the entry is ready. The offload waits for it, because the value is
	/// there. If it counted as missing, the offload would end.
	fn is_unloaded_count_unknown(&self, entry: &Asset) -> bool {
		self.facts
			.view
			.entry_in_ring(entry)
			.is_some_and(|entry| entry.unloaded.is_none())
	}

	/// Whether the offload may unload entries that are still gaining privacy.
	pub fn takes_held_back(&self) -> bool {
		match self.facts.view.policy().held_back_spend(self.offload.initiator) {
			HeldBackSpend::Always => true,
			HeldBackSpend::AfterConfirmation => self.offload.held_back_confirmed,
			HeldBackSpend::Never => false,
		}
	}
}
