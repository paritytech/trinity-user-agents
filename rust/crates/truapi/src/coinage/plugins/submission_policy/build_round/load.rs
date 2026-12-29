//! The decision about a waiting load of a top-up. It has no input that could be missing,
//! so its deadline alone ends it.

use subxt::utils::{AccountId32, H256};

use super::{
	BuildRound,
	decision::{Decision, EndReason},
	planned::{Authorization, PlannedBuild},
};
use crate::{
	coinage::{
		Snapshot,
		assembly::Transaction,
		ledger::total_value,
		operation::Retry,
		record_params::{Call, RecordParams},
		registration::RecordFacts,
	},
	durable::DurableTxId,
};

impl BuildRound {
	/// What happens to the waiting load `facts`, which `payer` pays for. It is built once
	/// `payer` can sign and holds enough. After a restart the capability to sign is
	/// missing until somebody hands it in again.
	pub async fn decide_load(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
		payer: AccountId32,
	) -> Decision {
		let deadline = find_deadline(params.retry());
		let may_not_wait = deadline.is_none();
		// Only the clock counts here, and not the time of the best block. Otherwise a node that
		// shows an old block could let the payer be charged after the top-up has ended.
		if deadline.is_some_and(|deadline| self.now > deadline) {
			return Decision::End(EndReason::TopUpEnded);
		}
		if is_earlier_load_open(&self.view, facts.record, payer) {
			return Decision::ask_again();
		}
		match self.plan_load(facts, params, deadline, payer).await {
			Some(planned) => Decision::Build(Box::new(planned)),
			None if may_not_wait => Decision::End(EndReason::PayerCannotPay),
			None => Decision::ask_again(),
		}
	}

	/// The build of the load `facts`. None while its payer cannot sign or pay.
	async fn plan_load(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
		deadline: Option<u64>,
		payer: AccountId32,
	) -> Option<PlannedBuild> {
		let signer = self.layer.top_up_signers.get(&facts.operation)?.clone();
		let outputs = self.find_outputs(facts)?;
		let asset_unit = self.params().instance().asset_unit;
		let cost = u128::from(total_value(&outputs)).saturating_mul(asset_unit);
		let nonce = self.read_nonce_when_funded(payer, cost).await?;
		Some(PlannedBuild {
			record: facts.record,
			tx: Transaction { call: params.call(), inputs: Vec::new(), outputs },
			params,
			authorization: Authorization::Payer { signer, nonce, deadline },
		})
	}

	/// The next nonce of `payer` at the best block. None while it holds less than `cost` of
	/// the external asset, or when a read failed. A load may empty the account.
	async fn read_nonce_when_funded(&self, payer: AccountId32, cost: u128) -> Option<u32> {
		let chain = &self.deps.people.coinage;
		let at: H256 = self.heads.best.hash;
		if chain.funds_at(at, payer.0).await.ok()? < cost {
			return None;
		}
		chain.nonce_at(at, payer.0).await.ok()
	}
}

/// When the top-up of a load ends, in Unix seconds. None for a load that may not wait, which
/// is built or ends at the first look.
fn find_deadline(retry: Retry) -> Option<u64> {
	match retry {
		Retry::Until(deadline) | Retry::UntilDispatched(deadline) => Some(deadline),
		// Only a reclaim retries after a mint.
		Retry::Never | Retry::AfterMint { .. } => None,
	}
}

/// Whether a load of `payer` that was registered before `record` has no final result yet.
/// The next nonce is known only once it has, so the loads of one payer are built one after
/// the other.
fn is_earlier_load_open(view: &Snapshot, record: DurableTxId, payer: AccountId32) -> bool {
	let is_load_of_payer = |facts: &RecordFacts| {
		facts.params().is_some_and(|params| params.call() == Call::Load(payer))
	};
	let mut earlier = view.registrations().records().take_while(|facts| facts.record < record);
	earlier.any(|facts| is_load_of_payer(facts) && facts.is_open())
}
