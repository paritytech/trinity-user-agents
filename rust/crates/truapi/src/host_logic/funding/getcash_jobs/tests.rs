use serde_json::{Value, json};

use super::*;

const CREATED: u64 = 1_700_000_000_000;
const SEEN: u64 = CREATED + 60_000;

/// A top-up job as getcash's worker writes it, with `extra` over the fields
/// every one has.
fn top_up_job(session_id: &str, phase: &str, extra: Value) -> (String, Value) {
	let mut job = json!({
		"v": 2,
		"sessionId": session_id,
		"label": "label",
		"burnerAddress": "5Burner",
		"settleAmount": "2500000",
		"tier": "pool",
		"phase": phase,
		"done": false,
		"createdAt": CREATED,
		"armedAt": CREATED,
		"state": { "attempts": 0, "fundsSeenAt": null, "depositLeftAt": null },
		"txs": [],
	});
	merge(&mut job, extra);
	(session_id.to_string(), job)
}

/// A withdrawal job as getcash's worker writes it, with `extra` over the
/// fields every one has.
fn withdrawal_job(session_id: &str, phase: &str, extra: Value) -> (String, Value) {
	let mut job = json!({
		"v": 1,
		"sessionId": session_id,
		"label": "label",
		"keyAddress": "5Key",
		"keyPublicKeyHex": "0x01",
		"amount": "4000000",
		"rail": "direct",
		"phase": phase,
		"landed": false,
		"done": false,
		"createdAt": CREATED,
		"state": { "attempts": 0, "fundsSeenAt": null },
		"leg": {},
		"txs": [],
	});
	merge(&mut job, extra);
	(session_id.to_string(), job)
}

fn merge(job: &mut Value, extra: Value) {
	let (Value::Object(job), Value::Object(extra)) = (job, extra) else { return };
	job.extend(extra);
}

fn stored(jobs: Vec<(String, Value)>) -> Vec<u8> {
	Value::Object(jobs.into_iter().collect()).to_string().into_bytes()
}

fn seen() -> Value {
	json!({ "state": { "attempts": 1, "fundsSeenAt": SEEN } })
}

fn progress_of(funding: &[AdoptedFunding], intent: &str) -> Option<AdoptedProgress> {
	funding.iter().find(|funding| funding.intent == intent).map(|funding| funding.progress.clone())
}

// A top-up is read to the furthest of: nothing seen, its deposit seen and
// how final, and the claim the host already holds, under the id and amount
// getcash registered it with.
#[test]
fn a_top_up_job_is_read_to_where_its_money_is() {
	let claim = |phase: &str| {
		json!({
			"done": true,
			"state": { "attempts": 1, "fundsSeenAt": SEEN },
			"claim": {
				"phase": phase,
				"attempt": 0,
				"id": format!("0x{}", "07".repeat(32)),
				"amount": "2400000",
			},
		})
	};
	let jobs = stored(vec![
		top_up_job("dot-assethub:1", "starting", json!({})),
		top_up_job(
			"dot-assethub:2",
			"await-native",
			json!({ "depositSeen": { "block": 5, "finalized": false } }),
		),
		top_up_job("dot-assethub:3", "swap", seen()),
		top_up_job("dot-assethub:4", "done", claim("registering")),
		top_up_job("meld-card:1/2", "done", claim("claiming")),
	]);

	let funding = pending(Some(&jobs), None);

	let received =
		|at_ms, finalized| Some(AdoptedProgress::PaymentReceived { at_ms, finalized });
	assert_eq!(
		(
			funding.len(),
			progress_of(&funding, "dot-assethub:1"),
			progress_of(&funding, "dot-assethub:2"),
			progress_of(&funding, "dot-assethub:3"),
			progress_of(&funding, "dot-assethub:4"),
			progress_of(&funding, "meld-card:1/2"),
		),
		(
			5,
			Some(AdoptedProgress::NotStarted),
			received(CREATED, false),
			received(SEEN, true),
			received(SEEN, true),
			Some(AdoptedProgress::Crediting {
				received_at_ms: SEEN,
				top_up_id: [7; 32],
				amount: 2_400_000
			}),
		)
	);
	assert!(funding.iter().all(|funding| {
		funding.direction == FundingDirection::In &&
			funding.amount == 2_500_000 &&
			funding.opened_at_ms == CREATED
	}));
}

// A withdrawal is released once its payment was on the key, whatever the
// worker did with it since.
#[test]
fn a_withdrawal_job_is_released_once_its_payment_was_seen() {
	let jobs = stored(vec![
		withdrawal_job("usdt-assethub:1", "await-cash", json!({})),
		withdrawal_job("usdt-assethub:2", "await-arrival", seen()),
		withdrawal_job("usdt-assethub:3", "handoff", seen()),
	]);

	let funding = pending(None, Some(&jobs));

	assert_eq!(
		(
			progress_of(&funding, "usdt-assethub:1"),
			progress_of(&funding, "usdt-assethub:2"),
			progress_of(&funding, "usdt-assethub:3"),
			funding.iter().map(|funding| (funding.direction, funding.amount)).collect::<Vec<_>>(),
		),
		(
			Some(AdoptedProgress::NotStarted),
			Some(AdoptedProgress::Released { at_ms: SEEN }),
			Some(AdoptedProgress::Released { at_ms: SEEN }),
			vec![(FundingDirection::Out, 4_000_000); 3],
		)
	);
}

