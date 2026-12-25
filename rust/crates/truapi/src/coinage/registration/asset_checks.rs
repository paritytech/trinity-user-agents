//! The checks that a registration's assets pass before any row is written.

use itertools::Itertools;
use rusqlite::Connection;

use super::{Admission, RecordAssets, RegisterError, creator, is_held};
use crate::{
	coinage::{Asset, ledger},
	durable::DurableTxId,
	store::DbError,
};

/// Why the assets of `records` may not be written; none when they may.
pub fn find_refusal(
	conn: &Connection,
	admission: Admission,
	records: &[(DurableTxId, RecordAssets)],
) -> Result<Option<RegisterError>, DbError> {
	if let Some(repeated) = find_repeated_asset(records) {
		return Ok(Some(repeated));
	}
	for (_, assets) in records {
		if let Some(refusal) = find_refused_asset(conn, admission, assets)? {
			return Ok(Some(refusal));
		}
	}
	Ok(None)
}

/// The refusal of the first asset that `records` consume twice, or else create
/// twice.
fn find_repeated_asset(records: &[(DurableTxId, RecordAssets)]) -> Option<RegisterError> {
	let mut inputs = records.iter().flat_map(|(_, assets)| &assets.inputs).duplicates();
	let mut outputs = records.iter().flat_map(|(_, assets)| &assets.outputs).duplicates();
	let repeated_input = inputs.next().map(|input| RegisterError::InputTaken(*input));
	repeated_input.or_else(|| outputs.next().map(|output| RegisterError::OutputNotFresh(*output)))
}

/// The refusal of the first of `assets` that conflicts with what is stored.
fn find_refused_asset(
	conn: &Connection,
	admission: Admission,
	assets: &RecordAssets,
) -> Result<Option<RegisterError>, DbError> {
	for input in &assets.inputs {
		if let Some(refusal) = find_input_refusal(conn, admission, input)? {
			return Ok(Some(refusal));
		}
	}
	for output in &assets.outputs {
		if !can_be_created(conn, output)? {
			return Ok(Some(RegisterError::OutputNotFresh(*output)));
		}
	}
	Ok(None)
}

fn find_input_refusal(
	conn: &Connection,
	admission: Admission,
	input: &Asset,
) -> Result<Option<RegisterError>, DbError> {
	if is_held(conn, input)? {
		return Ok(Some(RegisterError::InputTaken(*input)));
	}
	let is_marked = ledger::read_mark(conn, input)?.is_some();
	let is_refused = is_marked && admission == Admission::Ordinary;
	Ok(is_refused.then_some(RegisterError::Disclosed(*input)))
}

/// Whether `output` is an asset of this layer that no record creates yet.
fn can_be_created(conn: &Connection, output: &Asset) -> Result<bool, DbError> {
	let is_peer_coin = matches!(output, Asset::PeerCoin(_));
	Ok(!is_peer_coin && creator(conn, output)?.is_none())
}
