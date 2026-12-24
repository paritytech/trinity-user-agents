use futures::executor::block_on;

use super::*;
use crate::store::{Db, open_memory_core_db};

fn load_or_create(db: &Db, fresh: InstallationId) -> InstallationId {
	block_on(db.write(move |tx| load_or_create_installation_id(tx, fresh))).unwrap()
}

/// All keys of the wallet are derived under the id, so a later start must get
/// the id of the first one.
#[test]
fn the_installation_id_is_created_once() {
	let db = open_memory_core_db();
	assert_eq!(block_on(db.read(stored_installation_id)).unwrap(), None);
	let first = InstallationId([1; 32]);
	assert_eq!(load_or_create(&db, first), first);
	assert_eq!(load_or_create(&db, InstallationId([2; 32])), first);
	assert_eq!(block_on(db.read(stored_installation_id)).unwrap(), Some(first));
}
