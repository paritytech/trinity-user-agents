//! When a payee's claim of a handed-out coin is final.

use std::collections::HashMap;

use super::ObservationRound;
use crate::{
	coinage::{
		Asset, Snapshot,
		assembly::AssetKeys,
		ledger::{CoinRead, Disclosure},
		registration::RecordFacts,
	},
	durable::DurableTxStatus,
};

impl ObservationRound<'_> {
	/// The handed-out coins that their payees have claimed for good, by the rule of both
	/// apps. `best_reads` are the coins of the best block.
	///
	/// A coin is claimed for good once a finalized block shows it gone that is not older than
	/// the coin. An older block says nothing, because the coin did not exist yet.
	pub async fn find_final_claims(
		&self,
		best_reads: &HashMap<Asset, CoinRead>,
		keys: &AssetKeys,
	) -> Vec<Asset> {
		let mut claimed = self.find_claim_candidates(best_reads);
		if claimed.is_empty() {
			return claimed;
		}
		let finalized_reads = self.read_coins_at(self.heads.finalized.hash, &claimed, keys).await;
		claimed.retain(|coin| {
			let read = finalized_reads.get(coin);
			read.is_some_and(|read| read.coin_on_chain().is_none())
		});
		claimed
	}

	/// The handed-out coins that are gone in the best block and not newer than the finalized
	/// one. They are claimed for good if the finalized block shows the same.
	fn find_claim_candidates(&self, best_reads: &HashMap<Asset, CoinRead>) -> Vec<Asset> {
		let gone = best_reads.iter().filter(|(_, read)| read.coin_on_chain().is_none());
		gone.map(|(coin, _)| *coin)
			.filter(|coin| awaits_final_claim(coin, &self.view))
			.filter(|coin| {
				let created_in = find_creation_block(coin, &self.view);
				created_in.is_some_and(|block| block <= self.heads.finalized.number)
			})
			.collect()
	}
}

/// Whether the secret of `coin` was handed out and nobody is known to have taken the coin
/// for good. While a transaction of this layer takes it back, the coin can be gone because of
/// that.
fn awaits_final_claim(coin: &Asset, view: &Snapshot) -> bool {
	view.disclosure(coin) == Some(Disclosure::Committed { claimed_at: None }) &&
		view.registrations().consumers(coin).all(RecordFacts::has_failed)
}

/// The number of the block that created `coin`, once that is final. When that block is not
/// known, it is the best block that first showed the coin. None for a coin that may still
/// have to arrive.
fn find_creation_block(coin: &Asset, view: &Snapshot) -> Option<u64> {
	let first_seen = view.coin_observation(coin).and_then(|observation| observation.first_seen);
	let first_seen = first_seen.map(|first| first.block);
	match view.registrations().creator(coin).map(|creator| creator.state.status) {
		Some(DurableTxStatus::FinalizedSuccess { at: Some(block) }) => Some(block.number),
		Some(DurableTxStatus::FinalizedSuccess { at: None }) | None => first_seen,
		Some(
			DurableTxStatus::PendingSubmission |
			DurableTxStatus::Pending |
			DurableTxStatus::PendingSuccess { .. } |
			DurableTxStatus::Failure(_),
		) => None,
	}
}
