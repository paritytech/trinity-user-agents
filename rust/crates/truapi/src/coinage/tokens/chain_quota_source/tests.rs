use core::sync::atomic::Ordering;

use futures::{FutureExt, executor::block_on};

use super::*;
use crate::{
	coinage::{
		chain::FreeTokenLimits,
		testing::{
			FINALIZED_HASH, FakeChain, LonePerson, NoPerson, PERSON_RING, people_chain, person_ring,
		},
	},
	runtime::membership::MemberInclusion,
};

/// How many keys a page of a ring lists.
const PAGE_SIZE: u32 = 255;

const PERIOD: u32 = 9;

/// The chain once the person is in their ring, with 5 tokens for a member of People and
/// 2 for one of LitePeople.
fn chain_with_person(person: &LonePerson) -> Arc<FakeChain> {
	let chain = Arc::<FakeChain>::default();
	person.join(&chain);
	*chain.free_tokens.lock() = Some(FreeTokenLimits { people: 5, lite_people: 2 });
	chain
}

fn read_quota(
	chain: &Arc<FakeChain>,
	personhood: Arc<dyn PersonhoodSource>,
) -> Result<UnloadQuota, ReadFailed> {
	let source = ChainQuotaSource::new(people_chain(chain), personhood, PAGE_SIZE);
	block_on(source.read_quota(PERIOD, None))
}

/// A token of another period has another alias, so it does not count as used now.
#[test]
fn the_quota_has_the_allowance_of_the_collection_and_the_used_slots_of_the_period() {
	let person = Arc::new(LonePerson);
	let chain = chain_with_person(&person);
	let collection = PersonhoodCollection::People;
	let used = [(PERIOD, 1), (PERIOD, 3), (PERIOD - 1, 0)];
	for (period, slot) in used {
		let alias = person.token_alias(TokenId::new(collection, period, slot));
		chain.best_state.consumed_tokens.lock().insert((period, alias));
	}

	let quota = read_quota(&chain, person).unwrap();

	let tokens = MemberTokens::new(PERSON_RING, 5, [1, 3].into());
	assert_eq!(quota, UnloadQuota::of_member(PERIOD, tokens));
}

/// The chain has answered, so a payment that needs a token is refused at once. It does not
/// wait for a token until its deadline.
#[test]
fn a_person_whom_no_ring_can_prove_has_no_tokens() {
	let person = Arc::new(LonePerson);
	let chain = chain_with_person(&person);
	let without_tokens = Ok(UnloadQuota::without_membership(PERIOD));

	*chain.best_state.person.lock() = None;
	assert_eq!(read_quota(&chain, person.clone()), without_tokens);
	chain.set_person(MemberInclusion::Onboarding);
	assert_eq!(read_quota(&chain, person.clone()), without_tokens);
	let ring = person_ring(0);
	chain.set_person(MemberInclusion::Included { page: 0, position: 0, ring });
	assert_eq!(read_quota(&chain, person), without_tokens, "the root is not built yet");
}

/// If this read as "no tokens", an unload would end at its deadline although the person has
/// some.
#[test]
fn a_failed_read_is_not_a_person_without_tokens() {
	let person = Arc::new(LonePerson);
	let chain = chain_with_person(&person);

	assert_eq!(read_quota(&chain, Arc::new(NoPerson)), Err(ReadFailed), "no keys");
	chain.failing.store(true, Ordering::SeqCst);
	assert_eq!(read_quota(&chain, person), Err(ReadFailed), "no connection");
}

/// A build decides everything at one block. Read at another one, of a node that is behind,
/// the person could be missing, and the unload would end without a token.
#[test]
fn a_build_gets_the_quota_of_the_block_that_it_names() {
	let person = Arc::new(LonePerson);
	let chain = chain_with_person(&person);
	chain.split_finalized_state();
	let source = ChainQuotaSource::new(people_chain(&chain), person, PAGE_SIZE);
	let heads = block_on(source.people.coinage.heads()).unwrap();
	assert_eq!(heads.finalized.hash, FINALIZED_HASH);

	let at_finalized = block_on(source.read_quota(PERIOD, Some(heads.finalized)));
	let at_best = block_on(source.read_quota(PERIOD, Some(heads.best)));

	assert_eq!(at_finalized, Ok(UnloadQuota::without_membership(PERIOD)));
	let tokens = MemberTokens::new(PERSON_RING, 5, BTreeSet::new());
	assert_eq!(at_best, Ok(UnloadQuota::of_member(PERIOD, tokens)));
}

/// Each step is several requests to a node. With 300 milliseconds a request, reads that wait
/// for each other without need took so long that no unload was ever built.
#[test]
fn the_quota_is_read_in_two_steps_at_a_block_that_is_known() {
	let person = Arc::new(LonePerson);
	let chain = chain_with_person(&person);
	let source = ChainQuotaSource::new(people_chain(&chain), person, PAGE_SIZE);
	let best = block_on(source.people.coinage.heads()).unwrap().best;

	let mut read = source.read_quota(PERIOD, Some(best));
	let mut steps = 0;
	while read.as_mut().now_or_never().is_none() {
		steps += 1;
	}

	assert_eq!(steps, 2, "the rings and the allowance, then the used tokens");
}
