//! Checks the stack's DUB before a username claim, for a native host that has
//! no runtime yet.

use core::time::Duration;

use super::{
	StackRefresh, StackServices,
	dub_attester::{self, DubReadError, PeopleStorage},
	fetcher::StackFetcher,
};
use crate::time::{self, Timer};

/// How long the claim check may take, counted from asking the DUB.
pub const CLAIM_CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// The last part of [`CLAIM_CHECK_TIMEOUT`], kept for the descriptor fetch even
/// when the DUB or People never answers.
const FETCH_SHARE: Duration = Duration::from_secs(10);

/// Why the DUB check stops a username claim.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum DubCheckError {
	/// People has no attestations left for the DUB's attester and would refuse
	/// the claim. That happens after a People wipe, until the DUB is attested
	/// again.
	#[error("People holds no attestations for the DUB's attester 0x{}", hex::encode(attester))]
	OutOfService {
		/// The account the DUB gave as its attester.
		attester: [u8; 32],
	},
	/// The DUB could not be asked, or named no attester.
	#[error("the DUB's attester could not be read: {reason}")]
	Unreachable {
		/// Why the attester could not be read.
		reason: String,
	},
	/// The host's next start would use another DUB, or, when People holds no
	/// attestations, another People chain than the one that answered. The claim
	/// may go through after a restart.
	#[error("the host's next start reads another DUB or People chain")]
	RestartRequired,
}

/// Checks the DUB of `services`, which the host's own features took at launch,
/// and returns the attester to claim with.
///
/// Asks the DUB for its attester through `fetcher`, then reads the attester's
/// attestations and the chain's genesis hash through `people`. If People can't
/// be read or holds attestations, the claim goes ahead and People decides.
/// People's answer counts only on the People chain of `services` or of the copy
/// the next start reads.
///
/// Before it fails, it fetches the descriptor of `stack`, since the operator
/// may have moved the DUB. It fails with [`DubCheckError::RestartRequired`]
/// when the copy the next start reads names another DUB, or, when People holds
/// none, another People chain than the one that answered. Otherwise it fails
/// with [`DubCheckError::Unreachable`] or [`DubCheckError::OutOfService`].
///
/// Without `stack`, nothing is fetched and only the People chain of `services`
/// counts. All steps share [`CLAIM_CHECK_TIMEOUT`]. The DUB and People get all
/// but its last [`FETCH_SHARE`]: a DUB still silent by then counts as
/// unreachable, and a silent People lets the claim go ahead. A fetch that runs
/// out of time leaves the decision to the copies the core already holds.
pub async fn check_dub_for_claim(
	services: &StackServices,
	stack: Option<&StackRefresh>,
	fetcher: &impl StackFetcher,
	people: &impl PeopleStorage,
	timer: &impl Timer,
) -> Result<[u8; 32], DubCheckError> {
	let ends = timer.now() + CLAIM_CHECK_TIMEOUT;
	let asks_end = ends - FETCH_SHARE;
	let left = |end: Duration| end.saturating_sub(timer.now());
	let out_of_time =
		|| DubReadError::OutOfTime { secs: (CLAIM_CHECK_TIMEOUT - FETCH_SHARE).as_secs() };

	let asked =
		time::within_on(timer, left(asks_end), ask_attester(&services.dub, fetcher, timer)).await;
	let attester = match asked.unwrap_or_else(|| Err(out_of_time())) {
		Ok(attester) => attester,
		Err(error) => {
			let next_start = fetch_next_start(stack, fetcher, ends, timer).await;
			return match next_start {
				Some(next) if next.dub != services.dub => Err(DubCheckError::RestartRequired),
				Some(_) | None => Err(DubCheckError::Unreachable { reason: error.to_string() }),
			};
		},
	};

	let read = time::within_on(timer, left(asks_end), people_answer(attester, people, timer)).await;
	let PeopleAnswer { genesis: host_people, attestations_left } =
		match read.unwrap_or_else(|| Err(out_of_time())) {
			Ok(answer) => answer,
			Err(error) => {
				tracing::debug!("the claim goes ahead without People's answer: {error}");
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

/// Asks the DUB at `dub` for its attester. Fails with the reason it gave none.
async fn ask_attester(
	dub: &str,
	fetcher: &impl StackFetcher,
	timer: &impl Timer,
) -> Result<[u8; 32], DubReadError> {
	let url = dub_attester::attester_url(dub)
		.ok_or_else(|| DubReadError::NotAUrl { dub: dub.to_owned() })?;
	dub_attester::ask_attester(&url, fetcher, timer).await
}

/// What a People chain answered about the DUB's attester.
struct PeopleAnswer {
	/// The chain's genesis hash.
	genesis: [u8; 32],
	/// The attestations the attester has left there.
	attestations_left: u32,
}

/// The genesis hash of the chain `people` reads, and the attestations
/// `attester` has left there.
async fn people_answer(
	attester: [u8; 32],
	people: &impl PeopleStorage,
	timer: &impl Timer,
) -> Result<PeopleAnswer, DubReadError> {
	let (genesis, attestations_left) = futures::join!(
		dub_attester::read_genesis(people, timer),
		dub_attester::read_attestations(attester, people, timer),
	);
	Ok(PeopleAnswer { genesis: genesis?, attestations_left: attestations_left? })
}

/// Fetches the descriptor of `stack` until `ends`, then returns the services
/// the host's next start takes. `None` without `stack`, or when that copy lacks
/// a service the host needs.
async fn fetch_next_start(
	stack: Option<&StackRefresh>,
	fetcher: &impl StackFetcher,
	ends: Duration,
	timer: &impl Timer,
) -> Option<StackServices> {
	let stack = stack?;
	let left = ends.saturating_sub(timer.now());
	if time::within_on(timer, left, stack.fetch_now(fetcher)).await.is_none() {
		tracing::debug!("the stack was not fetched before the claim's check ran out of time");
	}
	stack
		.next_start_services()
		.inspect_err(|error| {
			tracing::debug!("the copy the next start reads cannot run the host: {error}");
		})
		.ok()
}

#[cfg(test)]
mod tests;
