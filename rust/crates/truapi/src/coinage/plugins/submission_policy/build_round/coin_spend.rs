//! The decision about a waiting split, transfer or recycling. It spends one coin, whose
//! key signs it.

use super::{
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
	/// What happens to the waiting coin spend `facts`.
	pub async fn decide_coin_spend(&self, facts: &RecordFacts, params: RecordParams) -> Decision {
		match self.prepare_coin_spend(facts, params).await {
			Ok(planned) => Decision::Build(Box::new(planned)),
			Err(decision) => decision,
		}
	}

	/// Everything that the build of `facts` needs, or what happens to it when it cannot be
	/// built now.
	async fn prepare_coin_spend(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
	) -> Result<PlannedBuild, Decision> {
		let first_input = facts.assets.inputs.first();
		let coin = first_input.ok_or(Decision::End(EndReason::NoInput))?;
		let on_chain = self.find_spendable_coin(facts, params, coin).await?;
		let secret = self.find_coin_secret(facts, coin).await?;
		let outputs = match self.find_outputs(facts) {
			Some(outputs) => outputs,
			None => self.store_claimed_denomination(facts, coin, on_chain).await?,
		};
		let retry = self.retry_for_attempt(params.retry(), facts);
		Ok(PlannedBuild {
			record: facts.record,
			tx: Transaction { call: params.call(), inputs: vec![*coin], outputs },
			params: params.with_retry(retry),
			authorization: Authorization::Coin(secret),
		})
	}

	/// `coin` as the chain shows it, once it can be spent and, for an export, the caller has
	/// committed it.
	async fn find_spendable_coin(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
		coin: &Asset,
	) -> Result<CoinOnChain, Decision> {
		let limit = self.find_wait_limit(params.retry(), facts);
		let read = self.read_coin(coin, limit).await;
		let state = coin_input_state(coin, read.as_ref(), self.now);
		if let Some(decision) = decide_unusable_inputs(&[(*coin, state)], limit, self.proven_time) {
			return Err(decision);
		}
		if self.awaits_commit(facts) {
			return Err(Decision::wait_for(CoinageWaitTag::Commit(facts.operation.clone())));
		}
		let Some(CoinRead::Present(on_chain)) = read else {
			let finding = "a coin that can be spent is not there";
			return Err(Decision::wait_after_contradiction(facts.record, finding));
		};
		Ok(on_chain)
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
			let finding = "an output that is not from a claim has no denomination";
			return Err(Decision::wait_after_contradiction(facts.record, finding));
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