// A failed job is funding only while money sits on its key: the user is
// still owed it, and getcash decides how to carry on.
#[test]
fn a_failed_job_is_funding_only_while_it_holds_money() {
	let failed = |failure: &str, extra: Value| {
		let mut fields = json!({ "failure": failure });
		merge(&mut fields, extra);
		fields
	};
	let top_ups = stored(vec![
		top_up_job("dot-assethub:1", "failed", failed("expired", json!({}))),
		top_up_job(
			"dot-assethub:2",
			"failed",
			failed("cancelled", json!({ "depositSeen": { "block": 5, "finalized": true } })),
		),
		top_up_job("dot-assethub:3", "failed", failed("held", seen())),
		top_up_job(
			"dot-assethub:4",
			"failed",
			failed(
				"claim",
				json!({
					"done": true,
					"claim": { "phase": "claiming", "id": "07".repeat(32), "amount": "2400000" },
				}),
			),
		),
	]);
	let withdrawals = stored(vec![
		withdrawal_job("usdt-assethub:1", "failed", failed("expired", json!({}))),
		withdrawal_job("usdt-assethub:2", "failed", failed("rail-failed", seen())),
	]);

	let funding = pending(Some(&top_ups), Some(&withdrawals));

	assert_eq!(
		funding
			.iter()
			.map(|funding| (funding.intent.as_str(), funding.progress.clone()))
			.collect::<Vec<_>>(),
		vec![
			(
				"dot-assethub:3",
				AdoptedProgress::PaymentReceived { at_ms: SEEN, finalized: true }
			),
			(
				"dot-assethub:4",
				AdoptedProgress::PaymentReceived { at_ms: CREATED, finalized: true }
			),
			("usdt-assethub:2", AdoptedProgress::Released { at_ms: SEEN }),
		]
	);
}

// A finished job, a withdrawal's own way home, a record of another version
// and one that does not read as a job are not funding, and do not hold back
// the jobs beside them.
#[test]
fn records_that_owe_nothing_or_do_not_read_are_passed_over() {
	let top_ups = stored(vec![
		top_up_job(
			"dot-assethub:1",
			"done",
			json!({ "done": true, "claim": { "phase": "claimed", "credited": "2500000" } }),
		),
		top_up_job("usdt-assethub:9/home", "swap", json!({ "wayHome": true })),
		top_up_job("dot-assethub:2", "swap", json!({ "v": 3 })),
		top_up_job("dot-assethub:3", "swap", json!({ "settleAmount": "0" })),
		top_up_job("dot-assethub:4", "swap", json!({ "createdAt": "yesterday" })),
		("dot-assethub:5".to_string(), json!("not a job")),
		top_up_job("dot-assethub:6", "starting", json!({})),
	]);
	let withdrawals = stored(vec![
		withdrawal_job("usdt-assethub:1", "done", json!({ "done": true })),
		withdrawal_job("usdt-assethub:2", "await-cash", json!({ "v": 2 })),
	]);

	let funding = pending(Some(&top_ups), Some(&withdrawals));

	assert_eq!(
		funding.iter().map(|funding| funding.intent.as_str()).collect::<Vec<_>>(),
		vec!["dot-assethub:6"]
	);
}

// A stored value that is not a map of jobs reads as no funding.
#[test]
fn a_value_that_is_not_a_map_of_jobs_reads_as_none() {
	let values: [&[u8]; 4] = [b"", b"[]", b"null", b"{\"a\":"];

	for value in values {
		assert_eq!(pending(Some(value), Some(value)), Vec::new());
	}
	assert_eq!(pending(None, None), Vec::new());
}

// A store that grew without bound yields a bounded number of sessions, the
// newest jobs, oldest first.
#[test]
fn only_the_newest_jobs_of_a_long_store_are_read() {
	let count = JOBS_LIMIT as u64 + 5;
	let jobs = stored(
		(0..count)
			.map(|n| {
				top_up_job(
					&format!("dot-assethub:{n}"),
					"starting",
					json!({ "createdAt": CREATED + n }),
				)
			})
			.collect(),
	);

	let funding = pending(Some(&jobs), None);

	assert_eq!(
		(
			funding.len(),
			funding.first().map(|funding| funding.opened_at_ms),
			funding.last().map(|funding| funding.opened_at_ms)
		),
		(JOBS_LIMIT, Some(CREATED + 5), Some(CREATED + count - 1))
	);
}
