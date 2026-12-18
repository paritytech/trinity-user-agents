//! [`NonceTracker`]: the nonces of the transactions this process submitted,
//! plain data with no IO.

use std::collections::HashMap;

use subxt::utils::{AccountId32, H256};

/// One signed transaction.
struct Signed {
	genesis: H256,
	account: [u8; 32],
	nonce: u64,
	/// The first block that can no longer include the transaction.
	death: u64,
	/// Whether it was submitted and the node has not dropped it since.
	submitted: bool,
}

/// The nonces of submitted transactions, which a runtime call at the best
/// block does not count while they wait in the node's pool. A transaction
/// counts from its submit until the node drops it or its era ends at a
/// finalized block.
#[derive(Default)]
pub struct NonceTracker {
	signed: HashMap<H256, Signed>,
}

impl NonceTracker {
	/// Records the transaction `hash`, signed for `account` on `genesis` with
	/// `nonce` and dead at block `death`. It counts once it is submitted.
	pub fn note_signed(
		&mut self,
		hash: H256,
		genesis: H256,
		account: &AccountId32,
		nonce: u64,
		death: u64,
	) {
		let signed = Signed { genesis, account: account.0, nonce, death, submitted: false };
		self.signed.entry(hash).or_insert(signed);
	}

	/// Sets whether the transaction `hash` counts: it does once submitted,
	/// and no longer once the node rejects or drops it.
	pub fn set_submitted(&mut self, hash: H256, submitted: bool) {
		if let Some(signed) = self.signed.get_mut(&hash) {
			signed.submitted = submitted;
		}
	}

	/// The higher of `on_chain`, the chain's own next nonce for `account`,
	/// and one past the highest nonce it submitted. Transactions on `genesis` that
	/// are dead at the finalized block `finalized` are forgotten first.
	pub fn next_nonce(
		&mut self,
		genesis: H256,
		account: &AccountId32,
		on_chain: u64,
		finalized: u64,
	) -> u64 {
		self.signed
			.retain(|_, signed| signed.genesis != genesis || signed.death > finalized);
		let submitted = self.signed.values().filter(|signed| {
			signed.submitted && signed.genesis == genesis && signed.account == account.0
		});
		submitted.map(|signed| signed.nonce + 1).fold(on_chain, u64::max)
	}
}

#[cfg(test)]
mod tests;
