//! [`Registrations`]: every record of the layer, read with its assets and state.

use std::collections::{BTreeMap, HashMap};

use itertools::Itertools;
use rusqlite::Connection;

use super::RecordAssets;
use crate::{
	coinage::{
		Asset,
		operation::OpKey,
		queries::{decode, rows},
		record_params::{RecordParams, UnloadToken},
		tokens::TokenId,
	},
	durable::{self, DomainId, DurableTxId, DurableTxState, DurableTxStatus},
	store::DbError,
};

/// One of this layer's records: its operation, its assets, and the durability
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
	pub assets: RecordAssets,
	/// The durability layer's state of it.
	pub state: DurableTxState,
}

impl RecordFacts {
	/// The record's policy parameters; none when they do not decode.
	pub fn params(&self) -> Option<RecordParams> {
		RecordParams::from_params(&self.state.plan.as_ref()?.params)
	}

	/// Whether the record's transaction succeeded finally.
	pub fn has_finally_succeeded(&self) -> bool {
		matches!(self.state.status, DurableTxStatus::FinalizedSuccess { .. })
	}

	/// Whether the record's transaction succeeded, finally or only in the best chain.
	pub fn has_succeeded(&self) -> bool {
		matches!(self.state.status, DurableTxStatus::PendingSuccess { .. }) ||
			self.has_finally_succeeded()
	}

	/// Whether the record's transaction has no final result yet.
	pub fn is_open(&self) -> bool {
		!self.state.status.is_final()
	}

	/// Whether the record's transaction failed.
	pub fn has_failed(&self) -> bool {
		matches!(self.state.status, DurableTxStatus::Failure(_))
	}

	/// The unload token that the record's last attempt presents.
	pub fn picked_token(&self) -> Option<TokenId> {
		match self.params()?.token() {
			UnloadToken::Picked(token) => Some(token),
			UnloadToken::NotPicked | UnloadToken::Unknown => None,
		}
	}
}

/// Every record of this layer, with indexes of who consumes an asset, who
/// creates it, and whose attempt presents a token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registrations {
	records: BTreeMap<DurableTxId, RecordFacts>,
	consumers: HashMap<Asset, Vec<DurableTxId>>,
	creators: HashMap<Asset, DurableTxId>,
	records_by_token: HashMap<TokenId, Vec<DurableTxId>>,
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
	pub fn records_with_token(&self, token: &TokenId) -> impl Iterator<Item = &RecordFacts> {
		self.records_by_token
			.get(token)
			.into_iter()
			.flatten()
			.filter_map(|record| self.records.get(record))
	}
}

const SELECT_INPUTS: &str = r#"
	SELECT asset, record
	FROM coinage_input
	ORDER BY record
"#;

const SELECT_OUTPUTS: &str = r#"
	SELECT asset, record
	FROM coinage_output
	ORDER BY record
"#;

/// Every record of this layer with its assets and state, read from `conn`.
pub fn load(conn: &Connection) -> Result<Registrations, DbError> {
	let headers = read_headers(conn)?;
	let states = read_states(conn, &headers)?;
	let inputs = read_links(conn, SELECT_INPUTS)?;
	let outputs = read_links(conn, SELECT_OUTPUTS)?;
	let assets = group_by_record(&inputs, &outputs);
	let records = join_records(headers, assets, states);
	Ok(Registrations {
		consumers: index_consumers(&inputs),
		creators: outputs.into_iter().collect(),
		records_by_token: index_records_by_token(records.values()),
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
	let query = r#"
		SELECT record, domain, operation
		FROM coinage_record
		ORDER BY record
	"#;
	rows(conn, query, |row| {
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
	for header in headers.iter().unique_by(|header| (&header.domain, &header.operation)) {
		let group = durable::group(conn, &header.domain, &header.operation.group())?;
		states.extend(group.into_iter().map(|state| (state.id, state)));
	}
	Ok(states)
}

/// The pairs of an asset and a record that `sql` selects.
fn read_links(conn: &Connection, sql: &str) -> Result<Vec<(Asset, DurableTxId)>, DbError> {
	rows(conn, sql, |row| Ok((decode(row, 0)?, DurableTxId(row.get(1)?))))
}

/// The assets of each record, from the pairs of its inputs and its outputs.
fn group_by_record(
	inputs: &[(Asset, DurableTxId)],
	outputs: &[(Asset, DurableTxId)],
) -> HashMap<DurableTxId, RecordAssets> {
	let mut assets: HashMap<DurableTxId, RecordAssets> = HashMap::new();
	for (input, record) in inputs {
		assets.entry(*record).or_default().inputs.push(*input);
	}
	for (output, record) in outputs {
		assets.entry(*record).or_default().outputs.push(*output);
	}
	assets
}

/// The records that consume each asset, in registration order.
fn index_consumers(inputs: &[(Asset, DurableTxId)]) -> HashMap<Asset, Vec<DurableTxId>> {
	inputs.iter().copied().into_group_map()
}

/// The records whose last attempt presents a token, by token.
fn index_records_by_token<'a>(
	records: impl Iterator<Item = &'a RecordFacts>,
) -> HashMap<TokenId, Vec<DurableTxId>> {
	let tokens = records.filter_map(|facts| Some((facts.picked_token()?, facts.record)));
	tokens.into_group_map()
}

/// The facts of every record. The durability layer never deletes a record, so it
/// has a state of each.
fn join_records(
	headers: Vec<RecordHeader>,
	mut assets: HashMap<DurableTxId, RecordAssets>,
	mut states: HashMap<DurableTxId, DurableTxState>,
) -> BTreeMap<DurableTxId, RecordFacts> {
	let facts = headers.into_iter().map(|header| {
		let RecordHeader { record, domain, operation } = header;
		let state = states.remove(&record).expect("the durability layer keeps every record");
		let assets = assets.remove(&record).unwrap_or_default();
		RecordFacts { record, domain, operation, assets, state }
	});
	facts.map(|facts| (facts.record, facts)).collect()
}
