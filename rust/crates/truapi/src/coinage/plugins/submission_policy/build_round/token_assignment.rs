//! Gives each unload of a round a free token of its own.

use super::{
	BuildRound,
	decision::{EndReason, end_transaction},
	planned::{PlannedBuild, PlannedUnload},
};
use crate::{
	coinage::{assembly::TokenHolder, ledger::ReadFailed, tokens::TokenId},
	durable::{DurableTxId, Preparation},
	runtime::personhood::PersonhoodRing,
	time::within,
};

/// What became of the unloads of a round.
#[derive(Default)]
pub struct AssignedTokens {
	/// The unloads that got a token.
	pub paid: Vec<PlannedBuild>,
	/// The others, which end or wait.
	pub unpaid: Vec<(DurableTxId, Preparation)>,
}

/// A free token, and the person who can prove to hold it.
struct HeldToken {
	holder: TokenHolder,
	token: TokenId,
}

impl BuildRound {
	/// Gives each of `unloads` a token, the lowest free slot of the current period first.
	///
	/// Every round reads the tokens again, because a token that is used cannot pay a second
	/// time, and another phone of the user can have used one. While the tokens cannot be
	/// read, every unload waits, also after its deadline. The other transactions of the round
	/// wait for this answer, so it has a time limit.
	pub async fn assign_tokens(&self, unloads: Vec<PlannedUnload>) -> AssignedTokens {
		if unloads.is_empty() {
			return AssignedTokens::default();
		}
		match within(self.token_read_limit, self.pick_tokens(unloads.len())).await {
			Some(Ok(picked)) => self.pay_unloads(unloads, picked),
			Some(Err(ReadFailed)) => leave_waiting(&unloads),
			None => {
				tracing::warn!("the read of the unload tokens took too long");
				leave_waiting(&unloads)
			},
		}
	}

	/// At most `count` free tokens, which are none when no personhood ring holds the user.
	async fn pick_tokens(&self, count: usize) -> Result<Vec<HeldToken>, ReadFailed> {
		let tracker = &self.deps.quota_tracker;
		let quota = tracker.read_for_build(self.heads.best, self.now, self.params()).await?;
		let tokens: Vec<TokenId> = quota.free_tokens(&self.view).take(count).collect();
		let held_tokens = match quota.ring() {
			Some(ring) if !tokens.is_empty() => {
				let holder = self.read_token_holder(ring).await?;
				let held = |token: &TokenId| HeldToken { holder: holder.clone(), token: *token };
				tokens.iter().map(held).collect()
			},
			// Only the proof of a token needs the ring, so it is not read without one.
			Some(_) | None => Vec::new(),
		};
		tracker.record_build(quota, &tokens);
		Ok(held_tokens)
	}

	/// The user in `ring`, whose keys the proofs of the tokens are made over.
	async fn read_token_holder(&self, ring: PersonhoodRing) -> Result<TokenHolder, ReadFailed> {
		let prover = self.deps.personhood.prover().await.ok_or(ReadFailed)?;
		let best = self.heads.best.hash;
		let ring = self.deps.chain.read_personhood_ring(best, ring).await.map_err(|error| {
			tracing::warn!(%error, "the personhood ring could not be read");
			ReadFailed
		})?;
		Ok(TokenHolder::in_ring(prover, ring))
	}

	/// Pays each of `unloads` with the next of the `picked` tokens, as long as there are any.
	fn pay_unloads(&self, unloads: Vec<PlannedUnload>, picked: Vec<HeldToken>) -> AssignedTokens {
		let mut assigned = AssignedTokens::default();
		let mut tokens = picked.into_iter();
		for unload in unloads {
			match tokens.next() {
				Some(HeldToken { holder, token }) => {
					assigned.paid.push(unload.pay_with_token(holder, token));
				},
				None => assigned.unpaid.push(self.answer_without_token(&unload)),
			}
		}
		assigned
	}

	/// The answer for `unload` when no free token is left. The next tokens come with the
	/// next period. If its deadline has passed, whoever waited for the unload has given it
	/// up, so it must not land then.
	fn answer_without_token(&self, unload: &PlannedUnload) -> (DurableTxId, Preparation) {
		let answer = if unload.wait_limit.has_passed(self.proven_time) {
			end_transaction(unload.record, EndReason::NoFreeToken, &self.view)
		} else {
			Preparation::ask_again()
		};
		(unload.record, answer)
	}
}

/// The result when nobody knows whether a token is free.
fn leave_waiting(unloads: &[PlannedUnload]) -> AssignedTokens {
	let unpaid = unloads.iter().map(|unload| (unload.record, Preparation::ask_again())).collect();
	AssignedTokens { paid: Vec::new(), unpaid }
}
