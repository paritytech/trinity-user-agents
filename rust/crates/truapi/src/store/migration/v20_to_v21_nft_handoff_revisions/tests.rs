use rusqlite::Connection;

use crate::store::core_migrations;

/// A handoff recorded before the update names no revision, so a reclaim of
/// it cannot mistake missing data for a revision the NFT moved past.
#[test]
fn existing_handoffs_have_no_revision_recorded() {
	let mut connection = Connection::open_in_memory().unwrap();
	core_migrations().to_version(&mut connection, 20).unwrap();
	connection
		.execute_batch(
			"INSERT INTO nft_purse (id, name, tag) VALUES (0, 'tickets', X'');
			INSERT INTO nft_item (key, purse, installation, idx) VALUES (zeroblob(32), 0, zeroblob(32), 0);
			INSERT INTO nft_consumption (key, kind, handoff_tag) VALUES (zeroblob(32), 'HANDOFF', X'01');",
		)
		.unwrap();

	core_migrations().to_latest(&mut connection).unwrap();
	let read_column = |column: &str| -> Option<i64> {
		let query = format!("SELECT {column} FROM nft_consumption");
		connection.query_row(&query, [], |row| row.get(0)).unwrap()
	};

	assert_eq!(read_column("instance"), None);
	assert_eq!(read_column("state_nonce"), None);
}
