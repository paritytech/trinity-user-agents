//! The denomination of the coin that a claim creates.
//!
//! An import registers its claims also before a block has shown the peer's
//! coins. The output of such a claim then holds the smallest denomination,
//! until a block shows what the coin is worth (B1).

use std::collections::HashMap;

use super::round::Round;
use crate::coinage::{
	Asset, Exponent, Snapshot,
	ledger::{CoinRead, ReadOutcome, Subject},
};

impl Round<'_> {
	/// The outputs whose denomination is not the one of the peer coin that their
	/// claim takes, with the right one. None on a node that is behind, because its
	/// reads are not stored either.
	pub fn find_corrected_import_outputs(
		&self,
		reads: &HashMap<Asset, ReadOutcome>,
	) -> Vec<(Asset, Exponent)> {
		if self.is_node_behind {
			return Vec::new();
		}
		let mut corrected = Vec::new();
		for (asset, read) in reads {
			if let (Asset::PeerCoin(_), ReadOutcome::Coin(CoinRead::Present(coin))) = (asset, read)
			{
				let outputs = find_outputs_of_other_value(asset, coin.exponent, &self.view);
				corrected.extend(outputs.into_iter().map(|output| (output, coin.exponent)));
			}
		}
		corrected
	}
}

/// The outputs of the open claims of `peer_coin` that no block has shown and that
/// hold another denomination than `exponent`.
fn find_outputs_of_other_value(
	peer_coin: &Asset,
	exponent: Exponent,
	view: &Snapshot,
) -> Vec<Asset> {
	let was_seen = |output: &Asset| {
		let observation = view.observation(&Subject::Asset(*output));
		observation.is_some_and(|observation| observation.first_seen.is_some())
	};
	let is_other =
		|output: &Asset| view.asset(output).is_some_and(|record| record.exponent != exponent);
	let claims = view.registrations().consumers(peer_coin).filter(|claim| !claim.has_failed());
	claims
		.flat_map(|claim| &claim.assets.outputs)
		.filter(|output| is_other(output) && !was_seen(output))
		.copied()
		.collect()
}
