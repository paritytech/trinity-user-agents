//! Imports: moves of NFTs from keys the host did not derive, such as the keys
//! of a deposited cheque, into fresh keys of one purse.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, Transaction};
use truapi::latest::GenericError;

use super::{
	keys::{ImportedItemKey, ItemKey},
	operation::{
		DestinationKeys, OperationKey, StartOperationError, allocate_destinations,
		validate_not_moving, validate_operation_unused,
	},
	purse::PurseId,
	revoke_hint::RevokeDetectionHint,
	scarcity::{InstanceRevision, SourceRevision, TransferMode, TransferParams, TransferSigner},
};
use crate::{
	durable::{PolicyParams, RegistrationError},
	unix_time::current_unix_secs,
};

/// How long an import waits for its key to hold an NFT. Longer than other
/// transfers wait, because the sender's NFT may still be on its way.
const IMPORT_WAIT_LIMIT_SECS: u64 = 60 * 60;

/// Items to import into `into` under `operation`, one per key.
pub struct ImportRequest {
	/// The operation the imports form.
	pub operation: OperationKey,
	/// The purse the items go into.
	pub into: PurseId,
	/// The items, one per key they are moved from.
	pub items: Vec<ImportedItem>,
}

/// One item to import: the key it is moved from, with its secret, and the
/// sender's hint for it.
pub struct ImportedItem {
	/// The key the item is moved from, with its secret.
	pub key: ImportedItemKey,
	/// Where the item's NFT stands at its key, as the sender saw it, when the
	/// sender gave a hint.
	pub revoke_hint: Option<RevokeDetectionHint>,
}

impl ImportedItem {
	/// The revision the hint names, handed off by the sender, or
	/// [`SourceRevision::Unknown`] without a hint or for a hint in another
	/// format.
	fn source_revision(&self) -> SourceRevision {
		let hinted =
			self.revoke_hint.as_ref().and_then(|hint| InstanceRevision::try_from(hint).ok());
		hinted.map_or(SourceRevision::Unknown, SourceRevision::HandedOff)
	}
}

/// Why an import did not start. Secrets may already be stored; they stay
/// unused.
#[derive(Debug, thiserror::Error)]
pub enum StartImportError {
	/// The secrets could not be stored.
	#[error("storing imported secrets failed: {}", .0.reason)]
	StoreSecrets(GenericError),
	/// The moves were not registered.
	#[error(transparent)]
	Registration(#[from] RegistrationError<StartOperationError>),
}

/// What the registration write needs to plan an import: its keys without
/// their secrets.
#[derive(Clone)]
pub struct ImportPlan {
	/// The operation the imports form.
	pub operation: OperationKey,
	/// The purse the items go into.
	pub into: PurseId,
	/// The keys the items are moved from, each with the revision its NFT has
	/// there once it arrives, as far as the sender's hint names it.
	pub sources: BTreeMap<ItemKey, SourceRevision>,
}

impl ImportRequest {
	/// The plan of this import, without its secrets.
	pub fn plan(&self) -> ImportPlan {
		let sources = self.items.iter().map(|item| (item.key.key(), item.source_revision()));
		ImportPlan {
			operation: self.operation.clone(),
			into: self.into,
			sources: sources.collect(),
		}
	}

	/// The key of each item, with its secret.
	pub fn keys(&self) -> impl Iterator<Item = &ImportedItemKey> {
		self.items.iter().map(|item| &item.key)
	}
}

/// Refuses `plan` when its operation is already registered or a live
/// transaction already moves one of its keys, such as another deposit of the
/// same cheque.
pub fn validate_imports_can_start(
	conn: &Connection,
	plan: &ImportPlan,
) -> Result<(), StartOperationError> {
	validate_operation_unused(conn, &plan.operation)?;
	let sources: BTreeSet<ItemKey> = plan.sources.keys().copied().collect();
	validate_not_moving(conn, &sources)
}

/// Works out, inside the registration write, the params of each move of
/// `plan`, in the order of its keys, or refuses: the plan cannot start, or
/// destination keys cannot be allocated in its purse. A move names the
/// instance its hint gives, and otherwise none until its source is seen
/// holding one.
pub fn plan_imports(
	tx: &Transaction<'_>,
	plan: &ImportPlan,
	keys: DestinationKeys<'_>,
) -> Result<Vec<PolicyParams>, StartOperationError> {
	validate_imports_can_start(tx, plan)?;
	let destinations = allocate_destinations(tx, plan.into, plan.sources.len(), keys)?;
	let give_up_after = current_unix_secs() + IMPORT_WAIT_LIMIT_SECS;
	let moves = plan.sources.iter().zip(destinations);
	Ok(moves
		.map(|((source, source_revision), destination)| {
			import_params(*source, *source_revision, destination, give_up_after)
		})
		.collect())
}

/// The params of moving the NFT at `source` to `destination`, signed with the
/// imported secret of `source` and given up at `give_up_after`.
/// `source_revision` is the revision the sender's hint names. It lets the move
/// give up once the sender's revoke takes the NFT.
fn import_params(
	source: ItemKey,
	source_revision: SourceRevision,
	destination: ItemKey,
	give_up_after: u64,
) -> PolicyParams {
	TransferParams {
		source,
		signer: TransferSigner::Imported,
		destination,
		source_revision,
		give_up_after,
		mode: TransferMode::FeeLess,
	}
	.into()
}

#[cfg(test)]
mod tests;
