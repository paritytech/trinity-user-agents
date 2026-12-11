use std::sync::Arc;

use parity_scale_codec::Encode;
use serde_json::Value;
use sp_crypto_hashing::{blake2_128, twox_64, twox_128};
use trinity_stack::Pointer;
use truapi::latest::GenericError;

use super::*;
use crate::{
	stack::{ReservedValuesPolicy, StackFetchRequest, StackFetchResponse},
	store::{Db, open_memory_core_db},
	test_support::{
		ANSWER_WAIT, TEST_STACK_DUB, TEST_STACK_PEOPLE, TEST_STACK_WIPED_PEOPLE, finish,
		published_test_descriptor, sign_test_descriptor, with_host_services,
	},
	time::{ManualTimer, SystemClock},
};

/// The account the DUB gives as its attester.
const ATTESTER: [u8; 32] = [0xa7; 32];

/// A DUB a newer copy of the stack may name instead of [`TEST_STACK_DUB`].
const OTHER_DUB: &str = "https://other-dub.test.invalid/";

/// The test stack published at `sequence`, with People on `people` and its
/// DUB at `dub`.
fn copy(sequence: u32, people: [u8; 32], dub: &str) -> Value {
	let generation = if people == TEST_STACK_PEOPLE { "first" } else { "second" };
	with_host_services(published_test_descriptor(sequence, generation, people), dub)
}

/// The copy the host's build bundles and launched with.
fn bundled() -> Value {
	copy(1, TEST_STACK_PEOPLE, TEST_STACK_DUB)
}

/// What the stack's server does with a fetch of the descriptor.
#[derive(Clone)]
enum Server {
	Serves(Value),
	Down,
	Hangs,
}

/// What the host, People and the stack's server answer during one claim's
/// check, by a host launched on [`bundled`].
#[derive(Clone)]
struct Claim {
	/// A copy the core stored after the host launched, if any.
	stored: Option<Value>,
	server: Server,
	dub_up: bool,
	/// The genesis hash of the chain the host reads as People, or `None` when
	/// that chain holds no hash for block 0.
	people: Option<[u8; 32]>,
	/// What that chain holds for [`ATTESTER`]'s attestations.
	attestations: Result<Option<Vec<u8>>, String>,
	/// Whether the stack loads from the core database.
	stack_loads: bool,
}

impl Default for Claim {
	fn default() -> Self {
		Self {
			stored: None,
			server: Server::Serves(bundled()),
			dub_up: true,
			people: Some(TEST_STACK_PEOPLE),
			attestations: Ok(Some(3u32.encode())),
			stack_loads: true,
		}
	}
}

impl Claim {
	/// A claim whose People holds no attestations for [`ATTESTER`].
	fn unattested() -> Self {
		Self { attestations: Ok(Some(0u32.encode())), ..Self::default() }
	}
}

