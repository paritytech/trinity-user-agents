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

	let funding = pending(Some(&jobs), None).expect("read");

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

	let funding = pending(None, Some(&jobs)).expect("read");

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

// A withdrawal whose whole payment goes home on a claim the host holds is
// refunding through that top-up. A claim not registered yet, one for more
// than the withdrawal, or a way home of what a sale left is not.
#[test]
fn a_withdrawal_going_home_on_a_registered_claim_is_refunding() {
	let home = |session_id: &str, phase: &str, amount: &str| {
		top_up_job(
			session_id,
			"claim",
			json!({
				"wayHome": true,
				"claim": { "phase": phase, "id": "07".repeat(32), "amount": amount },
			}),
		)
	};
	let going_home = |n: u32, whole: bool| {
		let mut fields = seen();
		merge(
			&mut fields,
			json!({
				"failure": "rail-failed",
				"residue": {
					"whole": whole,
					"returning": true,
					"sessionId": format!("usdt-assethub:{n}/residue"),
				},
			}),
		);
		withdrawal_job(&format!("usdt-assethub:{n}"), "failed", fields)
	};
	let top_ups = stored(vec![
		home("usdt-assethub:1/residue", "claiming", "3900000"),
		home("usdt-assethub:2/residue", "registering", "3900000"),
		home("usdt-assethub:3/residue", "claiming", "4000001"),
		home("usdt-assethub:4/residue", "claiming", "100"),
	]);
	let withdrawals = stored(vec![
		going_home(1, true),
		going_home(2, true),
		going_home(3, true),
		going_home(4, false),
	]);

	let funding = pending(Some(&top_ups), Some(&withdrawals)).expect("read");

	let released = Some(AdoptedProgress::Released { at_ms: SEEN });
	assert_eq!(
		(
			funding.len(),
			progress_of(&funding, "usdt-assethub:1"),
			progress_of(&funding, "usdt-assethub:2"),
			progress_of(&funding, "usdt-assethub:3"),
			progress_of(&funding, "usdt-assethub:4"),
		),
		(
			4,
			Some(AdoptedProgress::Refunding {
				released_at_ms: SEEN,
				reason: "rail-failed".to_string(),
				top_up_id: [7; 32],
				amount: 3_900_000
			}),
			released.clone(),
			released.clone(),
			released,
		)
	);
}

// A failed job is funding only while money sits on its key or the host holds
// its claim: the user is still owed it, and getcash decides how to carry on.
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

	let funding = pending(Some(&top_ups), Some(&withdrawals)).expect("read");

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
				AdoptedProgress::Crediting {
					received_at_ms: CREATED,
					top_up_id: [7; 32],
					amount: 2_400_000
				}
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
		top_up_job("dot-assethub:7", "claim", json!({ "claim": { "phase": "claimed" } })),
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

	let funding = pending(Some(&top_ups), Some(&withdrawals)).expect("read");

	assert_eq!(
		funding.iter().map(|funding| funding.intent.as_str()).collect::<Vec<_>>(),
		vec!["dot-assethub:6"]
	);
}

// The host's records of a job the core holds are that job's session, not
// history: the top-up its claim is registered under, the top-up carrying a
// held withdrawal's key home, and the payment sent to that key. The records
// of a job the core does not hold are history.
#[test]
fn records_of_a_job_the_core_holds_are_not_history() {
	let claim = |byte: &str| json!({ "claim": { "phase": "claiming", "id": byte.repeat(32) } });
	let top_up_jobs = stored(vec![
		top_up_job("dot:held", "claim", claim("0a")),
		top_up_job("dot:gone", "done", claim("0b")),
		top_up_job("usdt:held/residue", "claim", {
			let mut home = claim("0c");
			merge(&mut home, json!({ "wayHome": true }));
			home
		}),
	]);
	let key = |byte: &str| format!("0x{}", byte.repeat(32));
	let withdrawal_jobs = stored(vec![
		withdrawal_job(
			"usdt:held",
			"failed",
			json!({
				"keyPublicKeyHex": key("11"),
				"residue": { "whole": true, "sessionId": "usdt:held/residue" },
			}),
		),
		withdrawal_job("usdt:gone", "done", json!({ "done": true, "keyPublicKeyHex": key("22") })),
	]);
	let top_up = |byte: &str| SettledTopUp {
		id: format!("0x{}", byte.repeat(32)),
		amount: 100,
		started_at_ms: CREATED,
		credited: 100,
	};
	let payment = |id: &str, destination: u8| SettledPayment {
		id: id.to_string(),
		amount: 100,
		destination: vec![destination; 32],
		created_at_ms: CREATED,
		settled_at_ms: SEEN,
		paid: 100,
	};

	let history = history(
		Some(&top_up_jobs),
		Some(&withdrawal_jobs),
		vec![top_up("0a"), top_up("0b"), top_up("0c"), top_up("0d")],
		vec![payment("held", 0x11), payment("gone", 0x22)],
		|session_id| session_id.ends_with(":held"),
	)
	.expect("read");

	assert_eq!(
		history.into_iter().map(|row| row.funding(None).intent).collect::<Vec<_>>(),
		vec![
			format!("top-up:0x{}", "0b".repeat(32)),
			format!("top-up:0x{}", "0d".repeat(32)),
			"payment:gone".to_string()
		]
	);
}

