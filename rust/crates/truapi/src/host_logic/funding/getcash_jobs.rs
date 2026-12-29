//! getcash's stored job records, read as funding for the core to adopt.
//!
//! getcash's worker keeps one JSON object per kind of job in its product
//! storage, each a map from session id to job record: top-ups under
//! [`TOP_UPS_KEY`] and withdrawals under [`WITHDRAWALS_KEY`]. A record says
//! which phase the job is in and what the worker saw on its disposable key.
//!
//! Only jobs that are still owed something become funding: one that finished,
//! or failed before any money reached its key, is history. Each is read to
//! the furthest point that changes how the core treats the session, and the
//! rest of its progress is getcash's to report once it is handed the session:
//!
//! | Job | Funding |
//! | --- | --- |
//! | Top-up, no deposit seen | Not started |
//! | Top-up, deposit seen, also when it then failed | Payment received |
//! | Top-up, claim registered with the host, also when it then failed | Crediting that top-up |
//! | Top-up, claimed | None |
//! | Withdrawal, no payment seen | Not started |
//! | Withdrawal, payment seen, also when it then failed | Released |
//! | Withdrawal, whole payment going home on a claim registered with the host | Refunding through that top-up |
//! | Withdrawal, done | None |
//! | Any job that failed with nothing on its key | None |
//!
//! A withdrawal sends what a sale left on its key home through a top-up job
//! of its own, which is part of that withdrawal and never funding.
//!
//! What getcash finished is read from the host's own records instead, by
//! [`history`]: the top-ups it settled and the payments it made for getcash.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;
use truapi::latest::FundingDirection;

use super::{AdoptedFunding, AdoptedProgress, nothing_moved};

/// The product storage key getcash keeps its top-up jobs under.
pub const TOP_UPS_KEY: &str = "getsome.funding.jobs";
/// The product storage key getcash keeps its withdrawal jobs under.
pub const WITHDRAWALS_KEY: &str = "getsome.withdraw.jobs";
/// Most jobs of one kind read as funding, the newest kept, so a store that
/// grew without bound cannot open sessions without bound.
pub const JOBS_LIMIT: usize = 64;
/// Most of the host's records of one kind read as history, the newest kept.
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
	/// How a withdrawal's key goes home.
	residue: Option<Residue>,
	/// The key a withdrawal's payment from the user's balance is sent to, as
	/// hex.
	key_public_key_hex: Option<String>,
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
	/// What it asks to credit, as a decimal string.
	amount: Option<String>,
}

/// A stored value that is not a map of getcash jobs, so what it owes the
/// user cannot be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("getcash's stored jobs under {key} are not a map of jobs")]
pub struct UnreadableJobs {
	/// The product storage key the value is kept under.
	pub key: &'static str,
}

/// The funding getcash's stored jobs still owe the user, oldest first:
/// `top_ups` and `withdrawals` are the values under [`TOP_UPS_KEY`] and
/// [`WITHDRAWALS_KEY`], when the store holds them. A value that is not a map
/// of jobs is an error, as reading it as none would drop what it owes. A
/// record in the map that does not read as a job of the version this knows
/// is passed over and logged.
pub fn pending(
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

/// A top-up the host settled for getcash, as the host recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct SettledTopUp {
	/// The id getcash registered it under, as hex.
	pub id: String,
	/// Amount it asked to credit, in payment balance units.
	pub amount: u128,
	/// When the host began following it, in Unix milliseconds.
	pub started_at_ms: u64,
	/// Amount credited to the user's balance, zero when nothing was.
	pub credited: u128,
}

/// A payment from the user's balance the host settled for getcash, as the
/// host recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct SettledPayment {
	/// The id getcash requested it under.
	pub id: String,
	/// Amount it asked for, in payment balance units.
	pub amount: u128,
	/// The account it was sent to.
	pub destination: Vec<u8>,
	/// When getcash requested it, in Unix milliseconds.
	pub created_at_ms: u64,
	/// When the host settled it, in Unix milliseconds.
	pub settled_at_ms: u64,
	/// Amount that left the user's balance, zero when the payment failed.
	pub paid: u128,
}

