//! Begins an offload.

use parity_scale_codec::Encode;
use rusqlite::Transaction;

use super::{Offload, plan::PlannedOffload};
use crate::{
	coinage::{
		ChainParams, ledger,
		operation::{self, Begun, OpKey, OpKind},
		start::{StartError, refuse_operation},
	},
	store::{Db, DbError},
};

/// Records the offload `key`, or finds it when `key` already names the same one.
///
/// Refuses a new one that needs more unloads than free tokens are left. It would
/// recycle its coins first and then wait for tokens, for ever if it needs more than
/// one token period has.
pub async fn begin(
	store: &Db,
	key: &OpKey,
	offload: Offload,
	now: u64,
	params: &ChainParams,
) -> Result<Begun, StartError> {
	let (key, params) = (key.clone(), params.clone());
	let begun = store.write(move |tx| {
		if operation::read(tx, &key)?.is_none() &&
			!has_enough_tokens(tx, &key, &offload, now, &params)?
		{
			return Ok(Err(StartError::NoUnloadToken));
		}
		let begun = operation::begin(tx, &key, OpKind::Offload, &offload.encode())?;
		Ok(begun.map_err(refuse_operation))
	});
	begun.await?
}

fn has_enough_tokens(
	tx: &Transaction<'_>,
	key: &OpKey,
	offload: &Offload,
	now: u64,
	params: &ChainParams,
) -> Result<bool, DbError> {
	let view = ledger::snapshot(tx)?;
	Ok(PlannedOffload { view: &view, key, offload, now, params }.has_enough_tokens())
}
