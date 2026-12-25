//! The checks that a registration's rows pass before any of them is written.

use std::collections::HashSet;

use rusqlite::Connection;

use super::{Admission, RegisterError, Rows, creator, is_held};
use crate::{
	coinage::{Asset, ledger},
	store::DbError,
};

/// Checks the rows of one registration, record by record. It remembers the
/// assets of the rows it has checked, because no two of them may share an
/// input or an output.
pub struct RowCheck<'conn> {
	conn: &'conn Connection,
	admission: Admission,
	inputs: HashSet<Asset>,
	outputs: HashSet<Asset>,
}

impl<'conn> RowCheck<'conn> {
	/// A check for a registration that may take inputs by `admission`.
	pub fn new(conn: &'conn Connection, admission: Admission) -> Self {
		Self { conn, admission, inputs: HashSet::new(), outputs: HashSet::new() }
	}

	/// Why `rows` may not be written next to the rows checked before them.
	pub fn find_refusal(&mut self, rows: &Rows) -> Result<Option<RegisterError>, DbError> {
		for input in &rows.inputs {
			if let Some(refusal) = self.find_input_refusal(input)? {
				return Ok(Some(refusal));
			}
		}
		for output in &rows.outputs {
			let is_fresh = self.outputs.insert(*output) && self.can_be_created(output)?;
			if !is_fresh {
				return Ok(Some(RegisterError::OutputNotFresh(*output)));
			}
		}
		Ok(None)
	}

	fn find_input_refusal(&mut self, input: &Asset) -> Result<Option<RegisterError>, DbError> {
		if !self.inputs.insert(*input) || is_held(self.conn, input)? {
			return Ok(Some(RegisterError::InputTaken(*input)));
		}
		let is_marked = ledger::mark(self.conn, input)?.is_some();
		let is_refused = is_marked && self.admission == Admission::Ordinary;
		Ok(is_refused.then_some(RegisterError::Disclosed(*input)))
	}

	/// Whether `output` is an asset of this layer that no record creates yet.
	fn can_be_created(&self, output: &Asset) -> Result<bool, DbError> {
		let is_peer_coin = matches!(output, Asset::PeerCoin(_));
		Ok(!is_peer_coin && creator(self.conn, output)?.is_none())
	}
}
