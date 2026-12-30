//! [`Snapshot`]: the whole ledger, read in one state.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Connection;

use super::{
	assets::{Asset, AssetRecord, all_assets},
	chain_reads::{CoinOnChain, CoinRead, EntryOnChain, EntryRead},
	disclosure_marks::{Disclosure, all_disclosures},
	installations::{KnownInstallation, known_installations},
	observations::{
		EntryObservation, FinalizedBlock, Observation, all_coin_observations,
		all_entry_observations, highest_finalized_block,
	},
	purses::{PurseOrigin, PurseRecord, PurseState, all_purses},
	stored_policy::read_policy,
};
use crate::{
	coinage::{
		PrivacyPolicy, PurseId,
		operation::{self, OpKey, OpKind, OperationRecord},
		registration::{self, Registrations},
	},
	installation::{InstallationId, stored_installation_id},
	platform::StackRun,
	store::DbError,
};

/// One committed state of the ledger, read in one read transaction. Every
/// read here comes from that state, so no two reads fall on both sides of a
/// commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
	purses: BTreeMap<PurseId, PurseRecord>,
	assets: BTreeMap<Asset, AssetRecord>,
	coin_observations: HashMap<Asset, Observation<CoinRead>>,
	entry_observations: HashMap<Asset, EntryObservation>,
	highest_finalized: Option<FinalizedBlock>,
	disclosures: HashMap<Asset, Disclosure>,
	policy: PrivacyPolicy,
	known_installations: Vec<KnownInstallation>,
	current_installation: Option<InstallationId>,
	operations: BTreeMap<OpKey, OperationRecord>,
	registrations: Registrations,
}

impl Snapshot {
	/// A purse's metadata and state.
	pub fn purse(&self, id: PurseId) -> Option<&PurseRecord> {
		self.purses.get(&id)
	}

	/// Every purse ever created, closed ones included.
	pub fn purses(&self) -> impl Iterator<Item = &PurseRecord> {
		self.purses.values()
	}

	/// The purse itself while it is open; otherwise the open purse its
	/// deletion drains into, followed to the end.
	pub fn resolve_purse(&self, id: PurseId) -> PurseId {
		let mut current = id;
		for _ in 0..=self.purses.len() {
			match self.purses.get(&current).map(|purse| purse.state) {
				Some(PurseState::Deleting { drain_into }) => current = drain_into,
				Some(PurseState::Closed { drained_into }) => current = drained_into,
				Some(PurseState::Open) | None => return current,
			}
		}
		current
	}

	/// One asset's identity and exponent; none while its exponent is not known.
	pub fn asset(&self, asset: &Asset) -> Option<&AssetRecord> {
		self.assets.get(asset)
	}

	/// The assets a purse holds, under the current installation and under the others.
	pub fn assets(&self, purse: PurseId) -> impl Iterator<Item = &AssetRecord> {
		self.assets
			.values()
			.filter(move |record| self.holding_purse(&record.asset) == Some(purse))
	}

	/// The purse that holds `asset`. It is the one that the asset is derived for, except for
	/// some assets of another installation. None for a peer's coin.
	fn holding_purse(&self, asset: &Asset) -> Option<PurseId> {
		let purse = asset.purse()?;
		let is_current = asset.installation() == self.current_installation;
		Some(if is_current { purse } else { self.resolve_recovered_purse(purse) })
	}

	/// The purse that holds what another installation left in its purse `id`.
	///
	/// Two installations can give the same id to purses of different products. If this
	/// installation has created the purse `id`, the main purse holds what was found, so that the
	/// wrong product does not see it. The value of a closed purse is in the purse that it was
	/// drained into.
	fn resolve_recovered_purse(&self, id: PurseId) -> PurseId {
		use PurseOrigin::*;
		let Some(purse) = self.purses.get(&id) else { return PurseId::MAIN };
		match (purse.origin, purse.state) {
			(Created, _) => PurseId::MAIN,
			(Inherent | Recovered, PurseState::Open | PurseState::Deleting { .. }) => id,
			(Inherent | Recovered, PurseState::Closed { .. }) => self.resolve_purse(id),
		}
	}

	/// Every coin and entry the layer knows whose exponent is known.
	pub fn all_assets(&self) -> impl Iterator<Item = &AssetRecord> {
		self.assets.values()
	}

	/// What the chain last showed for `coin`, which can be a peer's; none before
	/// the first read that returned.
	pub fn coin_observation(&self, coin: &Asset) -> Option<&Observation<CoinRead>> {
		self.coin_observations.get(coin)
	}

