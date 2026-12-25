//! The decision about a waiting load of a top-up. It has no input that could be
//! absent, so its deadline alone ends it.

use core::time::Duration;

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
		params::SHORTEST_WINDOW,
		record_params::{Call, RecordParams},
		registration::RecordFacts,
	},
	durable::DurableTxId,
};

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
		let deadline = match term {
			Term::Until(deadline) => Some(deadline),
			Term::FirstLook | Term::NotStarted | Term::MintFailed => None,
		};
		let source = BuildSource::Load { funding, nonce, deadline };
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

/// The validity window of a load that is built at `now`: `window`, halved until it
/// ends before `deadline`. A top-up that has ended must not take money from its
/// payer.
pub fn shorten_window_to_deadline(
	mut window: u32,
	deadline: u64,
	now: u64,
	block_time: Duration,
) -> u32 {
	let ends_late = |window: u32| now + u64::from(window) * block_time.as_secs() > deadline;
	while window > SHORTEST_WINDOW && ends_late(window) {
		window /= 2;
	}
	window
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
