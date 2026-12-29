//! Deletes the secrets of peer coins that nothing needs any more.

use crate::{
	coinage::{
		Asset, Snapshot,
		ledger::{delete_peer_secrets, stored_peer_claims},
		operation::OpKey,
	},
	store::{Db, DbError},
};

/// Deletes the stored secret of every claim that has ended for good. A newer claim of the
/// same coin has a secret of its own, which stays.
pub async fn delete_ended_claim_secrets(store: &Db, view: &Snapshot) -> Result<(), DbError> {
	let mut ended = store.read(stored_peer_claims).await?;
	ended.retain(|(claim, account)| has_claim_ended(claim, account, view));
	if ended.is_empty() {
		return Ok(());
	}
	store.write(move |tx| delete_peer_secrets(tx, &ended)).await
}

/// Whether the transaction of `claim` that takes the peer coin at `account` has a final
/// result. An import claims each coin in one transaction.
fn has_claim_ended(claim: &OpKey, account: &[u8; 32], view: &Snapshot) -> bool {
	let coin = Asset::PeerCoin(*account);
	let mut records = view.registrations().operation_records(claim);
	records.any(|facts| facts.assets.inputs.contains(&coin) && !facts.is_open())
}
