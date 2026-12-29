//! The decision about a waiting split, transfer or recycling. It spends one coin, whose
//! key signs it.

use super::{
	super::retries::retry_for_attempt,
	BuildRound, WaitLimit,
	decision::{Decision, EndReason},
	inputs::decide_unusable_inputs,
	planned::{Authorization, PlannedBuild},
};
use crate::coinage::{
	Asset, CoinSecret,
	assembly::Transaction,
	input_state::coin_input_state,
	ledger::{self, AssetRecord, CoinOnChain, CoinRead},
	plugins::CoinageWaitTag,
	record_params::RecordParams,
	registration::RecordFacts,
};

impl BuildRound {
	/// What happens to the waiting coin spend `facts`. It is built once its coin can be
	/// spent and, for an export, the caller has committed it.
	pub async fn decide_coin_spend(&self, facts: &RecordFacts, params: RecordParams) -> Decision {
		let Some(coin) = facts.assets.inputs.first() else {
			return Decision::End(EndReason::NoInput);
		};
		let limit = self.find_wait_limit(params.retry(), facts);
		let read = self.read_coin(coin, limit).await;
		let state = coin_input_state(coin, read.as_ref(), self.now);
		if let Some(decision) = decide_unusable_inputs(&[(*coin, state)], limit, self.proven_time) {
			return decision;
		}
		if self.awaits_commit(facts) {
			return Decision::wait_for(CoinageWaitTag::Commit(facts.operation.clone()));
		}
		let Some(CoinRead::Present(on_chain)) = read else { return Decision::ask_again() };
		let params = params.with_retry(retry_for_attempt(params.retry(), limit, self.now));
		match self.plan_coin_spend(facts, params, coin, on_chain).await {
			Ok(planned) => Decision::Build(Box::new(planned)),
			Err(decision) => decision,
		}
	}

	/// What the chain shows at the account of `coin`. None when no read has returned.
	///
	/// Until the deadline the stored observation is enough. After it the best block is read
	/// now, because the observation can be from before the app was closed.
	async fn read_coin(&self, coin: &Asset, limit: WaitLimit) -> Option<CoinRead> {
		if !limit.has_passed(self.proven_time) {
			return self.view.coin_observation(coin).map(|observation| observation.value);
		}
		let found = self.best_block_reader().read_coins(&[*coin]).await;
		found.get(coin).map(|found| CoinRead::from_chain_data(*found, self.params()))
	}

	/// The build of `facts`, whose `coin` the chain shows as `on_chain`, or what happens to
	/// it when something is missing for that.
	async fn plan_coin_spend(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
		coin: &Asset,
		on_chain: CoinOnChain,
	) -> Result<PlannedBuild, Decision> {
		let secret = self.find_coin_secret(facts, coin).await?;
		let outputs = match self.find_outputs(facts) {
			Some(outputs) => outputs,
			None => self.store_claimed_denomination(facts, coin, on_chain).await?,
		};
		let tx = Transaction { call: params.call(), inputs: vec![*coin], outputs };
		let authorization = Authorization::Coin(secret);
		Ok(PlannedBuild { record: facts.record, tx, params, authorization })
	}

	/// The secret that signs for `coin`. An own coin's is derived, and a peer's was stored
	/// at the start of its claim.
	async fn find_coin_secret(
		&self,
		facts: &RecordFacts,
		coin: &Asset,
	) -> Result<CoinSecret, Decision> {
		let Asset::PeerCoin(account) = *coin else {
			let own = self.keys.coin(coin).map(|(secret, _account)| secret);
			return own.map_err(|_| Decision::End(EndReason::NoCoinKey));
		};
		let claim = facts.operation.clone();
		let store = &self.deps.store;
		match store.read(move |conn| ledger::read_peer_secret(conn, &claim, &account)).await {
			Ok(Some(secret)) => Ok(secret),
			Ok(None) => Err(Decision::End(EndReason::NoCoinKey)),
			Err(error) => {
				tracing::warn!(id = facts.record.0, %error, "the key of a claim could not be read");
				Err(Decision::ask_again())
			},
		}
	}

	/// The output of the claim `facts`, which was registered before anybody had seen the
	/// peer's coin. It has no denomination in the ledger, so nothing counts or spends it.
	///
	/// A transfer keeps the denomination of its coin. So the ledger stores the one of
	/// `on_chain` for the output now, before the claim is built. One that is set already
	/// never changes.
	async fn store_claimed_denomination(
		&self,
		facts: &RecordFacts,
		coin: &Asset,
		on_chain: CoinOnChain,
	) -> Result<Vec<AssetRecord>, Decision> {
		let (Asset::PeerCoin(_), [output]) = (coin, &facts.assets.outputs[..]) else {
			return Err(Decision::ask_again());
		};
		let output = AssetRecord { asset: *output, exponent: on_chain.exponent };
		let stored = self
			.deps
			.store
			.write(move |tx| ledger::set_missing_exponent(tx, &output.asset, output.exponent));
		match stored.await {
			Ok(()) => Ok(vec![output]),
			Err(error) => {
				tracing::warn!(id = facts.record.0, %error, "the value of a claim is not stored");
				Err(Decision::ask_again())
			},
		}
	}
}
