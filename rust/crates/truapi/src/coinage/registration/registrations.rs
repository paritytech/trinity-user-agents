//! [`Registrations`]: every record of the layer, read with its rows and state.

use std::collections::{BTreeMap, HashMap};

use itertools::Itertools;
use rusqlite::Connection;

use super::Rows;
use crate::{
	coinage::{
		Asset,
		ledger::TokenId,
		operation::OpKey,
		queries::{decode, rows},
		record_params::{RecordParams, UnloadToken},
	},
	durable::{self, DomainId, DurableTxId, DurableTxState, DurableTxStatus},
	store::DbError,
};

/// One of this layer's records: its operation, its rows, and the durability
/// layer's state of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordFacts {
	/// The record's identity.
	pub record: DurableTxId,
	/// The domain it was registered in.
	pub domain: DomainId,
	/// The operation it belongs to.
	pub operation: OpKey,
	/// What it consumes and creates.
	pub rows: Rows,
	/// The durability layer's state of it.
	pub state: DurableTxState,
}

impl RecordFacts {
	/// The record's policy parameters; none when they do not decode.
	pub fn params(&self) -> Option<RecordParams> {
		RecordParams::from_params(&self.state.plan.as_ref()?.params)
	}

	/// The unload token that the record's last attempt presents.
	fn picked_token(&self) -> Option<TokenId> {
		match self.params()?.token {
			UnloadToken::Picked(token) => Some(token),
			UnloadToken::NotPicked | UnloadToken::Unknown => None,
		}
	}
}

/// Every record of this layer, with the indexes B1 and D1 read: who consumes
/// an asset, who creates it, and whose attempt presents a token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registrations {
	records: BTreeMap<DurableTxId, RecordFacts>,
	consumers: HashMap<Asset, Vec<DurableTxId>>,
	creators: HashMap<Asset, DurableTxId>,
	presenters: HashMap<TokenId, Vec<DurableTxId>>,
}

impl Registrations {
	/// One record.
	pub fn record(&self, record: DurableTxId) -> Option<&RecordFacts> {
		self.records.get(&record)
	}

	/// Every record, in registration order.
	pub fn records(&self) -> impl Iterator<Item = &RecordFacts> {
		self.records.values()
	}

	/// The records of one operation, in registration order.
	pub fn operation_records<'a>(
		&'a self,
		operation: &'a OpKey,
	) -> impl Iterator<Item = &'a RecordFacts> {
		self.records.values().filter(move |facts| &facts.operation == operation)
	}

	/// Every record that has `asset` as an input.
	pub fn consumers(&self, asset: &Asset) -> impl Iterator<Item = &RecordFacts> {
		self.consumers
			.get(asset)
			.into_iter()
			.flatten()
			.filter_map(|record| self.records.get(record))
	}

	/// The one record that creates `asset`.
	pub fn creator(&self, asset: &Asset) -> Option<&RecordFacts> {
		self.creators.get(asset).and_then(|record| self.records.get(record))
	}

	/// Every record whose last attempt presents `token`.
	pub fn presenters(&self, token: &TokenId) -> impl Iterator<Item = &RecordFacts> {
		self.presenters
			.get(token)
			.into_iter()
			.flatten()
			.filter_map(|record| self.records.get(record))
	}

	/// Whether `operation` has records and all of them reached a final success.
	pub fn has_final_success(&self, operation: &OpKey) -> bool {
		let mut records = self.operation_records(operation).peekable();
		let is_final_success = |facts: &RecordFacts| {
			matches!(facts.state.status, DurableTxStatus::FinalizedSuccess { .. })
		};
		records.peek().is_some() && records.all(is_final_success)
	}
}

/// Every record of this layer with its rows and state, read from `conn`.
pub fn load(conn: &Connection) -> Result<Registrations, DbError> {
	let headers = read_headers(conn)?;
	let states = read_states(conn, &headers)?;
	let inputs = read_links(conn, "SELECT asset, record FROM coinage_input ORDER BY record")?;
	let outputs = read_links(conn, "SELECT asset, record FROM coinage_output ORDER BY record")?;
	let rows = group_rows(&inputs, &outputs);
	let records = join_records(headers, rows, states);
	Ok(Registrations {
		consumers: index_consumers(&inputs),
		creators: outputs.into_iter().collect(),
		presenters: index_presenters(records.values()),
		records,
	})
}

/// What `coinage_record` stores about one record.
struct RecordHeader {
	record: DurableTxId,
	domain: DomainId,
	operation: OpKey,
}

/// Every stored header, in registration order.
fn read_headers(conn: &Connection) -> Result<Vec<RecordHeader>, DbError> {
	rows(conn, "SELECT record, domain, operation FROM coinage_record ORDER BY record", |row| {
		Ok(RecordHeader {
			record: DurableTxId(row.get(0)?),
			domain: DomainId::new(row.get::<_, String>(1)?),
			operation: decode(row, 2)?,
		})
	})
}

/// The durability layer's states of the operations in `headers`, by record.
fn read_states(
	conn: &Connection,
	headers: &[RecordHeader],
) -> Result<HashMap<DurableTxId, DurableTxState>, DbError> {
	let mut states = HashMap::new();
	for header in headers.iter().unique_by(|header| &header.operation) {
		let group = durable::group(conn, &header.domain, &header.operation.group())?;
		states.extend(group.into_iter().map(|state| (state.id, state)));
	}
	Ok(states)
}

/// The pairs of an asset and a record that `sql` selects.
fn read_links(conn: &Connection, sql: &str) -> Result<Vec<(Asset, DurableTxId)>, DbError> {
	rows(conn, sql, |row| Ok((decode(row, 0)?, DurableTxId(row.get(1)?))))
}

/// The rows of each record, from the pairs of its inputs and its outputs.
fn group_rows(
	inputs: &[(Asset, DurableTxId)],
	outputs: &[(Asset, DurableTxId)],
) -> HashMap<DurableTxId, Rows> {
	let mut rows: HashMap<DurableTxId, Rows> = HashMap::new();
	for (asset, record) in inputs {
		rows.entry(*record).or_default().inputs.push(*asset);
	}
	for (asset, record) in outputs {
		rows.entry(*record).or_default().outputs.push(*asset);
	}
	rows
}

/// The records that consume each asset, in registration order.
fn index_consumers(inputs: &[(Asset, DurableTxId)]) -> HashMap<Asset, Vec<DurableTxId>> {
	inputs.iter().copied().into_group_map()
}

/// The records whose last attempt presents a token, by token.
fn index_presenters<'a>(
	records: impl Iterator<Item = &'a RecordFacts>,
) -> HashMap<TokenId, Vec<DurableTxId>> {
	let tokens = records.filter_map(|facts| Some((facts.picked_token()?, facts.record)));
	tokens.into_group_map()
}

/// The facts of every record that the durability layer has a state of.
fn join_records(
	headers: Vec<RecordHeader>,
	mut rows: HashMap<DurableTxId, Rows>,
	mut states: HashMap<DurableTxId, DurableTxState>,
) -> BTreeMap<DurableTxId, RecordFacts> {
	let facts = headers.into_iter().filter_map(|header| {
		let RecordHeader { record, domain, operation } = header;
		let state = states.remove(&record)?;
		let rows = rows.remove(&record).unwrap_or_default();
		Some(RecordFacts { record, domain, operation, rows, state })
	});
	facts.map(|facts| (facts.record, facts)).collect()
}
