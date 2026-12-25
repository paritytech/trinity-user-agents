//! When a payee's claim of a handed-out coin is final.

use std::collections::HashMap;

use super::round::Round;
use crate::{
	coinage::{
		Asset, Snapshot,
		assembly::AssetKeys,
		ledger::{CoinRead, Mark, ReadOutcome, Subject},
		registration::RecordFacts,
	},
	durable::DurableTxStatus,
};

impl Round<'_> {
	/// The handed-out coins that their payees have claimed for good, by the rule of
	/// both shipped wallets. `reads` are those of the best block.
	///
	/// The transaction that creates the coin has succeeded finally, and a finalized
	/// block that is not older shows no coin. An older block says nothing, because it
	/// is from before the coin existed.
	pub async fn find_final_claims(
		&self,
		reads: &HashMap<Asset, ReadOutcome>,
		keys: &AssetKeys,
	) -> Vec<Asset> {
		if self.is_node_behind {
			return Vec::new();
		}
		let finalized = self.heads.finalized;
		let handed_out = self.view.all_assets().map(|record| record.asset);
		let mut claimed: Vec<Asset> = handed_out
			.filter(|coin| shows_no_coin(reads.get(coin)))
			.filter(|coin| awaits_final_claim(coin, &self.view))
			.filter(|coin| exists_since(coin, &self.view).is_some_and(|at| at <= finalized.number))
			.collect();
		if !claimed.is_empty() {
			let reads = self.reader(finalized.hash, keys).read(&claimed, &self.view).await;
			claimed.retain(|coin| shows_no_coin(reads.get(coin)));
		}
		claimed
	}
}

/// Whether `read` shows the account of a coin without that coin. A failed read
/// does not.
fn shows_no_coin(read: Option<&ReadOutcome>) -> bool {
	matches!(read, Some(ReadOutcome::Coin(CoinRead::Absent | CoinRead::OtherInstance)))
}

/// Whether the secret of `coin` was handed out and nobody is known to have taken
/// the coin for good. While a transaction of this layer takes it back, the coin
/// can be gone because of that.
fn awaits_final_claim(coin: &Asset, view: &Snapshot) -> bool {
	view.mark(coin) == Some(Mark::Committed) &&
		view.claimed_at(coin).is_none() &&
		view.registrations().consumers(coin).all(RecordFacts::has_failed)
}

/// The block that `coin` has existed since, once that is final. When the block of
/// its creating transaction is not known, it is the best block that first showed
/// the coin. None for a coin that may still have to arrive.
fn exists_since(coin: &Asset, view: &Snapshot) -> Option<u64> {
	let observation = view.observation(&Subject::Asset(*coin));
	let first_seen = observation.and_then(|observation| observation.first_seen);
	let first_seen = first_seen.map(|first| u64::from(first.block));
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
