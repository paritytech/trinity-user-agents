//! The decision about a waiting load of a top-up. It has no input that could be
//! absent, so its deadline alone ends it.

use subxt::utils::H256;

use super::{
	build::{BuildSource, PlannedBuild},
	decision::Decision,
	retries::Term,
	round::Round,
};
use crate::{
	coinage::{
		ChainParams, Snapshot,
		ledger::{AssetRecord, total_value},
		record_params::{Call, RecordParams},
		registration::RecordFacts,
	},
	durable::DurableTxId,
};

/// The shortest validity window an era can encode, in blocks.
const SHORTEST_WINDOW: u32 = 4;

impl Round {
	/// What happens to the waiting load `facts`, which `payer` pays for. It waits
	/// while the capability to sign for `payer` is missing, for example after a
	/// restart, and while `payer` holds too little.
	pub async fn decide_load(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
		payer: [u8; 32],
	) -> Decision {
		let term = self.waiting_term(params.retry, facts);
		if term != Term::FirstLook && term.has_passed(self.now) {
			return self.give_up(facts, "its deadline has passed");
		}
		if is_earlier_load_open(&self.view, facts.record, payer) {
			return Decision::ask_again();
		}
		match self.plan_load(facts, params, term, payer).await {
			Some(planned) => Decision::Build(Box::new(planned)),
			None if term == Term::FirstLook => {
				self.give_up(facts, "its payer cannot pay at the first look")
			},
			None => Decision::ask_again(),
		}
	}

	/// The build of the load `facts`. None while its payer cannot sign or pay.
	async fn plan_load(
		&self,
		facts: &RecordFacts,
		params: RecordParams,
		term: Term,
		payer: [u8; 32],
	) -> Option<PlannedBuild> {
		let funding = self.running.funding.get(&facts.operation)?.clone();
		let tx = self.transaction(facts, params.call)?;
		let cost = load_cost(&tx.outputs, self.params());
		let nonce = self.read_nonce_when_funded(payer, cost).await?;
		let period = load_period(self.params(), term, self.now);
		let source = BuildSource::Load { funding, nonce, period };
		Some(PlannedBuild { record: facts.record, tx, params, source })
	}

	/// The next nonce of `payer` at the best block. None while it holds less than
	/// `cost`, or when a read failed.
	async fn read_nonce_when_funded(&self, payer: [u8; 32], cost: u128) -> Option<u32> {
		let (people, at): (_, H256) = (&self.deps.people, self.heads.best.hash);
		let funds = people.funds_at(at, payer).await.ok()?;
		if funds < cost {
			return None;
		}
		people.nonce_at(at, payer).await.ok()
	}
}

/// The validity window of a load: the longest one, halved until it ends before
/// the deadline of `term`. A top-up that has ended must not take money from its
/// payer.
pub fn load_period(params: &ChainParams, term: Term, now: u64) -> u32 {
	let block_time = params.config().block_time.as_secs();
	let mut period = params.config().longest_window;
	let ends_after = |period: u32, deadline| now + u64::from(period) * block_time > deadline;
	if let Term::Until(deadline) = term {
		while period > SHORTEST_WINDOW && ends_after(period, deadline) {
			period /= 2;
		}
	}
	period
}

/// Whether a load paid by `payer` and registered before `record` has no
/// stable verdict yet: the layer builds one transaction per signing account
/// at a time, in registration order, so each reads the nonce the one
/// before it left (E2 invariant 4).
fn is_earlier_load_open(view: &Snapshot, record: DurableTxId, payer: [u8; 32]) -> bool {
	let earlier = view.registrations().records().take_while(|facts| facts.record < record);
	let is_paid_by_payer =
		|facts: &RecordFacts| facts.params().is_some_and(|params| params.call == Call::Load(payer));
	earlier
		.filter(|facts| is_paid_by_payer(facts))
		.any(|facts| !facts.has_failed() && !facts.has_finally_succeeded())
}

/// What the funding account must hold before a load is built: the value it
/// loads in the external asset's units. A load may empty the account, as
/// the shipped wallet's loads do.
fn load_cost(loaded: &[AssetRecord], params: &ChainParams) -> u128 {
	u128::from(total_value(loaded)).saturating_mul(params.instance().asset_unit)
}
