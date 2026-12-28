//! Registration: the rows that tie each of the durability layer's records to
//! this layer's assets: the inputs its transaction consumes, the outputs it
//! creates, and its operation.
//!
//! These rows are the only place an asset's use is recorded. They are written
//! in the registration callback of the durability layer's registration, so
//! the rows and the record commit together or not at all, and they are never
//! deleted.

mod asset_checks;
mod record_queries;
mod registrations;

pub use record_queries::is_held;
pub use registrations::{RecordFacts, Registrations, load};

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Transaction, named_params};

use self::asset_checks::check_assets;
use super::{Asset, operation::OpKey};
use crate::{
	durable::{DomainId, DurableTxId},
	store::DbError,
};

/// The domain of every coinage transaction except the installation
/// registry's append.
pub fn coinage_domain() -> DomainId {
	DomainId::new("coinage")
}

/// The domain of the installation registry's append, on Asset Hub.
pub fn registry_domain() -> DomainId {
	DomainId::new("coinage-registry")
}

/// What one record's transaction consumes and creates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Encode, Decode)]
pub struct RecordAssets {
	/// The assets it consumes.
	pub inputs: Vec<Asset>,
	/// The fresh assets it creates; never a peer's coin.
	pub outputs: Vec<Asset>,
}

/// Which inputs with a disclosure mark a registration may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
	/// None.
	Ordinary,
	/// A marked coin that is still in its account and moves to a fresh account.
	/// It is the only case that may take a coin whose secret was handed out.
	Reclaim,
}

/// Why a registration was refused. Nothing was written.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
	/// The asset is an input of a transaction that has not failed.
	#[error("the asset is already an input of another transaction")]
	InputTaken(Asset),
	/// The output is already recorded, or is a peer's coin.
	#[error("the output is not fresh")]
	OutputNotFresh(Asset),
	/// The input's secret may have been disclosed.
	#[error("the input's secret may have been disclosed")]
	Disclosed(Asset),
	/// The store failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// Checks every row of `records` and writes them all, or returns the first
/// failure and writes nothing.
///
/// Runs in the registration callback, inside the durability layer's
/// registration transaction, after the records are inserted; `records` pairs
/// each record with its assets in the order they were planned.
pub fn register(
	tx: &Transaction<'_>,
	domain: &DomainId,
	operation: &OpKey,
	admission: Admission,
	records: &[(DurableTxId, RecordAssets)],
) -> Result<(), RegisterError> {
	check_assets(tx, admission, records)?;
	for (record, assets) in records {
		insert_record(tx, *record, domain, operation)?;
		insert_assets(tx, *record, assets)?;
	}
	Ok(())
}

fn insert_record(
	tx: &Transaction<'_>,
	record: DurableTxId,
	domain: &DomainId,
	operation: &OpKey,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_record (record, domain, operation)
			VALUES (:record, :domain, :operation)
		"#,
		named_params! {
			":record": record.0,
			":domain": domain.as_str(),
			":operation": operation.encode(),
		},
	)?;
	Ok(())
}

fn insert_assets(
	tx: &Transaction<'_>,
	record: DurableTxId,
	assets: &RecordAssets,
) -> Result<(), DbError> {
	for input in &assets.inputs {
		tx.execute(
			r#"
				INSERT INTO coinage_input (asset, record)
				VALUES (:asset, :record)
			"#,
			named_params! { ":asset": input.encode(), ":record": record.0 },
		)?;
	}
	for output in &assets.outputs {
		tx.execute(
			r#"
				INSERT INTO coinage_output (asset, record)
				VALUES (:asset, :record)
			"#,
			named_params! { ":asset": output.encode(), ":record": record.0 },
		)?;
	}
	Ok(())
}

#[cfg(test)]
mod tests;
