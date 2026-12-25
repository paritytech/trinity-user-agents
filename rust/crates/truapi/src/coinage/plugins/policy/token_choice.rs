//! Picks a free unload token for each unload of a batch.

use super::{
	build::{PlannedBuild, PlannedUnload},
	round::Round,
};
use crate::coinage::{
	assembly::TokenHolder, ledger::TokenId, plugins::PersonhoodSource, tokens::supply,
};

/// The tokens that unloads of one round can present, and who holds them.
struct FreeTokens {
	holder: TokenHolder,
	/// The lowest slot first.
	tokens: Vec<TokenId>,
}

/// Gives each of `unloads` a token of its own, the lowest free slot of the
/// current period first. The unloads that no token is left for are missing from
/// the result, and so are all of them while the tokens cannot be read.
pub async fn assign_tokens(
	unloads: Vec<PlannedUnload>,
	round: &Round,
	personhood: &dyn PersonhoodSource,
) -> Vec<PlannedBuild> {
	if unloads.is_empty() {
		return Vec::new();
	}
	let Some(FreeTokens { holder, tokens }) = read_free_tokens(round, personhood).await else {
		return Vec::new();
	};
	let paid = unloads.into_iter().zip(tokens);
	paid.map(|(unload, token)| unload.pay_with_token(holder.clone(), token))
		.collect()
}

/// The free tokens of the current period: those that no sent or settled record
/// presents, and that the best block does not list as used. None when that is
/// not known, or while the person is in no ring.
async fn read_free_tokens(round: &Round, personhood: &dyn PersonhoodSource) -> Option<FreeTokens> {
	let supply = supply(round.now, &round.view, round.params());
	let collection = supply.allowance?.collection;
	let holder = TokenHolder::find(personhood.prover().await?, collection).await;
	let holder = holder
		.inspect_err(|error| tracing::warn!(%error, "the person's ring could not be read"))
		.ok()??;
	let candidates: Vec<TokenId> = supply.free_tokens().collect();
	let identity = |token: &TokenId| Some((token.period, holder.token_alias(*token).ok()?));
	let identities: Vec<(u32, [u8; 32])> =
		candidates.iter().map(identity).collect::<Option<_>>()?;
	let best = round.heads.best.hash;
	let consumed = round.deps.people.tokens_consumed_at(best, &identities).await.ok()?;
	let unused = candidates.into_iter().zip(consumed).filter(|(_, is_consumed)| !is_consumed);
	Some(FreeTokens { holder, tokens: unused.map(|(token, _)| token).collect() })
}
