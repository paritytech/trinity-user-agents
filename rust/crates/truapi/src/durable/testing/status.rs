//! [`set_status`]: puts a stored transaction into a status without a chain.

use futures::executor::block_on;
use rusqlite::named_params;

use crate::{durable::DurableTxId, store::Db};

/// Writes the status of the transaction `id`, by its name in the database, and why it
/// failed if it did. A success is recorded at block 1.
pub fn set_status(
	db: &Db,
	id: DurableTxId,
	status: &'static str,
	failure: Option<&'static str>,
) {
	let is_success = status.ends_with("SUCCESS");
	let update = r#"
		UPDATE durable_tx
		SET status = :status,
			failure_kind = :failure,
			success_number = :success_number,
			success_hash = :success_hash,
			tx_hash = :tx_hash
		WHERE id = :id
	"#;
	let written = db.write(move |tx| {
		tx.execute(
			update,
			named_params! {
				":status": status,
				":failure": failure,
				":success_number": is_success.then_some(1),
				":success_hash": is_success.then_some([1u8; 32]),
				":tx_hash": [id.0 as u8; 32],
				":id": id.0,
			},
		)?;
		Ok(())
	});
	block_on(written).expect("the status is written");
}
