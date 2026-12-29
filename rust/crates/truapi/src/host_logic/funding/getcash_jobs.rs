//! getcash's stored job records, read as funding for the core to adopt.
//!
//! getcash's worker keeps one JSON object per kind of job in its product
//! storage, each a map from session id to job record: top-ups under
//! [`TOP_UPS_KEY`] and withdrawals under [`WITHDRAWALS_KEY`]. A record says
//! which phase the job is in and what the worker saw on its disposable key.
//!
//! A job that is still owed something becomes funding its provider serves;
//! one that finished, or failed before any money reached its key, becomes
//! history. Each is read to the furthest point that changes how the core
//! treats the session, and the rest of an open one's progress is getcash's to
//! report once it is handed the session:
//!
//! | Job | Funding |
//! | --- | --- |
//! | Top-up, no deposit seen | Not started |
//! | Top-up, deposit seen, also when it then failed | Payment received |
//! | Top-up, claim registered with the host, also when it then failed | Crediting that top-up |
//! | Top-up, claimed | Delivered, crediting what the claim minted |
//! | Withdrawal, no payment seen | Not started |
//! | Withdrawal, payment seen, also when it then failed | Released |
//! | Withdrawal, whole payment going home on a claim registered with the host | Refunding through that top-up |
//! | Withdrawal, done | Paid out |
//! | Any job that failed with nothing on its key | Failed |
//!
//! A failed job's reason is read from the name the worker gave it:
//!
//! | Failure | Reason |
//! | --- | --- |
//! | `expired`, `channel-expired` | Expired |
//! | `cancelled` | Cancelled |
//! | `timeout` | Provider timeout |
//! | `too-small` | Below minimum |
//! | Any other | Other, under the worker's name with its last error as the text |
//!
//! A withdrawal sends what a sale left on its key home through a top-up job
//! of its own, which is part of that withdrawal and never funding.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;
use truapi::latest::{FundingDirection, FundingFailure};

use super::{AdoptedFunding, AdoptedProgress};

/// The product storage key getcash keeps its top-up jobs under.
pub const TOP_UPS_KEY: &str = "getsome.funding.jobs";
/// The product storage key getcash keeps its withdrawal jobs under.
pub const WITHDRAWALS_KEY: &str = "getsome.withdraw.jobs";
/// Most jobs of one kind read as funding still owed, the newest kept, so a
/// store that grew without bound cannot open sessions without bound.
pub const JOBS_LIMIT: usize = 64;
/// Most jobs of one kind read as history, the newest kept.
pub const HISTORY_LIMIT: usize = 256;

/// The record version of a top-up job this reads.
const TOP_UP_RECORD: u64 = 2;
/// The record version of a withdrawal job this reads.
const WITHDRAWAL_RECORD: u64 = 1;

/// A job record, with the fields either kind carries that funding is read
/// from. A record missing one that every job has is not read.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
	v: u64,
	session_id: String,
	phase: String,
	created_at: u64,
	#[serde(default)]
	done: bool,
	#[serde(default)]
	way_home: bool,
	/// A top-up's target, in payment balance units as a decimal string.
	settle_amount: Option<String>,
	/// A withdrawal's amount, in payment balance units as a decimal string.
	amount: Option<String>,
	#[serde(default)]
	state: JobState,
	deposit_seen: Option<DepositSeen>,
	claim: Option<Claim>,
	/// Why the job failed, as the worker names it.
	failure: Option<String>,
	/// The worker's text for the last thing that went wrong.
	last_error: Option<String>,
	/// When the worker last worked on the job, in Unix milliseconds.
	last_tick_at: Option<u64>,
	/// How a withdrawal's key goes home.
	residue: Option<Residue>,
}

/// What a withdrawal's key still holds and the top-up job that returns it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Residue {
	/// Whether the whole payment goes home, the payout having failed.
	#[serde(default)]
	whole: bool,
	/// The session id of the top-up job that carries it home.
	session_id: Option<String>,
}

impl Claim {
	/// The id and amount of a claim registered with the host.
	fn registered(&self) -> Option<([u8; 32], u128)> {
		Some((id(self.id.as_deref()?)?, units(self.amount.as_deref())?))
	}
}

/// What the worker saw on the job's key.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct JobState {
	/// When the money the job waits for was first on its key, in Unix
	/// milliseconds. Cleared when the job fails with the key empty.
	funds_seen_at: Option<u64>,
}

/// A top-up's deposit as the worker first saw it on chain.
#[derive(Deserialize)]
struct DepositSeen {
	#[serde(default)]
	finalized: bool,
}

