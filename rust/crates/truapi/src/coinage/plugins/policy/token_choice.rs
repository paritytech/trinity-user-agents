//! Picks a free unload token for each unload of a batch.

use super::{
	build::{PlannedBuild, PlannedUnload},
	round::Round,
};
use crate::coinage::{
	assembly::TokenHolder, ledger::TokenId, plugins::PersonhoodSource, tokens::supply,
};

/// A free token, and the person who presents it.
struct FreeToken {
	holder: TokenHolder,
	token: TokenId,
}

/// What became of the unloads of a round. An unload is in neither list while the
/// free tokens are not known.
#[derive(Default)]
pub struct TokenAssignment {
	/// The unloads that got a token.
	pub paid: Vec<PlannedBuild>,
	/// The unloads that no free token was left for.
	pub without_token: Vec<PlannedUnload>,
}

/// Gives each of `unloads` a token of its own, the lowest free slot of the
/// current period first.
pub async fn assign_tokens(
	unloads: Vec<PlannedUnload>,
	round: &Round,
	personhood: &dyn PersonhoodSource,
) -> TokenAssignment {
	let mut assignment = TokenAssignment::default();
	if unloads.is_empty() {
		return assignment;
	}
	let Some(tokens) = read_free_tokens(round, personhood).await else { return assignment };
	let mut tokens = tokens.into_iter();
	for unload in unloads {
		match tokens.next() {
			Some(FreeToken { holder, token }) => {
				assignment.paid.push(unload.pay_with_token(holder, token));
			},
			None => assignment.without_token.push(unload),
		}
	}
	assignment
}

/// The free tokens of the current period, the lowest slot first. No sent or settled
/// record presents them, and the best block does not list them as used. The list is
/// empty when no ring holds the person. None when a read failed or the person's
/// keys are unavailable.
async fn read_free_tokens(
	round: &Round,
	personhood: &dyn PersonhoodSource,
) -> Option<Vec<FreeToken>> {
	let supply = supply(round.now, &round.view, round.params());
	let collection = supply.allowance?.collection;
	let holder = TokenHolder::find(personhood.prover().await?, collection).await;
	let holder = holder
		.inspect_err(|error| tracing::warn!(%error, "the person's ring could not be read"))
		.ok()?;
	let Some(holder) = holder else { return Some(Vec::new()) };
	let candidates: Vec<TokenId> = supply.free_tokens().collect();
	let unused = read_unused_tokens(round, &holder, candidates).await?;
	let tokens = unused.into_iter().map(|token| FreeToken { holder: holder.clone(), token });
	Some(tokens.collect())
}

/// The tokens of `candidates` that the best block does not list as used by
/// `holder`. None when the read failed.
async fn read_unused_tokens(
	round: &Round,
	holder: &TokenHolder,
	candidates: Vec<TokenId>,
) -> Option<Vec<TokenId>> {
	let identity = |token: &TokenId| Some((token.period, holder.token_alias(*token).ok()?));
	let identities: Vec<(u32, [u8; 32])> =
		candidates.iter().map(identity).collect::<Option<_>>()?;
	let best = round.heads.best.hash;
	let consumed = round.deps.people.tokens_consumed_at(best, &identities).await.ok()?;
	let unused = candidates.into_iter().zip(consumed).filter(|(_, is_consumed)| !is_consumed);
	Some(unused.map(|(token, _)| token).collect())
}