	/// What the chain last showed for `entry`; none before the first read that
	/// returned.
	pub fn entry_observation(&self, entry: &Asset) -> Option<&EntryObservation> {
		self.entry_observations.get(entry)
	}

	/// The coin that the last read shows for `coin`.
	pub fn coin_on_chain(&self, coin: &Asset) -> Option<&CoinOnChain> {
		self.coin_observation(coin)?.value.coin_on_chain()
	}

	/// The entry `entry` in its ring, as the last read shows it, unloaded or not.
	pub fn entry_in_ring(&self, entry: &Asset) -> Option<&EntryOnChain> {
		self.entry_observation(entry)?.observation.value.entry_in_ring()
	}

	/// Whether the last read marks `entry` as unloaded.
	pub fn shows_unloaded_entry(&self, entry: &Asset) -> bool {
		self.entry_observation(entry)
			.is_some_and(|entry| matches!(entry.observation.value, EntryRead::Unloaded(_)))
	}

	/// Whether a node whose best block has the number `best` is behind in `run`: a higher
	/// block was finalized already. The node still syncs then, and nothing that it shows as
	/// absent is evidence.
	pub fn is_node_behind(&self, best: u64, run: &StackRun) -> bool {
		self.highest_finalized
			.as_ref()
			.is_some_and(|block| block.is_ahead_of_node(best, run))
	}

	/// The asset's disclosure mark.
	pub fn disclosure(&self, asset: &Asset) -> Option<Disclosure> {
		self.disclosures.get(asset).copied()
	}

	/// When the claim of a handed-out coin became final, in Unix seconds;
	/// none while it is not.
	pub fn claimed_at(&self, coin: &Asset) -> Option<u64> {
		match self.disclosure(coin)? {
			Disclosure::Committed { claimed_at } => claimed_at,
			Disclosure::Uncommitted => None,
		}
	}

	/// The stored privacy policy.
	pub fn policy(&self) -> &PrivacyPolicy {
		&self.policy
	}

	/// The installation the layer allocates into.
	pub fn current_installation(&self) -> Option<InstallationId> {
		self.current_installation
	}

	/// Every other installation of this seed that recovery knows.
	pub fn known_installations(&self) -> &[KnownInstallation] {
		&self.known_installations
	}

	/// The known installations whose first scan has not finished. Recovery is complete once
	/// there is none, provided that the list of installations was read.
	pub fn unscanned_installations(&self) -> Vec<InstallationId> {
		let unscanned = self.known_installations.iter().filter(|known| !known.first_scan_done);
		unscanned.map(|known| known.id).collect()
	}

	/// One operation as it is stored.
	pub fn operation(&self, key: &OpKey) -> Option<&OperationRecord> {
		self.operations.get(key)
	}

	/// Every stored operation.
	pub fn operations(&self) -> impl Iterator<Item = &OperationRecord> {
		self.operations.values()
	}

	/// The operations of `kind` whose end is not stored yet.
	pub fn open_operations(&self, kind: OpKind) -> impl Iterator<Item = &OperationRecord> {
		self.operations()
			.filter(move |operation| operation.kind == kind && operation.end.is_none())
	}

	/// The operation `key`, when it is of `kind` and its end is not stored yet.
	pub fn open_operation(&self, kind: OpKind, key: &OpKey) -> Option<&OperationRecord> {
		self.open_operations(kind).find(|operation| operation.key == *key)
	}

	/// The assets of every record, with the durability layer's state of each.
	pub fn registrations(&self) -> &Registrations {
		&self.registrations
	}
}

/// The ledger in one state: as committed now, read in one read
/// transaction, or, inside the caller's open transaction, as that
/// transaction sees it.
pub fn snapshot(conn: &Connection) -> Result<Snapshot, DbError> {
	if conn.is_autocommit() {
		let read = conn.unchecked_transaction()?;
		return load(&read);
	}
	load(conn)
}

/// Reads every part of the ledger from `conn`, which has to stay in one state
/// meanwhile.
fn load(conn: &Connection) -> Result<Snapshot, DbError> {
	Ok(Snapshot {
		purses: all_purses(conn)?,
		assets: all_assets(conn)?,
		coin_observations: all_coin_observations(conn)?,
		entry_observations: all_entry_observations(conn)?,
		highest_finalized: highest_finalized_block(conn)?,
		disclosures: all_disclosures(conn)?,
		policy: read_policy(conn)?,
		known_installations: known_installations(conn)?,
		current_installation: stored_installation_id(conn)?,
		operations: operation::all(conn)?,
		registrations: registration::load(conn)?,
	})
}