/// A top-up's claim of the converted amount into the user's balance.
#[derive(Deserialize)]
struct Claim {
	phase: String,
	/// The id the top-up is registered with the host under, as hex.
	id: Option<String>,
	/// What it asks to credit, as a decimal string; once claimed, what the
	/// host minted.
	amount: Option<String>,
	/// When it reached its phase, in Unix milliseconds; zero while unset.
	at: Option<u64>,
}

/// A stored value that is not a map of getcash jobs, so what it owes the
/// user cannot be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("getcash's stored jobs under {key} are not a map of jobs")]
pub struct UnreadableJobs {
	/// The product storage key the value is kept under.
	pub key: &'static str,
}

/// The funding in getcash's stored jobs, oldest first, both what it still
/// owes the user and what ended: `top_ups` and `withdrawals` are the values
/// under [`TOP_UPS_KEY`] and [`WITHDRAWALS_KEY`], when the store holds them.
/// A value that is not a map of jobs is an error, as reading it as none would
/// drop what it owes. A record in the map that does not read as a job of the
/// version this knows is passed over and logged.
pub fn read(
	top_ups: Option<&[u8]>,
	withdrawals: Option<&[u8]>,
) -> Result<Vec<AdoptedFunding>, UnreadableJobs> {
	let top_ups = jobs(top_ups, TOP_UPS_KEY, TOP_UP_RECORD)?;
	let withdrawals = jobs(withdrawals, WITHDRAWALS_KEY, WITHDRAWAL_RECORD)?;
	// The claims the host holds for withdrawals' ways home, by their job.
	let homes: HashMap<String, ([u8; 32], u128)> = top_ups
		.iter()
		.filter(|job| job.way_home)
		.filter_map(|job| {
			let claim = job.claim.as_ref()?;
			let held = matches!(claim.phase.as_str(), "claiming" | "claimed");
			Some((job.session_id.clone(), claim.registered().filter(|_| held)?))
		})
		.collect();
	let mut funding = within_limit(top_ups.into_iter().filter_map(top_up).collect());
	funding.extend(within_limit(
		withdrawals.into_iter().filter_map(|job| withdrawal(job, &homes)).collect(),
	));
	funding.sort_by_key(|funding| funding.opened_at_ms);
	Ok(funding)
}

/// The jobs of record version `version` in the map stored under `key`.
fn jobs(stored: Option<&[u8]>, key: &'static str, version: u64) -> Result<Vec<Job>, UnreadableJobs> {
	let Some(stored) = stored else { return Ok(Vec::new()) };
	let records = serde_json::from_slice::<serde_json::Map<String, Value>>(stored)
		.map_err(|_| UnreadableJobs { key })?;
	Ok(records
		.into_iter()
		.filter_map(|(session_id, record)| {
			let job = serde_json::from_value::<Job>(record).ok().filter(|job| job.v == version);
			if job.is_none() {
				tracing::warn!(key, %session_id, "a getcash record does not read as a job");
			}
			job
		})
		.collect())
}

/// At most [`JOBS_LIMIT`] of the `funding` still owed, every job whose money
/// moved before any that has not started and within each the newest, and at
/// most [`HISTORY_LIMIT`] of what ended, the newest.
fn within_limit(funding: Vec<AdoptedFunding>) -> Vec<AdoptedFunding> {
	let (mut ended, mut owed): (Vec<_>, Vec<_>) =
		funding.into_iter().partition(|funding| funding.progress.is_ended());
	owed.sort_by_key(|funding| {
		(funding.progress == AdoptedProgress::NotStarted, core::cmp::Reverse(funding.opened_at_ms))
	});
	if owed.len() > JOBS_LIMIT {
		tracing::warn!(jobs = owed.len(), "more getcash jobs than are read as funding");
		owed.truncate(JOBS_LIMIT);
	}
	ended.sort_by_key(|funding| core::cmp::Reverse(funding.opened_at_ms));
	if ended.len() > HISTORY_LIMIT {
		tracing::warn!(jobs = ended.len(), "more getcash jobs than are read as history");
		ended.truncate(HISTORY_LIMIT);
	}
	owed.extend(ended);
	owed
}

/// Why a job that failed with nothing on its key did, and when.
fn failed(job: &Job) -> AdoptedProgress {
	let reason = match job.failure.as_deref().unwrap_or_default() {
		"expired" | "channel-expired" => FundingFailure::Expired,
		"cancelled" => FundingFailure::Cancelled,
		"timeout" => FundingFailure::ProviderTimeout,
		"too-small" => FundingFailure::BelowMinimum,
		code => FundingFailure::Other {
			code: code.to_string(),
			message: job.last_error.clone().unwrap_or_default(),
		},
	};
	AdoptedProgress::Failed { reason, at_ms: job.ended_at_ms() }
}