#[async_trait::async_trait]
impl StackFetcher for Claim {
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchResponse, GenericError> {
		if request.url.ends_with("/api/v1/attester") {
			if !self.dub_up {
				return Err(GenericError::from("the DUB is down".to_owned()));
			}
			let answer = format!(r#"{{"attester":"0x{}"}}"#, hex::encode(ATTESTER));
			return Ok(StackFetchResponse::Document { bytes: answer.into_bytes(), etag: None });
		}
		match &self.server {
			Server::Serves(copy) => {
				Ok(StackFetchResponse::Document { bytes: sign_test_descriptor(copy).1, etag: None })
			},
			Server::Down => Err(GenericError::from("the stack's server is down".to_owned())),
			Server::Hangs => core::future::pending().await,
		}
	}
}

#[async_trait::async_trait]
impl PeopleStorage for Claim {
	async fn storage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, GenericError> {
		let block = 0u32.to_le_bytes();
		let genesis_key =
			[twox_128(b"System").as_slice(), &twox_128(b"BlockHash"), &twox_64(&block), &block]
				.concat();
		let allowance_key = [
			twox_128(b"PeopleLite").as_slice(),
			&twox_128(b"AttestationAllowance"),
			&blake2_128(&ATTESTER),
			&ATTESTER,
		]
		.concat();
		if key == genesis_key {
			return Ok(self.people.map(Vec::from));
		}
		if key == allowance_key {
			return self.attestations.clone().map_err(GenericError::from);
		}
		Ok(None)
	}
}

/// The bundled stack, started from what `db` holds.
fn launch(db: &Db) -> StackRefresh {
	let (link, bundled) = sign_test_descriptor(&bundled());
	futures::executor::block_on(StackRefresh::load(
		Pointer::from_link(&link).expect("test link is a stack link"),
		&bundled,
		ReservedValuesPolicy::default(),
		Box::new(db.clone()),
		Arc::new(ManualTimer::default()),
		Box::new(SystemClock),
	))
	.expect("the bundled copy runs")
}

/// The services the host launched with, and the stack the check runs on,
/// once the core stored `claim`'s copy.
fn launched(claim: &Claim) -> (StackServices, Option<StackRefresh>) {
	let db = open_memory_core_db();
	let services = launch(&db).next_start_services().expect("the bundled copy names every service");
	if let Some(stored) = &claim.stored {
		let storing = Claim { server: Server::Serves(stored.clone()), ..claim.clone() };
		futures::executor::block_on(launch(&db).fetch_now(&storing));
	}
	(services, claim.stack_loads.then(|| launch(&db)))
}

fn check(claim: Claim) -> Result<[u8; 32], DubCheckError> {
	let (services, stack) = launched(&claim);
	let timer = ManualTimer::default();
	futures::executor::block_on(check_dub_for_claim(
		&services,
		stack.as_ref(),
		&claim,
		&claim,
		&timer,
	))
}

/// A claim names the attester the DUB gives. People that holds no
/// attestations for it, whether it has no entry or one at zero, refuses what
/// the DUB attests, so the claim stops before the user signs, even when the
/// stack cannot be loaded to fetch. People that cannot be read, whose genesis
/// hash cannot be read, or whose entry is not a count, is unavailable, not
/// wrong, so the claim goes ahead and People decides. Without an attester
/// from the DUB there is nothing to claim with.
#[test]
fn a_claim_goes_ahead_unless_people_holds_no_attestations_or_the_dub_names_no_attester() {
	let outcomes = [
		check(Claim::default()),
		check(Claim::unattested()),
		check(Claim { attestations: Ok(None), ..Claim::default() }),
		check(Claim { attestations: Err("People is syncing".to_owned()), ..Claim::default() }),
		check(Claim { attestations: Ok(Some(vec![0x01, 0x02])), ..Claim::default() }),
		check(Claim { people: None, ..Claim::unattested() }),
		check(Claim { dub_up: false, ..Claim::default() }),
		check(Claim { stack_loads: false, ..Claim::unattested() }),
	];

	let out_of_service = Err(DubCheckError::OutOfService { attester: ATTESTER });
	assert_eq!(
		outcomes,
		[
			Ok(ATTESTER),
			out_of_service.clone(),
			out_of_service.clone(),
			Ok(ATTESTER),
			Ok(ATTESTER),
			Ok(ATTESTER),
			Err(DubCheckError::Unreachable { reason: "the DUB is down".to_owned() }),
			out_of_service,
		]
	);
}

/// RFC 2 has a host fetch the descriptor again before it refuses a service
/// that answers wrong: the operator may have published a copy that names an
/// attested DUB, or People after its wipe. The claim asks for a restart only
/// when the copy the next start reads names another DUB or People chain, as
/// a copy the core stored earlier may, even when this fetch fails. Otherwise
/// a restart would meet the same DUB on the same People.
#[test]
fn a_refused_claim_fetches_the_stack_and_asks_for_a_restart_when_the_next_start_names_others() {
	let serving = |copy| Claim { server: Server::Serves(copy), ..Claim::unattested() };
	let outcomes = [
		check(serving(copy(2, TEST_STACK_PEOPLE, OTHER_DUB))),
		check(serving(copy(2, TEST_STACK_WIPED_PEOPLE, TEST_STACK_DUB))),
		check(serving(copy(2, TEST_STACK_PEOPLE, TEST_STACK_DUB))),
		check(Claim { server: Server::Down, ..Claim::unattested() }),
		check(Claim {
			stored: Some(copy(2, TEST_STACK_PEOPLE, OTHER_DUB)),
			server: Server::Down,
			..Claim::unattested()
		}),
		check(Claim { stack_loads: false, ..serving(copy(2, TEST_STACK_PEOPLE, OTHER_DUB)) }),
	];

	let out_of_service = Err(DubCheckError::OutOfService { attester: ATTESTER });
	assert_eq!(
		outcomes,
		[
			Err(DubCheckError::RestartRequired),
			Err(DubCheckError::RestartRequired),
			out_of_service.clone(),
			out_of_service.clone(),
			Err(DubCheckError::RestartRequired),
			out_of_service,
		]
	);
}

/// After a wipe, People's endpoints can serve a new chain before the host
/// takes the copy that names it. The host's own chain list may also lag the
/// stack. Either way the host reads a chain other than the People it
/// launched with, so the core fetches the stack before it counts that
/// chain's answer: once the stack names the chain as People, an unattested
/// DUB stops the claim, or asks for a restart onto another DUB. A chain the
/// stack does not name says nothing, and the claim goes ahead.
#[test]
fn a_host_on_another_people_chain_counts_once_the_fetched_stack_names_that_chain() {
	let on_wiped = |claim: Claim| Claim { people: Some(TEST_STACK_WIPED_PEOPLE), ..claim };
	let serving = |copy| on_wiped(Claim { server: Server::Serves(copy), ..Claim::unattested() });
	let outcomes = [
		check(serving(copy(2, TEST_STACK_WIPED_PEOPLE, TEST_STACK_DUB))),
		check(serving(copy(2, TEST_STACK_WIPED_PEOPLE, OTHER_DUB))),
		check(serving(bundled())),
		check(on_wiped(Claim { stack_loads: false, ..Claim::unattested() })),
		check(on_wiped(Claim::default())),
	];

	assert_eq!(
		outcomes,
		[
			Err(DubCheckError::OutOfService { attester: ATTESTER }),
			Err(DubCheckError::RestartRequired),
			Ok(ATTESTER),
			Ok(ATTESTER),
			Ok(ATTESTER),
		]
	);
}

/// A DUB that cannot be reached may have moved, and before a user's first
/// claim no runtime has fetched the stack, so the core fetches it before it
/// fails the claim. A restart helps only when the copy the next start reads,
/// fetched now or stored earlier, names another DUB. A copy that moves only
/// People does not bring the DUB back.
#[test]
fn an_unreachable_dub_fetches_the_stack_and_restarts_only_onto_another_dub() {
	let dub_down = Claim { dub_up: false, ..Claim::default() };
	let serving = |copy| Claim { server: Server::Serves(copy), ..dub_down.clone() };
	let outcomes = [
		check(dub_down.clone()),
		check(serving(copy(2, TEST_STACK_PEOPLE, OTHER_DUB))),
		check(serving(copy(2, TEST_STACK_WIPED_PEOPLE, TEST_STACK_DUB))),
		check(Claim {
			stored: Some(copy(2, TEST_STACK_PEOPLE, OTHER_DUB)),
			server: Server::Down,
			..dub_down.clone()
		}),
		check(Claim { stack_loads: false, ..serving(copy(2, TEST_STACK_PEOPLE, OTHER_DUB)) }),
	];

	let unreachable = Err(DubCheckError::Unreachable { reason: "the DUB is down".to_owned() });
	assert_eq!(
		outcomes,
		[
			unreachable.clone(),
			Err(DubCheckError::RestartRequired),
			unreachable.clone(),
			Err(DubCheckError::RestartRequired),
			unreachable,
		]
	);
}

/// `claim`'s answers, with the DUB's held back until `delay` passes on
/// `timer`.
struct SlowDub<'test> {
	claim: &'test Claim,
	timer: &'test ManualTimer,
	delay: Duration,
}

