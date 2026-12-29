//! Begins an offload.

use parity_scale_codec::Encode;
use rusqlite::Transaction;

use super::{Offload, OffloadPlanner};
use crate::{
	coinage::{
		ChainParams,
		classification::WalletFacts,
		ledger,
		operation::{self, Begun, OpKey, OpKind},
		start::{StartContext, StartError},
		tokens::UnloadQuota,
	},
	store::Db,
};

/// Records the offload `key`, or finds it when `key` already names the same one.
///
/// It does not check whether the user has to confirm the offload. The caller asks
/// [`needs_confirmation`](super::needs_confirmation) before.
///
/// Refuses a new one that needs more unloads than unload tokens are free. It would recycle
/// its coins first and then wait for tokens, for ever if it needs more than one period has.
/// While nobody knows how many tokens are free, it is accepted, like every other payment.
/// A known number that is too small is read once more before the refusal.
pub async fn begin(
	context: &StartContext<'_>,
	key: &OpKey,
	offload: Offload,
	now: u64,
) -> Result<Begun, StartError> {
	let StartContext { store, quota_tracker, params, .. } = context;
	let known_quota = quota_tracker.known_quota(now, params);
	let begun = begin_with_quota(store, key, offload, known_quota.clone(), now, params).await;
	match (known_quota, begun) {
		(Some(outdated), Err(StartError::NoUnloadToken)) => {
			let new_quota = quota_tracker.read_again(&outdated).await;
			begin_with_quota(store, key, offload, Some(new_quota), now, params).await
		},
		(_, begun) => begun,
	}
}

async fn begin_with_quota(
	store: &Db,
	key: &OpKey,
	offload: Offload,
	quota: Option<UnloadQuota>,
	now: u64,
	params: &ChainParams,
) -> Result<Begun, StartError> {
	let (key, params) = (key.clone(), params.clone());
	let begin = move |tx: &Transaction<'_>| {
		if operation::read(tx, &key)?.is_none() {
			let view = ledger::snapshot(tx)?;
			let facts = WalletFacts { view: &view, quota: quota.as_ref(), now, params: &params };
			let planner = OffloadPlanner { facts, key: &key, offload: &offload };
			if !planner.has_enough_tokens() {
				return Err(StartError::NoUnloadToken);
			}
		}
		operation::begin(tx, &key, OpKind::Offload, &offload.encode())
			.map_err(StartError::from_refused_begin)
	};
	store.write_interactive(begin).await
}
