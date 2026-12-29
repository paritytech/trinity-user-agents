//! Gives each unload of a round a free token of its own.

use super::{
	BuildRound, ask_again,
	decision::{EndReason, end_transaction},
	planned::{PlannedBuild, PlannedUnload},
};
use crate::{
	coinage::{
		assembly::TokenHolder,
		ledger::ReadFailed,
		tokens::{TokenId, UnloadQuota},
	},
	durable::{DurableTxId, Preparation},
};

/// What became of the unloads of a round.
#[derive(Default)]
pub struct AssignedTokens {
	/// The unloads that got a token.
	pub paid: Vec<PlannedBuild>,
	/// The others, which end or wait.
	pub unpaid: Vec<(DurableTxId, Preparation)>,
}

impl BuildRound {
	/// Gives each of `unloads` a token, the lowest free slot of the current period first.
	///
	/// Every round reads the tokens again, because a token that is used cannot pay a second
	/// time, and another phone of the user can have used one. While the tokens cannot be
	/// read, every unload waits, also after its deadline.
	pub async fn assign_tokens(&self, unloads: Vec<PlannedUnload>) -> AssignedTokens {
		if unloads.is_empty() {
			return AssignedTokens::default();
		}
		let tracker = &self.deps.quota_tracker;
		let Ok(quota) = tracker.read_for_build(self.now, self.params()).await else {
			return leave_waiting(&unloads);
		};
		let Ok(holder) = self.find_token_holder(&quota).await else {
			return leave_waiting(&unloads);
		};
		let picked: Vec<TokenId> = match holder {
			Some(_) => quota.free_tokens(&self.view).take(unloads.len()).collect(),
			None => Vec::new(),
		};
		tracker.record_build(quota, &picked).await;
		self.pay_unloads(unloads, holder, picked)
	}

	/// The person who pays with the tokens of `quota`. None when no personhood ring holds
	/// them.
	async fn find_token_holder(
		&self,
		quota: &UnloadQuota,
	) -> Result<Option<TokenHolder>, ReadFailed> {
		let Some(collection) = quota.collection() else { return Ok(None) };
		let prover = self.deps.personhood.prover().await.ok_or(ReadFailed)?;
		TokenHolder::find(prover, collection).await.map_err(|error| {
			tracing::warn!(%error, "the personhood ring could not be read");
			ReadFailed
		})
	}

	/// Pays each of `unloads` with the next of the `picked` tokens of `holder`, as long as
	/// there are any.
	fn pay_unloads(
		&self,
		unloads: Vec<PlannedUnload>,
		holder: Option<TokenHolder>,
		picked: Vec<TokenId>,
	) -> AssignedTokens {
		let mut assigned = AssignedTokens::default();
		let mut tokens = picked.into_iter();
		for unload in unloads {
			match holder.clone().zip(tokens.next()) {
				Some((holder, token)) => assigned.paid.push(unload.pay_with_token(holder, token)),
				None => assigned.unpaid.push((unload.record, self.answer_without_token(&unload))),
			}
		}
		assigned
	}

	/// The answer for `unload` when no free token is left. The next tokens come with the
	/// next period. If its deadline has passed, whoever waited for the unload has given it
	/// up, so it must not land then.
	fn answer_without_token(&self, unload: &PlannedUnload) -> Preparation {
		if unload.wait_limit.has_passed(self.proven_time) {
			end_transaction(unload.record, EndReason::NoFreeToken, &self.view)
		} else {
			ask_again()
		}
	}
}

/// The result when nobody knows whether a token is free.
fn leave_waiting(unloads: &[PlannedUnload]) -> AssignedTokens {
	let unpaid = unloads.iter().map(|unload| (unload.record, ask_again())).collect();
	AssignedTokens { paid: Vec::new(), unpaid }
}
