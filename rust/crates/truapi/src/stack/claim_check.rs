//! The check of the stack's DUB before a username claim, which a native host
//! runs before it builds a runtime.

use core::time::Duration;

use futures::future::{self, Either};

use super::{
	StackRefresh, StackServices,
	dub_attester::{self, PeopleStorage},
	fetcher::StackFetcher,
};
use crate::time::Timer;

/// How long the check of a claim may take, from asking the DUB to the
/// answer.
pub const CLAIM_CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// The end of [`CLAIM_CHECK_TIMEOUT`] the descriptor fetch keeps for itself,
/// so a DUB or People that never answers still leaves it time to run.
const FETCH_SHARE: Duration = Duration::from_secs(10);

/// Why the check of the stack's DUB stops a username claim.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum DubCheckError {
	/// People holds no attestations for the attester the DUB named, as after
	/// People is wiped and before the DUB is attested again. People refuses
	/// the usernames such a DUB attests, so the claim would fail.
	#[error("People holds no attestations for the DUB's attester 0x{}", hex::encode(attester))]
	OutOfService {
		/// The account the DUB gave as its attester.
		attester: [u8; 32],
	},
	/// The DUB could not be asked, or its answer named no attester, so there
	/// is no attester to claim with.
	#[error("the DUB's attester could not be read: {reason}")]
	Unreachable {
		/// Why the attester could not be read.
		reason: String,
	},
	/// The copy of the stack the host's next start reads names other services
	/// than the check met: another DUB, or, when People holds no
	/// attestations, another People chain than the one that answered. The
	/// claim may go through after a restart.
	#[error("the host's next start reads another DUB or People chain")]
	RestartRequired,
}

/// Checks the DUB of `services`, which the host's own features took at
/// launch, before a username claim, and returns the attester the claim names.
///
/// Asks the DUB for its attester through `fetcher`, then People, through
/// `people`, for the attester's attestations and the genesis hash of the
/// chain it reads. When People cannot be read, or holds attestations, the
/// claim goes ahead and People decides.
///
/// When People holds none, fetches the descriptor of `stack` through
/// `fetcher` before it refuses. People's answer counts only when the chain
/// the host reads is the People chain of `services` or of the copy the next
/// start reads; otherwise the claim goes ahead. Fails with
/// [`DubCheckError::RestartRequired`] when that copy names another DUB than
/// `services`, or another People chain than the one that answered, and with
/// [`DubCheckError::OutOfService`] otherwise.
///
/// When the DUB cannot be asked or names no attester, fetches the descriptor
/// too, as the operator may have moved the DUB. Fails with
/// [`DubCheckError::RestartRequired`] when the copy the next start reads
/// names another DUB, and with [`DubCheckError::Unreachable`] otherwise.
///
/// Without `stack`, as when it could not be loaded, nothing is fetched and
/// only the People chain of `services` counts. Answers within
/// [`CLAIM_CHECK_TIMEOUT`], which all the steps share. The DUB and People
/// have until its last [`FETCH_SHARE`], which the fetch keeps: a DUB that has
/// not answered by then counts as unreachable, and People that has not
/// answered lets the claim go ahead. A fetch still out at the end leaves the
/// decision to the copies the core already holds.
pub async fn check_dub_for_claim(
	services: &StackServices,
	stack: Option<&StackRefresh>,
	fetcher: &dyn StackFetcher,
	people: &dyn PeopleStorage,
	timer: &dyn Timer,
) -> Result<[u8; 32], DubCheckError> {
	let ends = timer.now() + CLAIM_CHECK_TIMEOUT;
	let asks_end = ends - FETCH_SHARE;
	let out_of_time =
		|| format!("no answer within {}s", (CLAIM_CHECK_TIMEOUT - FETCH_SHARE).as_secs());

	let asked = within(asks_end, timer, ask_attester(&services.dub, fetcher, timer)).await;
	let attester = match asked.unwrap_or_else(|| Err(out_of_time())) {
		Ok(attester) => attester,
		Err(reason) => {
			let next_start = fetch_next_start(stack, fetcher, ends, timer).await;
			return match next_start {
				Some(next) if next.dub != services.dub => Err(DubCheckError::RestartRequired),
				Some(_) | None => Err(DubCheckError::Unreachable { reason }),
			};
		},
	};

	let read = within(asks_end, timer, read_people(attester, people, timer)).await;
	let (host_people, attestations_left) = match read.unwrap_or_else(|| Err(out_of_time())) {
		Ok(read) => read,
		Err(reason) => {
			tracing::debug!("the claim goes ahead without People's answer: {reason}");
			return Ok(attester);
		},
	};
	if attestations_left > 0 {
		return Ok(attester);
	}

	let next_start = fetch_next_start(stack, fetcher, ends, timer).await;
	let names_it_people = |copy: &StackServices| copy.people_genesis() == Some(host_people);
	let launch_names_it = names_it_people(services);
	let next_start_names_it = next_start.as_ref().is_some_and(names_it_people);
	if !launch_names_it && !next_start_names_it {
		tracing::debug!(
			"the claim goes ahead: the host reads 0x{}, which the stack does not name as People",
			hex::encode(host_people)
		);
		return Ok(attester);
	}
	match next_start {
		Some(next) if next.dub != services.dub || !next_start_names_it => {
			Err(DubCheckError::RestartRequired)
		},
		Some(_) | None => Err(DubCheckError::OutOfService { attester }),
	}
}

/// The attester the DUB at `dub` names, asked through `fetcher`. Fails with
/// why it named none.
async fn ask_attester(
	dub: &str,
	fetcher: &dyn StackFetcher,
	timer: &dyn Timer,
) -> Result<[u8; 32], String> {
	let url = dub_attester::attester_url(dub).ok_or_else(|| format!("{dub} is not a URL"))?;
	dub_attester::ask_attester(&url, fetcher, timer).await
}

/// The genesis hash of the chain `people` reads, and the attestations
/// `attester` has left there. Fails with why either could not be read.
async fn read_people(
	attester: [u8; 32],
	people: &dyn PeopleStorage,
	timer: &dyn Timer,
) -> Result<([u8; 32], u32), String> {
	let (genesis, attestations_left) = futures::join!(
		dub_attester::read_genesis(people, timer),
		dub_attester::read_attestations(attester, people, timer),
	);
	Ok((genesis?, attestations_left?))
}

/// Fetches the descriptor of `stack` through `fetcher`, giving up once
/// `timer` reaches `ends`, then gives the services the host's next start
/// takes. `None` without `stack`, or, logged, when that copy lacks a service
/// the host needs.
async fn fetch_next_start(
	stack: Option<&StackRefresh>,
	fetcher: &dyn StackFetcher,
	ends: Duration,
	timer: &dyn Timer,
) -> Option<StackServices> {
	let stack = stack?;
	if within(ends, timer, stack.fetch_now(fetcher)).await.is_none() {
		tracing::debug!("the stack was not fetched before the claim's check ran out of time");
	}
	stack
		.next_start_services()
		.inspect_err(|error| {
			tracing::debug!("the copy the next start reads cannot run the host: {error}");
		})
		.ok()
}

/// `step`'s outcome, or `None` once `timer` reaches `ends`. A step that
/// starts after `ends` is never polled.
async fn within<T>(ends: Duration, timer: &dyn Timer, step: impl Future<Output = T>) -> Option<T> {
	let left = ends.saturating_sub(timer.now());
	match future::select(timer.sleep(left), core::pin::pin!(step)).await {
		Either::Left(((), _)) => None,
		Either::Right((outcome, _)) => Some(outcome),
	}
}

#[cfg(test)]
mod tests;
