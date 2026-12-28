//! The checks that a registration's assets pass before any row is written.

use itertools::Itertools;
use rusqlite::Connection;

use super::{
	Admission, RecordAssets, RegisterError,
	record_queries::{creator, is_held},
};
use crate::{
	coinage::{Asset, ledger},
	durable::DurableTxId,
};

/// Checks that the assets of `records` may be written.
pub fn check_assets(
	conn: &Connection,
	admission: Admission,
	records: &[(DurableTxId, RecordAssets)],
) -> Result<(), RegisterError> {
	check_repeated_assets(records)?;
	for (_, assets) in records {
		for input in &assets.inputs {
			check_input(conn, admission, input)?;
		}
		for output in &assets.outputs {
			check_output(conn, output)?;
		}
	}
	Ok(())
}

/// Refuses `records` that consume one asset twice, or else create one twice.
fn check_repeated_assets(records: &[(DurableTxId, RecordAssets)]) -> Result<(), RegisterError> {
	let mut inputs = records.iter().flat_map(|(_, assets)| &assets.inputs).duplicates();
	if let Some(input) = inputs.next() {
		return Err(RegisterError::InputTaken(*input));
	}
	let mut outputs = records.iter().flat_map(|(_, assets)| &assets.outputs).duplicates();
	if let Some(output) = outputs.next() {
		return Err(RegisterError::OutputNotFresh(*output));
	}
	Ok(())
}

/// Refuses an input that another transaction holds, or whose secret was handed
/// out and `admission` does not allow that.
fn check_input(
	conn: &Connection,
	admission: Admission,
	input: &Asset,
) -> Result<(), RegisterError> {
	if is_held(conn, input)? {
		return Err(RegisterError::InputTaken(*input));
	}
	let is_marked = ledger::read_disclosure(conn, input)?.is_some();
	if is_marked && admission == Admission::Ordinary {
		return Err(RegisterError::Disclosed(*input));
	}
	Ok(())
}

/// Refuses an output that a record creates already, and a peer's coin.
fn check_output(conn: &Connection, output: &Asset) -> Result<(), RegisterError> {
	let is_peer_coin = matches!(output, Asset::PeerCoin(_));
	if is_peer_coin || creator(conn, output)?.is_some() {
		return Err(RegisterError::OutputNotFresh(*output));
	}
	Ok(())
}
