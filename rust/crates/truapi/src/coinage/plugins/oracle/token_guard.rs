//! Whether the token of a sent unload rules out that its dispatch failed.
//!
//! An unload whose dispatch failed looks as if it never reached a block: its
//! entries are not unloaded. Only its token is used up.

use std::collections::HashMap;

use subxt::utils::H256;

use crate::{
	coinage::{
		assembly::token_alias, ledger::TokenId, plugins::CoinageDeps, record_params::UnloadToken,
		registration::RecordFacts, tokens::token_period_number,
	},
	durable::DurableTxId,
};

/// For each unload of `records`, whether its token shows no failed dispatch at
/// the finalized block `finalized`. A token that cannot be checked shows
/// nothing, so the oracle claims nothing about its unload.
///
/// An imported unload has an unknown token, and is guarded by the oracle's rules
/// alone. They need an unspent entry at the finalized block, and the engine asks
/// only once the validity window has closed. If its dispatch failed, it is built
/// again with another token.
pub async fn read_token_guards(
	deps: &CoinageDeps,
	records: &[&RecordFacts],
	now: u64,
	finalized: H256,
) -> HashMap<DurableTxId, bool> {
	let mut guards = HashMap::new();
	let mut presented = Vec::new();
	for facts in records {
		let unload = facts.params().filter(|params| params.call.is_unload());
		match unload.map(|params| params.token) {
			Some(UnloadToken::Picked(token)) => presented.push((facts.record, token)),
			Some(UnloadToken::Unknown) => {
				guards.insert(facts.record, true);
			},
			Some(UnloadToken::NotPicked) => {
				guards.insert(facts.record, false);
			},
			None => {},
		}
	}
	guards.extend(read_presented_token_guards(deps, &presented, now, finalized).await);
	guards
}

/// Whether each token of `presented` is unused, by the record that presents it.
async fn read_presented_token_guards(
	deps: &CoinageDeps,
	presented: &[(DurableTxId, TokenId)],
	now: u64,
	finalized: H256,
) -> HashMap<DurableTxId, bool> {
	let unknown = presented.iter().map(|(record, _)| (*record, false)).collect();
	if presented.is_empty() {
		return unknown;
	}
	let tokens: Vec<TokenId> = presented.iter().map(|(_, token)| *token).collect();
	let Some(unused) = are_tokens_unused(deps, &tokens, now, finalized).await else {
		return unknown;
	};
	presented.iter().map(|(record, _)| *record).zip(unused).collect()
}

/// Whether each of `tokens` is recorded as unused in a period that the chain
/// still accepts. The chain forgets the tokens of older periods. None when a
/// read failed, or without the person's keys.
async fn are_tokens_unused(
	deps: &CoinageDeps,
	tokens: &[TokenId],
	now: u64,
	finalized: H256,
) -> Option<Vec<bool>> {
	let params = deps.running.state()?.params;
	let prover = deps.personhood.prover().await?;
	let grace = params.config().token_grace.as_secs();
	let oldest_period = token_period_number(now.saturating_sub(grace), &params);
	let identity = |token: &TokenId| Some((token.period, token_alias(&prover, *token).ok()?));
	let identities: Vec<(u32, [u8; 32])> = tokens.iter().map(identity).collect::<Option<_>>()?;
	let consumed = deps.people.tokens_consumed_at(finalized, &identities).await.ok()?;
	let is_unused =
		|(token, is_consumed): (&TokenId, bool)| token.period >= oldest_period && !is_consumed;
	Some(tokens.iter().zip(consumed).map(is_unused).collect())
}
