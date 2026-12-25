//! [`Holdings`]: what the purse of an offload can give, now and later.

use super::plan::PlannedOffload;
use crate::coinage::{
	Asset, HeldBackSpend,
	classification::{
		Arriving, Class, EntryLocal, HeldBack, Selectability, classify, find_ready_time,
	},
	ledger::AssetRecord,
};

/// What the purse of an offload holds, sorted by how the offload can use it. All
/// values are in cents.
#[derive(Default)]
pub struct Holdings {
	/// The entries that can be unloaded now.
	pub usable_entries: u64,
	/// The entries whose waiting time ends at a known time.
	pub ripening_entries: u64,
	/// The earliest of these times, in Unix seconds.
	pub first_ripe_at: Option<u64>,
	/// The entries that nobody can use yet, for example because no block shows them.
	pub arriving_entries: u64,
	/// Every entry that one of the three values above counts.
	pub counted_entries: Vec<AssetRecord>,
	/// The coins that can be recycled now.
	pub recyclable_coins: Vec<AssetRecord>,
	/// The coins that no block shows yet or that are locked.
	pub arriving_coins: u64,
}

/// How an offload can use an asset.
enum Use {
	UsableEntry,
	RipeningEntry { ready_at: u64 },
	ArrivingEntry,
	RecyclableCoin,
	ArrivingCoin,
}

impl Holdings {
	/// The value of the entries that are there or will be.
	pub fn entries(&self) -> u64 {
		self.usable_entries + self.ripening_entries + self.arriving_entries
	}

	fn add(&mut self, record: &AssetRecord, found: Use) {
		let value = record.exponent.value();
		if record.asset.is_entry() {
			self.counted_entries.push(*record);
		}
		match found {
			Use::UsableEntry => self.usable_entries += value,
			Use::RipeningEntry { ready_at } => {
				self.ripening_entries += value;
				let first = self.first_ripe_at.map_or(ready_at, |first| first.min(ready_at));
				self.first_ripe_at = Some(first);
			},
			Use::ArrivingEntry => self.arriving_entries += value,
			Use::RecyclableCoin => self.recyclable_coins.push(*record),
			Use::ArrivingCoin => self.arriving_coins += value,
		}
	}
}

impl PlannedOffload<'_> {
	/// What the purse of the offload holds.
	pub fn holdings(&self) -> Holdings {
		let mut holdings = Holdings::default();
		for record in self.view.assets(self.offload.from) {
			let found = match record.asset {
				Asset::Entry { .. } => self.entry_use(&record.asset),
				Asset::Coin { .. } => self.coin_use(&record.asset),
				Asset::PeerCoin(_) => None,
			};
			if let Some(found) = found {
				holdings.add(record, found);
			}
		}
		holdings
	}

	/// How the offload can use `entry`; none for an entry that never counts for it.
	fn entry_use(&self, entry: &Asset) -> Option<Use> {
		let state = classify(entry, self.view, self.now, self.params);
		if self.is_held_by_another(&state.class) {
			return Some(Use::ArrivingEntry);
		}
		match state.selectability {
			Selectability::Now => Some(Use::UsableEntry),
			Selectability::HeldBack(_) if self.takes_held_back() => Some(Use::UsableEntry),
			Selectability::HeldBack(HeldBack::Dwell) => Some(self.dwelling_entry_use(entry)),
			Selectability::HeldBack(HeldBack::RingBelowThreshold)
				if self.is_unloaded_count_unknown(entry) =>
			{
				Some(Use::ArrivingEntry)
			},
			Selectability::Arriving(_) => Some(Use::ArrivingEntry),
			Selectability::HeldBack(_) | Selectability::Never => None,
		}
	}

	/// Whether nobody knows how many members of the entry's ring are unloaded. No rule
	/// can tell then when the entry is ready. The offload waits for it, because the value
	/// is there, and to count it as missing would end the offload.
	fn is_unloaded_count_unknown(&self, entry: &Asset) -> bool {
		self.view.entry_in_ring(entry).is_some_and(|entry| entry.unloaded.is_none())
	}

	/// Whether another operation holds the entry with this class. The entry may come
	/// back when that operation fails.
	fn is_held_by_another(&self, class: &Class) -> bool {
		matches!(class, Class::Entry { local: EntryLocal::InUse(holder), .. } if holder != self.key)
	}

	/// How the offload can use an entry that has to wait for a readiness rule.
	fn dwelling_entry_use(&self, entry: &Asset) -> Use {
		let ready_at = find_ready_time(entry, self.view, self.now, self.params);
		ready_at.map_or(Use::ArrivingEntry, |ready_at| Use::RipeningEntry { ready_at })
	}

	/// How the offload can use `coin`. It takes a coin that is due for recycling or
	/// past the age limit too, as both shipped wallets do, because it recycles the
	/// coin anyway. Every other kind of payment leaves such a coin alone.
	fn coin_use(&self, coin: &Asset) -> Option<Use> {
		match classify(coin, self.view, self.now, self.params).selectability {
			Selectability::Now |
			Selectability::HeldBack(_) |
			Selectability::Arriving(Arriving::AgeCutoff) => Some(Use::RecyclableCoin),
			Selectability::Arriving(_) => Some(Use::ArrivingCoin),
			Selectability::Never => None,
		}
	}

	/// Whether the offload may unload entries that are still gaining privacy (A4).
	pub fn takes_held_back(&self) -> bool {
		match self.view.policy().held_back_spend(self.offload.initiator) {
			HeldBackSpend::Always => true,
			HeldBackSpend::AfterConfirmation => self.offload.confirmed,
			HeldBackSpend::Never => false,
		}
	}
}