#[async_trait::async_trait]
impl StackFetcher for SlowDub<'_> {
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchResponse, GenericError> {
		if request.url.ends_with("/api/v1/attester") {
			self.timer.sleep(self.delay).await;
		}
		self.claim.fetch_stack_descriptor(request).await
	}
}

/// The user waits on the check before the claim, so the whole check holds it
/// no longer than the check's limit, however slowly each step answers. A
/// fetch that starts after a slow DUB gets only what is left of the limit,
/// and the claim is refused on People's answer without the copy the fetch
/// would bring.
#[test]
fn a_claim_waits_on_its_steps_together_no_longer_than_the_checks_limit() {
	use futures::FutureExt;

	let claim = Claim { server: Server::Hangs, ..Claim::unattested() };
	let (services, stack) = launched(&claim);
	let timer = ManualTimer::default();
	let dub_wait = CLAIM_CHECK_TIMEOUT / 2;
	let fetcher = SlowDub { claim: &claim, timer: &timer, delay: dub_wait };
	let mut check =
		Box::pin(check_dub_for_claim(&services, stack.as_ref(), &fetcher, &claim, &timer));

	assert!(check.as_mut().now_or_never().is_none(), "the check waits on the DUB");
	timer.advance(dub_wait);
	assert!(check.as_mut().now_or_never().is_none(), "the check waits on the stack's server");
	timer.advance(CLAIM_CHECK_TIMEOUT - dub_wait);

	assert_eq!(check.now_or_never(), Some(Err(DubCheckError::OutOfService { attester: ATTESTER })));
}

/// A DUB the operator moved may leave behind an address that accepts
/// requests and never answers. The DUB and People get only the first part
/// of the check's limit, so the fetch still runs and finds the copy that
/// names the new DUB.
#[test]
fn a_dub_that_never_answers_leaves_the_fetch_time_to_find_a_moved_dub() {
	use futures::FutureExt;

	let claim =
		Claim { server: Server::Serves(copy(2, TEST_STACK_PEOPLE, OTHER_DUB)), ..Claim::default() };
	let (services, stack) = launched(&claim);
	let timer = ManualTimer::default();
	let fetcher = SlowDub { claim: &claim, timer: &timer, delay: CLAIM_CHECK_TIMEOUT };
	let mut check =
		Box::pin(check_dub_for_claim(&services, stack.as_ref(), &fetcher, &claim, &timer));

	assert!(check.as_mut().now_or_never().is_none(), "the check waits on the DUB");
	timer.advance(CLAIM_CHECK_TIMEOUT - FETCH_SHARE);

	assert_eq!(finish(ANSWER_WAIT, check), Err(DubCheckError::RestartRequired));
}
