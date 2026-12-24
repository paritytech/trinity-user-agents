//! Schema version 21: the durable transactions products name, each by its
//! group and key.

use rusqlite_migration::M;

/// Creates `product_durable_tx`, which names each ledger row a product
/// registered.
///
/// A product's group can span chains, and so domains, so this table holds
/// the group and the ledger rows carry none.
pub fn create_product_durable_tx() -> M<'static> {
	M::up(
		"CREATE TABLE product_durable_tx (
			product TEXT NOT NULL,
			group_id TEXT NOT NULL,
			key TEXT NOT NULL,
			tx INTEGER NOT NULL UNIQUE REFERENCES durable_tx(id),
			PRIMARY KEY (product, group_id, key)
		);",
	)
}
