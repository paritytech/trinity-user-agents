//! [`Snapshot`]: the whole ledger, read in one state.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::Connection;

use super::{
	assets::{Asset, AssetRecord, all_assets},
	disclosure_marks::{Disclosure, Mark, all_disclosures},
	installations::{ScanProgress, learned_installations},
	observations::{
		CoinOnChain, EntryOnChain, Observation, ReadOutcome, Subject, UnloadAllowance,
		all_observations, finalized_since_first_head,
	},
	purses::{PurseRecord, PurseState, all_purses, purses_created_here},
	stored_policy::read_policy,
};
use crate::{
	coinage::{
		PrivacyPolicy, PurseId,
		operation::{self, OpKey, OperationRecord},
		registration::{self, Registrations},
	},
	installation::{InstallationId, stored_installation_id},
	store::DbError,
};

/// One committed state of the ledger, read in one read transaction. Every
/// read here comes from that state, so no two reads fall on both sides of a
/// commit (invariant 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
	purses: BTreeMap<PurseId, PurseRecord>,
	purses_created_here: BTreeSet<PurseId>,
	assets: BTreeMap<Asset, AssetRecord>,
	observations: HashMap<Subject, Observation>,
	disclosures: HashMap<Asset, Disclosure>,
	policy: PrivacyPolicy,
	installations: Vec<(InstallationId, ScanProgress)>,
	current_installation: Option<InstallationId>,
	finalized_since_first_head: Option<u32>,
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
	/// deletion drains into, followed to the end (invariant 7).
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

	/// One asset's identity.
	pub fn asset(&self, asset: &Asset) -> Option<&AssetRecord> {
		self.assets.get(asset)
	}

	/// The purse that holds `asset`: the one it is derived for, except for some
	/// assets of earlier installations (invariant 5). None for a peer's coin.
	pub fn holding_purse(&self, asset: &Asset) -> Option<PurseId> {
		let purse = asset.purse()?;
		let is_current = asset.installation() == self.current_installation;
		Some(if is_current { purse } else { self.find_purse_for_recovered(purse) })
	}

	/// The purse that holds what an earlier installation left in the purse `id`.
	///
	/// A purse that this installation created can belong to another caller than the
	/// earlier one with its identifier, so the main purse holds the value then. The
	/// value of a closed purse is in the purse it was drained into.
	fn find_purse_for_recovered(&self, id: PurseId) -> PurseId {
		if self.purses_created_here.contains(&id) {
			return PurseId::MAIN;
		}
		match self.purses.get(&id).map(|purse| purse.state) {
			Some(PurseState::Open | PurseState::Deleting { .. }) => id,
			Some(PurseState::Closed { .. }) => self.resolve_purse(id),
			None => PurseId::MAIN,
		}
	}

	/// The assets a purse holds.
	pub fn assets(&self, purse: PurseId) -> impl Iterator<Item = &AssetRecord> {
		self.assets
			.values()
			.filter(move |record| self.holding_purse(&record.asset) == Some(purse))
	}

	/// Every coin and entry the layer knows.
	pub fn all_assets(&self) -> impl Iterator<Item = &AssetRecord> {
		self.assets.values()
	}

	/// What the chain last showed for `subject`.
	pub fn observation(&self, subject: &Subject) -> Option<&Observation> {
		self.observations.get(subject)
	}

	/// Whether the last block read marks the entry `asset` as unloaded.
	pub fn shows_unloaded_entry(&self, asset: &Asset) -> bool {
		self.observation(&Subject::Asset(*asset))
			.is_some_and(Observation::shows_unloaded_entry)
	}

	/// The coin that the last block read shows for `asset`.
	pub fn coin_on_chain(&self, asset: &Asset) -> Option<&CoinOnChain> {
		self.observation(&Subject::Asset(*asset))?.coin_on_chain()
	}

	/// The entry `asset` in its ring, as the last block read shows it, unloaded or
	/// not.
	pub fn entry_in_ring(&self, asset: &Asset) -> Option<&EntryOnChain> {
		self.observation(&Subject::Asset(*asset))?.entry_in_ring()
	}

	/// The free unload tokens of one period, as F1 last read them; none
	/// before the first read.
	pub fn unload_allowance(&self) -> Option<UnloadAllowance> {
		match self.observation(&Subject::UnloadAllowance)?.value {
			Some(ReadOutcome::UnloadAllowance(allowance)) => Some(allowance),
			_ => None,
		}
	}

	/// The asset's disclosure mark.
	pub fn mark(&self, asset: &Asset) -> Option<Mark> {
		self.disclosures.get(asset).map(|disclosure| disclosure.mark)
	}

	/// When the claim of a handed-out coin became final, in Unix seconds;
	/// none while it is not.
	pub fn claimed_at(&self, coin: &Asset) -> Option<u64> {
		self.disclosures.get(coin)?.claimed_at
	}

	/// The stored privacy policy.
	pub fn policy(&self) -> &PrivacyPolicy {
		&self.policy
	}

	/// The installation the layer allocates into.
	pub fn current_installation(&self) -> Option<InstallationId> {
		self.current_installation
	}

	/// How many blocks were finalized after the first best block that F1 observed
	/// on this store. None before the first observation.
	pub fn finalized_since_first_head(&self) -> Option<u32> {
		self.finalized_since_first_head
	}

	/// Every earlier installation of the seed that the registry listed, in the
	/// order they were learned, with its scan progress.
	pub fn installations(&self) -> &[(InstallationId, ScanProgress)] {
		&self.installations
	}

	/// One operation as B4 stores it.
	pub fn operation(&self, key: &OpKey) -> Option<&OperationRecord> {
		self.operations.get(key)
	}

	/// Every operation B4 stores.
	pub fn operations(&self) -> impl Iterator<Item = &OperationRecord> {
		self.operations.values()
	}

	/// C1's rows of every record, with the durability layer's state of each.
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
		purses_created_here: purses_created_here(conn)?,
		assets: all_assets(conn)?,
		observations: all_observations(conn)?,
		disclosures: all_disclosures(conn)?,
		policy: read_policy(conn)?,
		installations: learned_installations(conn)?,
		current_installation: stored_installation_id(conn)?,
		finalized_since_first_head: finalized_since_first_head(conn)?,
		operations: operations_by_key(conn)?,
		registrations: registration::load(conn)?,
	})
}

fn operations_by_key(conn: &Connection) -> Result<BTreeMap<OpKey, OperationRecord>, DbError> {
	let operations = operation::all(conn)?;
	Ok(operations
		.into_iter()
		.map(|operation| (operation.key.clone(), operation))
		.collect())
}
