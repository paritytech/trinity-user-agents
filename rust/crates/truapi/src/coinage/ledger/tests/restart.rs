//! What the ledger reads back after the app was closed and opened again.

use std::collections::HashMap;

use rusqlite::Connection;

use super::*;
use crate::{
	coinage::{
		operation::{OpKind, OperationEnd, begin, record_end},
		queries::rows,
		testing::stack_run,
	},
	store::{core_db_config, open_temporary_core_db},
};

/// A core database in a file, so that it can be closed and opened again.
struct App {
	directory: tempfile::TempDir,
	db: Db,
}

impl App {
	fn open() -> Self {
		let (directory, db) = open_temporary_core_db();
		Self { directory, db }
	}

	fn restart(self) -> Self {
		block_on(self.db.close()).unwrap();
		let db = block_on(Db::open(core_db_config(self.directory.path()))).unwrap();
		Self { db, ..self }
	}

	fn write(&self, write: impl FnOnce(&Transaction<'_>) -> Result<(), DbError> + Send + 'static) {
		block_on(self.db.write(write)).unwrap();
	}
}

fn coin(index: u32) -> Asset {
	Asset::Coin { purse: PurseId::MAIN, installation: INSTALLATION, index }
}

fn entry(index: u32) -> Asset {
	Asset::Entry { purse: PurseId::MAIN, installation: INSTALLATION, index }
}

#[test]
fn a_policy_the_user_has_chosen_is_still_there() {
	let app = App::open();
	app.write(|tx| set_policy(tx, &balanced()));
	assert_eq!(view(&app.restart().db).policy(), &balanced());
}

#[test]
fn a_purse_keeps_its_fields_in_each_state() {
	let app = App::open();
	app.write(|tx| {
		for name in ["open", "deleting", "closed"] {
			create_purse(tx, name.into(), name.as_bytes().to_vec(), 7)?;
		}
		begin_delete(tx, PurseId(1), PurseId(0)).expect("both purses are open");
		begin_delete(tx, PurseId(2), PurseId::MAIN).expect("both purses are open");
		close_purse(tx, PurseId(2))
	});
	let main_purse = view(&app.db).purse(PurseId::MAIN).cloned();

	let restarted = view(&app.restart().db);

	let purse = |id, name: &str, state| PurseRecord {
		id: PurseId(id),
		name: name.into(),
		created: 7,
		tag: name.as_bytes().to_vec(),
		state,
	};
	let product_purses: Vec<_> =
		restarted.purses().filter(|purse| purse.id != PurseId::MAIN).cloned().collect();
	let expected = [
		purse(0, "open", PurseState::Open),
		purse(1, "deleting", PurseState::Deleting { drain_into: PurseId(0) }),
		purse(2, "closed", PurseState::Closed { drained_into: PurseId::MAIN }),
	];
	assert_eq!(product_purses, expected);
	assert_eq!(restarted.purse(PurseId::MAIN).cloned(), main_purse);
}

#[test]
fn a_coin_keeps_what_the_chain_showed() {
	let app = App::open();
	let locked = CoinOnChain { exponent: exponent(5), age: 6, locked_until: Some(7) };
	let values = [
		(coin(0), CoinRead::Absent),
		(coin(1), coin_read(3)),
		(coin(2), CoinRead::Present(locked)),
		(Asset::PeerCoin([8; 32]), CoinRead::OtherInstance),
	];
	let coins = values.iter().map(|(coin, read)| (*coin, Ok(*read))).collect();
	let reads = observed_at_block_two(coins, HashMap::new());
	app.write(move |tx| record_observations(tx, &reads, 100, PAGE_SIZE));

	let restarted = view(&app.restart().db);

	for (coin, value) in values {
		let is_shown = matches!(value, CoinRead::Present(_));
		let first_seen = is_shown.then_some(FirstSeen { block: 2, at: 100 });
		let expected = Observation { value, observed: Observed::UpToDate, first_seen };
		assert_eq!(restarted.coin_observation(&coin), Some(&expected));
	}
}

#[test]
fn an_entry_keeps_what_the_chain_showed() {
	let app = App::open();
	let closed_ring = EntryOnChain {
		ring: 1,
		revision: 2,
		page: 3,
		position: 4,
		members: 900,
		included: 800,
		closed: true,
		expires_at: Some(5),
		locked_until: Some(6),
		unloaded: Some(7),
	};
	let open_ring = EntryOnChain {
		closed: false,
		expires_at: None,
		locked_until: None,
		unloaded: None,
		..closed_ring
	};
	let values = [
		(entry(0), EntryRead::Absent),
		(entry(1), EntryRead::Onboarding),
		(entry(2), EntryRead::Suspended),
		(entry(3), EntryRead::Unloaded(closed_ring)),
		(entry(4), EntryRead::Included(closed_ring)),
		(entry(5), EntryRead::Included(open_ring)),
	];
	let entries = values.iter().map(|(entry, read)| (*entry, Ok(*read))).collect();
	let reads = observed_at_block_two(HashMap::new(), entries);
	app.write(move |tx| record_observations(tx, &reads, 100, PAGE_SIZE));

	let restarted = view(&app.restart().db);

	for (entry, value) in values {
		let is_shown = value != EntryRead::Absent;
		let first_seen = is_shown.then_some(FirstSeen { block: 2, at: 100 });
		let observation = Observation { value, observed: Observed::UpToDate, first_seen };
		let included_at = matches!(value, EntryRead::Included(_)).then_some(100);
		let expected = EntryObservation { observation, included_at };
		assert_eq!(restarted.entry_observation(&entry), Some(&expected));
	}
}

fn observed_at_block_two(
	coins: HashMap<Asset, Result<CoinRead, ReadFailed>>,
	entries: HashMap<Asset, Result<EntryRead, ReadFailed>>,
) -> BlockReads {
	BlockReads { at: block(2), finalized: 1, run: stack_run(), coins, entries }
}

/// The names are written out here, because a renamed variant would still read back
/// what it wrote itself, but not what an older version of the app stored.
#[test]
fn an_operation_keeps_its_kind_and_its_end() {
	let app = App::open();
	let key = |id| OpKey { scope: b"product".to_vec(), id: [id; 32] };
	let kinds = [
		(OpKind::Rebalance, "REBALANCE"),
		(OpKind::Delete, "DELETE"),
		(OpKind::TopUp, "TOP_UP"),
		(OpKind::Offload, "OFFLOAD"),
		(OpKind::Export, "EXPORT"),
		(OpKind::Reclaim, "RECLAIM"),
		(OpKind::Import, "IMPORT"),
		(OpKind::Reconstruct, "RECONSTRUCT"),
		(OpKind::Rescue, "RESCUE"),
		(OpKind::Recycle, "RECYCLE"),
		(OpKind::RegisterInstallation, "REGISTER_INSTALLATION"),
	];
	let ends = [OperationEnd::Done, OperationEnd::Failed, OperationEnd::Cancelled];
	app.write(move |tx| {
		for (id, (kind, _)) in (0..).zip(kinds) {
			begin(tx, &key(id), kind, b"arguments").expect("the key is new");
		}
		for (id, end) in (0..).zip(ends) {
			record_end(tx, &key(id), end)?;
		}
		Ok(())
	});

	let app = app.restart();
	let restarted = view(&app.db);

	let stored_names: Vec<String> = block_on(app.db.read(read_kind_names)).unwrap();
	assert_eq!(stored_names, kinds.map(|(_, name)| name));
	for (id, (kind, _)) in (0..).zip(kinds) {
		assert_eq!(restarted.operation(&key(id)).map(|operation| operation.kind), Some(kind));
	}
	for (id, end) in (0..).zip(ends) {
		assert_eq!(restarted.operation(&key(id)).and_then(|operation| operation.end), Some(end));
	}
	assert_eq!(restarted.operation(&key(3)).and_then(|operation| operation.end), None);
}

/// The kind of each stored operation as the database holds it, by the operation's id.
fn read_kind_names(conn: &Connection) -> Result<Vec<String>, DbError> {
	let query = r#"
		SELECT kind
		FROM coinage_operation
		ORDER BY id
	"#;
	rows(conn, query, |row| row.get(0))
}