// History keeps the newest records of each kind, and needs the job stores to
// read as jobs to tell which records are a held job's.
#[test]
fn history_keeps_the_newest_records_and_needs_readable_jobs() {
	let top_ups = |count: u64| {
		(0..count)
			.map(|n| SettledTopUp {
				id: format!("{n:064x}"),
				amount: 1,
				started_at_ms: CREATED + n,
				credited: 1,
			})
			.collect::<Vec<_>>()
	};

	let kept = history(None, None, top_ups(HISTORY_LIMIT as u64 + 1), Vec::new(), |_| false)
		.expect("read");
	let unreadable = history(Some(b"[]"), None, top_ups(1), Vec::new(), |_| false).err();

	assert_eq!(
		(kept.len(), kept.first().map(|row| row.funding.opened_at_ms), unreadable),
		(HISTORY_LIMIT, Some(CREATED + 1), Some(UnreadableJobs { key: TOP_UPS_KEY }))
	);
}

// A record of a job getcash still stores carries what the job ran on, as the
// quote a session is chosen on: a card top-up what the request says the user
// paid, a crypto withdrawal what its destination received, a bank withdrawal
// the fiat its sale quoted. One whose asset or amount nothing states carries
// no quote.
#[test]
fn a_record_of_a_stored_job_carries_what_the_job_ran_on() {
	let claim = |byte: &str| json!({ "claim": { "phase": "claimed", "id": byte.repeat(32) } });
	let top_up_jobs = stored(vec![
		top_up_job("meld-card:1", "done", claim("0a")),
		top_up_job("dot-assethub:7", "done", claim("0b")),
	]);
	let withdrawal = |id: &str, key: &str, extra: Value| {
		let mut job = json!({ "done": true, "keyPublicKeyHex": format!("0x{}", key.repeat(32)) });
		merge(&mut job, extra);
		withdrawal_job(id, "done", job)
	};
	let to_usdt = json!({ "chain": "Polkadot", "asset": "USDT", "address": "5Dest" });
	let withdrawal_jobs = stored(vec![
		withdrawal(
			"wd:usdt-assethub:2",
			"11",
			json!({ "destination": to_usdt, "state": { "received": "3950000" } }),
		),
		withdrawal(
			"wd:dot-assethub:3",
			"22",
			json!({
				"destination": { "chain": "Polkadot", "asset": "DOT", "address": "5Dest" },
				"deliver": true,
				"state": { "received": "1" },
				"leg": { "paid": true, "amount": "12000000000" },
			}),
		),
		withdrawal("wd:meld-bank:4", "33", json!({ "rail": "meld" })),
	]);
	let top_up = |byte: &str| SettledTopUp {
		id: byte.repeat(32),
		amount: 50_000_000,
		started_at_ms: CREATED,
		credited: 50_000_000,
	};
	let payment = |id: &str, destination: u8| SettledPayment {
		id: id.to_string(),
		amount: 4_000_000,
		destination: vec![destination; 32],
		created_at_ms: CREATED,
		settled_at_ms: SEEN,
		paid: 4_000_000,
	};
	let requests = |key: &str| match key {
		"getsome:request:meld-card:1" => Some(json!({
			"sourceAmount": "52.06",
			"sourceSymbol": "USD",
			"sourceFee": "1.5",
			"meldFundingRequestId": "mfr-1",
		})),
		"getsome:request:7" => Some(json!({ "chain": "Polkadot", "sourceSymbol": "DOT" })),
		"getsome:request:wd:meld-bank:4" => Some(json!({
			"sale": { "fiat": "EUR", "quotedPayout": "3.4", "fundingRequestId": "mfr-4" },
		})),
		_ => None,
	};

	let rows = history(
		Some(&top_up_jobs),
		Some(&withdrawal_jobs),
		vec![top_up("0a"), top_up("0b"), top_up("0c")],
		vec![payment("usdt", 0x11), payment("dot", 0x22), payment("bank", 0x33)],
		|_| false,
	)
	.expect("read");
	let told: Vec<_> = rows
		.into_iter()
		.map(|row| {
			let request = row.request_keys().iter().find_map(|key| requests(key));
			let funding = row.funding(request.map(|request| request.to_string().into_bytes()).as_deref());
			let ran_on = funding.choice.map(|choice| {
				let quote = choice.quote;
				(
					(choice.rail, choice.asset, choice.network),
					(quote.send_amount, quote.receive_amount, quote.asset_decimals),
					quote.provider_fee,
				)
			});
			(funding.intent, ran_on, funding.reference)
		})
		.collect();

	let on = |rail, asset: &str, network: Option<&str>| {
		(rail, asset.to_string(), network.map(str::to_string))
	};
	assert_eq!(
		told,
		vec![
			(
				format!("top-up:{}", "0a".repeat(32)),
				Some((on(FundingRail::Card, "USD", None), (5_206, 50_000_000, 2), 150)),
				Some("mfr-1".to_string()),
			),
			(format!("top-up:{}", "0b".repeat(32)), None, None),
			(format!("top-up:{}", "0c".repeat(32)), None, None),
			(
				"payment:usdt".to_string(),
				Some((
					on(FundingRail::Crypto, "USDT", Some("Polkadot")),
					(4_000_000, 3_950_000, 6),
					0
				)),
				None,
			),
			(
				"payment:dot".to_string(),
				Some((
					on(FundingRail::Crypto, "DOT", Some("Polkadot")),
					(4_000_000, 12_000_000_000, 10),
					0
				)),
				None,
			),
			(
				"payment:bank".to_string(),
				Some((on(FundingRail::Bank, "EUR", None), (4_000_000, 34, 1), 0)),
				Some("mfr-4".to_string()),
			),
		]
	);
}

