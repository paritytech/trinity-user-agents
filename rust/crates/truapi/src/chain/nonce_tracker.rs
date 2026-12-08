//! [`NonceTracker`]: the nonces of extrinsics the core signed and has not yet
//! seen settle, plain data with no IO.
//!
//! A runtime call at the best block does not count a transaction still in the
//! node's pool, so two extrinsics built in a row would share a nonce. The
//! tracker holds each signed extrinsic as built, moves it to live once it is
//! submitted, and gives the next nonce no live extrinsic holds. A built
//! extrinsic never moves the next nonce, so one that is never submitted leaves
//! no gap. Neither does a submitted one the node may not hold: it stays
//! tracked as uncertain, and holds its nonce again if it is submitted again.

use std::collections::HashMap;

use subxt::utils::{AccountId32, H256};

/// One signed extrinsic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
	hash: H256,
	nonce: u64,
	/// The first block that can no longer include the extrinsic.
	death: u64,
}

/// The signed extrinsics of one account on one chain.
#[derive(Default)]
struct AccountEntries {
	/// Signed and not submitted.
	built: Vec<Entry>,
	/// Submitted, and in the node's pool as far as its answers say.
	live: Vec<Entry>,
	/// Submitted, with no word since on whether the node holds it.
	uncertain: Vec<Entry>,
}

impl AccountEntries {
	fn is_empty(&self) -> bool {
		self.built.is_empty() && self.live.is_empty() && self.uncertain.is_empty()
	}

	fn every_list(&mut self) -> [&mut Vec<Entry>; 3] {
		[&mut self.built, &mut self.live, &mut self.uncertain]
	}
}

/// The built, live and uncertain extrinsics of every account, by genesis hash
/// and account. It knows only the submissions of this process.
#[derive(Default)]
pub struct NonceTracker {
	accounts: HashMap<(H256, [u8; 32]), AccountEntries>,
}

impl NonceTracker {
	/// Records an extrinsic signed for `account` with `nonce`, which dies at
	/// block `death`.
	pub fn note_built(
		&mut self,
		genesis: H256,
		account: &AccountId32,
		nonce: u64,
		hash: H256,
		death: u64,
	) {
		let entries = self.accounts.entry((genesis, account.0)).or_default();
		let known = entries
			.every_list()
			.iter()
			.any(|list| list.iter().any(|entry| entry.hash == hash));
		if !known {
			entries.built.push(Entry { hash, nonce, death });
		}
	}

	/// Moves the built or uncertain extrinsic `hash` to live, as it is
	/// submitted. One that is already live, or that was never built here,
	/// changes nothing.
	pub fn note_submitted(&mut self, genesis: H256, hash: H256) {
		for entries in self.entries_on(genesis) {
			let AccountEntries { built, live, uncertain } = entries;
			for waiting in [built, uncertain] {
				if let Some(position) = waiting.iter().position(|entry| entry.hash == hash) {
					live.push(waiting.remove(position));
				}
			}
		}
	}

	/// Moves the live extrinsic `hash` to uncertain, as when its submit or
	/// its watch failed without the node's verdict. It no longer holds its
	/// nonce, since nothing says the node has it.
	pub fn note_uncertain(&mut self, genesis: H256, hash: H256) {
		for entries in self.entries_on(genesis) {
			if let Some(position) = entries.live.iter().position(|entry| entry.hash == hash) {
				let entry = entries.live.remove(position);
				entries.uncertain.push(entry);
			}
		}
	}

	/// Forgets the extrinsic `hash`, which the node has refused or dropped.
	pub fn forget(&mut self, genesis: H256, hash: H256) {
		for entries in self.entries_on(genesis) {
			for list in entries.every_list() {
				list.retain(|entry| entry.hash != hash);
			}
		}
		self.accounts.retain(|_, entries| !entries.is_empty());
	}

	/// The nonce `account`'s next extrinsic takes: the lowest at or above
	/// `on_chain`, the chain's own next nonce, that no live extrinsic holds.
	/// Every extrinsic of the chain whose era has died at the finalized block
	/// `finalized` is forgotten first.
	pub fn next_nonce(
		&mut self,
		genesis: H256,
		account: &AccountId32,
		on_chain: u64,
		finalized: u64,
	) -> u64 {
		self.prune(genesis, finalized);
		let Some(entries) = self.accounts.get(&(genesis, account.0)) else { return on_chain };
		let mut nonce = on_chain;
		while entries.live.iter().any(|entry| entry.nonce == nonce) {
			nonce += 1;
		}
		nonce
	}

	/// Forgets every extrinsic on `genesis` that dies at or before the
	/// finalized block `finalized`.
	fn prune(&mut self, genesis: H256, finalized: u64) {
		for entries in self.entries_on(genesis) {
			for list in entries.every_list() {
				list.retain(|entry| entry.death > finalized);
			}
		}
		self.accounts.retain(|_, entries| !entries.is_empty());
	}

	fn entries_on(&mut self, genesis: H256) -> impl Iterator<Item = &mut AccountEntries> {
		self.accounts
			.iter_mut()
			.filter(move |((chain, _), _)| *chain == genesis)
			.map(|(_, entries)| entries)
	}
}

#[cfg(test)]
mod tests;
