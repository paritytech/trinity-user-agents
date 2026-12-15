use rusqlite::Connection;

use crate::store::core_migrations;

/// A transaction given up before the update has no reason recorded, so its
/// domain reports it without one instead of misreading missing bytes.
#[test]
fn existing_failures_have_no_give_up_reason() {
	let mut connection = Connection::open_in_memory().unwrap();
	core_migrations().to_version(&mut connection, 21).unwrap();
	connection
		.execute_batch(
			"INSERT INTO durable_tx (domain, status, failure_kind, policy_params)
			VALUES ('nft', 'FAILURE', 'ABANDONED', X'00');",
		)
		.unwrap();

	core_migrations().to_latest(&mut connection).unwrap();
	let reason: Option<Vec<u8>> = connection
		.query_row("SELECT give_up_reason FROM durable_tx", [], |row| row.get(0))
		.unwrap();

	assert_eq!(reason, None);
}