// A stored value that is not a map of jobs is an error naming its key, so it
// is not taken for a store that owes nothing. No value is no funding.
#[test]
fn a_value_that_is_not_a_map_of_jobs_is_an_error() {
	let values: [&[u8]; 5] = [b"", b"[]", b"null", b"{\"a\":", b"\"{}\""];
	let jobs = stored(vec![top_up_job("dot-assethub:1", "starting", json!({}))]);

	for value in values {
		assert_eq!(pending(Some(value), None), Err(UnreadableJobs { key: TOP_UPS_KEY }));
		assert_eq!(
			pending(Some(&jobs), Some(value)),
			Err(UnreadableJobs { key: WITHDRAWALS_KEY })
		);
	}
	assert_eq!(pending(None, None), Ok(Vec::new()));
}

// A store that grew without bound yields a bounded number of sessions: every
// job whose money moved, however old, then the newest of the rest, oldest
// first.
#[test]
fn a_long_store_keeps_the_jobs_with_money_and_the_newest_of_the_rest() {
	let count = JOBS_LIMIT as u64 + 5;
	let jobs = stored(
		(0..count)
			.map(|n| {
				let mut fields = json!({ "createdAt": CREATED + n });
				if n == 0 {
					merge(&mut fields, seen());
				}
				top_up_job(&format!("dot-assethub:{n}"), "starting", fields)
			})
			.collect(),
	);

	let funding = pending(Some(&jobs), None).expect("read");

	assert_eq!(
		(
			funding.len(),
			funding.iter().map(|funding| funding.opened_at_ms).take(2).collect::<Vec<_>>(),
			funding.last().map(|funding| funding.opened_at_ms)
		),
		(JOBS_LIMIT, vec![CREATED, CREATED + 6], Some(CREATED + count - 1))
	);
}
