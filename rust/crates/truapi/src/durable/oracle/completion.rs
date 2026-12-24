//! [`CompletionOracle`]: what a domain tells a recovery pass about its
//! transactions.

use crate::{
	chain::Heads,
	chain_runtime::RuntimeFailure,
	durable::model::{DurableTxEntry, HeadKind},
};

/// A domain's answer to the questions the completion ladder asks of it.
///
/// No answer ever becomes a verdict by being absent: a transaction neither
/// proven completed nor proven not completed falls through to the
/// block-body search.
#[async_trait::async_trait]
pub trait CompletionOracle: Send + Sync {
	/// Every chain read the pass needs, for every transaction in it, at
	/// `heads`. The scope does not read the chain, so the reads are batched.
	/// An error leaves the domain undecided until the next pass.
	///
	/// A pass calls this once per domain with the domain's undecided
	/// transactions that no watch follows. An oracle whose answers depend on
	/// other transactions of its domain resolves those dependencies among
	/// `transactions` within this call; a dependency proven only later in the
	/// pass, by the block search, or followed by a watch, counts on a later
	/// pass.
	async fn open_pass(
		&self,
		transactions: &[DurableTxEntry],
		heads: &Heads,
	) -> Result<Box<dyn PassScope>, RuntimeFailure>;
}

/// What a domain proved about its transactions for one pass.
pub trait PassScope: Send + Sync {
	/// Whether `tx` took effect at `head`.
	///
	/// The ladder asks this at both heads. A yes at the finalized head
	/// finalizes the transaction. A yes at the best head marks it succeeded
	/// until a reorg undoes it.
	fn proven_completed(&self, tx: &DurableTxEntry, head: HeadKind) -> bool;

	/// Whether `tx` has not taken effect at `head` and cannot have taken
	/// effect and been undone since.
	///
	/// The ladder asks this at the best head while the transaction can still
	/// be included, and there a yes skips the block search for this pass. It
	/// asks at the finalized head once no later block can include the
	/// transaction, and there a yes fails the transaction for good.
	fn proven_not_completed(&self, _tx: &DurableTxEntry, _head: HeadKind) -> bool {
		false
	}

	/// Whether no block after `head` can include `tx`, for example because
	/// the nonce it signed is used up.
	///
	/// The ladder asks this at the finalized head before the transaction's
	/// era ends. A yes fails the transaction early, once the block search has
	/// not found it in any block up to that head. The implementation does not
	/// need to know whether `tx` was included at or before `head`. The caller
	/// checks that with the block search.
	fn proven_unincludable(&self, _tx: &DurableTxEntry, _head: HeadKind) -> bool {
		false
	}
}