impl Job {
	/// When the worker last worked on the job, which is when it ended once it
	/// has, in Unix milliseconds.
	fn ended_at_ms(&self) -> u64 {
		self.last_tick_at.unwrap_or(self.created_at)
	}
}

/// The funding a top-up job holds, if any.
fn top_up(job: Job) -> Option<AdoptedFunding> {
	if job.way_home {
		return None;
	}
	let failed = job.phase == "failed";
	// A failed job clears when it saw the funds once its key is empty, and
	// may keep the deposit it first saw; a done one holds what it converted.
	let seen = job.done ||
		job.state.funds_seen_at.is_some() ||
		(!failed && job.deposit_seen.is_some());
	let received_at_ms = job.state.funds_seen_at.unwrap_or(job.created_at);
	// The host holds a registered claim whether or not the job then failed.
	let registered = job
		.claim
		.as_ref()
		.filter(|claim| claim.phase == "claiming")
		.and_then(Claim::registered);
	let claimed = job.claim.as_ref().filter(|claim| claim.phase == "claimed");
	let progress = match (claimed, registered, seen) {
		// What the host minted is the top-up, whatever became of the job.
		(Some(claim), ..) => AdoptedProgress::Delivered {
			received_at_ms,
			credited: units(claim.amount.as_deref())?,
			at_ms: claim.at.filter(|at| *at > 0).unwrap_or(job.ended_at_ms()),
		},
		(None, Some((top_up_id, amount)), _) => {
			AdoptedProgress::Crediting { received_at_ms, top_up_id, amount }
		},
		(None, None, true) => AdoptedProgress::PaymentReceived {
			at_ms: received_at_ms,
			// A job waiting on its deposit holds how final it saw it; one
			// past that step acted on a final one.
			finalized: failed ||
				job.phase != "await-native" ||
				job.deposit_seen.as_ref().is_none_or(|deposit| deposit.finalized),
		},
		(None, None, false) if failed => self::failed(&job),
		(None, None, false) => AdoptedProgress::NotStarted,
	};
	Some(AdoptedFunding {
		intent: job.session_id,
		direction: FundingDirection::In,
		amount: units(job.settle_amount.as_deref())?,
		opened_at_ms: job.created_at,
		progress,
	})
}

/// The funding a withdrawal job holds, if any. `homes` holds the claim the
/// host has for each way home, by the session id of its top-up job.
fn withdrawal(job: Job, homes: &HashMap<String, ([u8; 32], u128)>) -> Option<AdoptedFunding> {
	let amount = units(job.amount.as_deref())?;
	if job.done {
		return Some(AdoptedFunding {
			progress: AdoptedProgress::PaidOut {
				released_at_ms: job.state.funds_seen_at.unwrap_or(job.created_at),
				at_ms: job.ended_at_ms(),
			},
			intent: job.session_id,
			direction: FundingDirection::Out,
			amount,
			opened_at_ms: job.created_at,
		});
	}
	// The whole payment going home through a claim the host holds.
	let home = job
		.residue
		.as_ref()
		.filter(|residue| residue.whole)
		.and_then(|residue| homes.get(residue.session_id.as_deref()?))
		.filter(|(_, refund)| *refund <= amount);
	let progress = match (job.state.funds_seen_at, home) {
		(Some(released_at_ms), Some(&(top_up_id, amount))) => AdoptedProgress::Refunding {
			released_at_ms,
			reason: job.failure.unwrap_or_default(),
			top_up_id,
			amount,
		},
		(Some(at_ms), None) => AdoptedProgress::Released { at_ms },
		(None, _) if job.phase == "failed" => failed(&job),
		(None, _) => AdoptedProgress::NotStarted,
	};
	Some(AdoptedFunding {
		intent: job.session_id,
		direction: FundingDirection::Out,
		amount,
		opened_at_ms: job.created_at,
		progress,
	})
}

/// An amount getcash wrote as a decimal string, when it is one above zero.
fn units(amount: Option<&str>) -> Option<u128> {
	amount?.parse().ok().filter(|amount| *amount > 0)
}

/// A 32-byte id getcash wrote as hex, with or without `0x`.
fn id(hex: &str) -> Option<[u8; 32]> {
	hex::decode(hex.strip_prefix("0x").unwrap_or(hex)).ok()?.try_into().ok()
}

#[cfg(test)]
mod tests;