/// The history in what the host recorded for getcash, oldest first: each of
/// `top_ups` as a top-up delivered for what it credited, or failed when it
/// credited nothing, and each of `payments` as a withdrawal paid out for what
/// left the balance, or failed when nothing did. At most [`HISTORY_LIMIT`] of
/// each are read, the newest.
///
/// A record that belongs to a job the core holds is left out, as that job's
/// session is its history: `held` says whether the core holds the job with a
/// given session id, and a job's records are the top-up its claim is
/// registered under, the top-up carrying a withdrawal's key home, and the
/// payment sent to a withdrawal's key. `top_up_jobs` and `withdrawal_jobs`
/// are getcash's stored jobs, as [`pending`] takes them.
pub fn history(
	top_up_jobs: Option<&[u8]>,
	withdrawal_jobs: Option<&[u8]>,
	mut top_ups: Vec<SettledTopUp>,
	mut payments: Vec<SettledPayment>,
	held: impl Fn(&str) -> bool,
) -> Result<Vec<AdoptedFunding>, UnreadableJobs> {
	let top_up_jobs = jobs(top_up_jobs, TOP_UPS_KEY, TOP_UP_RECORD)?;
	let withdrawal_jobs: Vec<Job> = jobs(withdrawal_jobs, WITHDRAWALS_KEY, WITHDRAWAL_RECORD)?
		.into_iter()
		.filter(|job| held(&job.session_id))
		.collect();
	let homes: HashSet<&str> = withdrawal_jobs
		.iter()
		.filter_map(|job| job.residue.as_ref()?.session_id.as_deref())
		.collect();
	let claims: HashSet<[u8; 32]> = top_up_jobs
		.iter()
		.filter(|job| held(&job.session_id) || homes.contains(job.session_id.as_str()))
		.filter_map(|job| id(job.claim.as_ref()?.id.as_deref()?))
		.collect();
	let keys: HashSet<Vec<u8>> = withdrawal_jobs
		.iter()
		.filter_map(|job| bytes(job.key_public_key_hex.as_deref()?))
		.collect();

	top_ups.retain(|top_up| !id(&top_up.id).is_some_and(|id| claims.contains(&id)));
	payments.retain(|payment| !keys.contains(&payment.destination));
	top_ups.sort_by_key(|top_up| core::cmp::Reverse(top_up.started_at_ms));
	payments.sort_by_key(|payment| core::cmp::Reverse(payment.created_at_ms));
	if top_ups.len() > HISTORY_LIMIT || payments.len() > HISTORY_LIMIT {
		tracing::warn!(
			top_ups = top_ups.len(),
			payments = payments.len(),
			"more getcash records than are read as history"
		);
	}

	let delivered = top_ups.into_iter().take(HISTORY_LIMIT).map(|top_up| AdoptedFunding {
		intent: format!("top-up:{}", top_up.id),
		direction: FundingDirection::In,
		amount: top_up.amount,
		opened_at_ms: top_up.started_at_ms,
		progress: match top_up.credited {
			0 => AdoptedProgress::Failed {
				reason: nothing_moved(FundingDirection::In),
				at_ms: top_up.started_at_ms,
			},
			credited => AdoptedProgress::Delivered {
				received_at_ms: top_up.started_at_ms,
				credited,
				at_ms: top_up.started_at_ms,
			},
		},
	});
	let paid = payments.into_iter().take(HISTORY_LIMIT).map(|payment| AdoptedFunding {
		intent: format!("payment:{}", payment.id),
		direction: FundingDirection::Out,
		amount: if payment.paid == 0 { payment.amount } else { payment.paid },
		opened_at_ms: payment.created_at_ms,
		progress: match payment.paid {
			0 => AdoptedProgress::Failed {
				reason: nothing_moved(FundingDirection::Out),
				at_ms: payment.settled_at_ms,
			},
			_ => AdoptedProgress::PaidOut {
				released_at_ms: payment.settled_at_ms,
				at_ms: payment.settled_at_ms,
			},
		},
	});
	let mut funding: Vec<AdoptedFunding> = delivered.chain(paid).collect();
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

/// At most [`JOBS_LIMIT`] of `funding`: every job whose money moved before
/// any that has not started, and within each the newest.
fn within_limit(mut funding: Vec<AdoptedFunding>) -> Vec<AdoptedFunding> {
	funding.sort_by_key(|funding| {
		(funding.progress == AdoptedProgress::NotStarted, core::cmp::Reverse(funding.opened_at_ms))
	});
	if funding.len() > JOBS_LIMIT {
		tracing::warn!(jobs = funding.len(), "more getcash jobs than are read as funding");
		funding.truncate(JOBS_LIMIT);
	}
	funding
}

/// The funding a top-up job still owes, if any.
fn top_up(job: Job) -> Option<AdoptedFunding> {
	let claim_phase = job.claim.as_ref().map(|claim| claim.phase.as_str());
	if job.way_home || claim_phase == Some("claimed") {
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
	let progress = match (registered, seen) {
		(Some((top_up_id, amount)), _) => {
			AdoptedProgress::Crediting { received_at_ms, top_up_id, amount }
		},
		(None, true) => AdoptedProgress::PaymentReceived {
			at_ms: received_at_ms,
			// A job waiting on its deposit holds how final it saw it; one
			// past that step acted on a final one.
			finalized: failed ||
				job.phase != "await-native" ||
				job.deposit_seen.as_ref().is_none_or(|deposit| deposit.finalized),
		},
		(None, false) if failed => return None,
		(None, false) => AdoptedProgress::NotStarted,
	};
	Some(AdoptedFunding {
		intent: job.session_id,
		direction: FundingDirection::In,
		amount: units(job.settle_amount.as_deref())?,
		opened_at_ms: job.created_at,
		progress,
	})
}

/// The funding a withdrawal job still owes, if any. `homes` holds the claim
/// the host has for each way home, by the session id of its top-up job.
fn withdrawal(job: Job, homes: &HashMap<String, ([u8; 32], u128)>) -> Option<AdoptedFunding> {
	if job.done {
		return None;
	}
	let amount = units(job.amount.as_deref())?;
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
		(None, _) if job.phase == "failed" => return None,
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
	bytes(hex)?.try_into().ok()
}

/// Bytes getcash wrote as hex, with or without `0x`.
fn bytes(hex: &str) -> Option<Vec<u8>> {
	hex::decode(hex.strip_prefix("0x").unwrap_or(hex)).ok()
}

#[cfg(test)]
mod tests;
