use core::sync::atomic::Ordering;

use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		chain::FreeTokenLimits,
		testing::{FakeChain, LonePerson, NoPerson, people_chain, person_ring},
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
	block_on(source.read_quota(PERIOD))
}

/// A token of another period has another alias, so it does not count as used now.
#[test]
fn the_quota_has_the_allowance_of_the_collection_and_the_used_slots_of_the_period() {
	let person = Arc::new(LonePerson::default());
	let chain = chain_with_person(&person);
	let collection = PersonhoodCollection::People;
	let used = [(PERIOD, 1), (PERIOD, 3), (PERIOD - 1, 0)];
	for (period, slot) in used {
		let alias = person.token_alias(TokenId::new(collection, period, slot));
		chain.best_state.consumed_tokens.lock().insert((period, alias));
	}

	let quota = read_quota(&chain, person).unwrap();

	let tokens = MemberTokens::new(collection, 5, [1, 3].into());
	assert_eq!(quota, UnloadQuota::of_member(PERIOD, tokens));
}

/// The chain has answered, so a payment that needs a token is refused at once. It does not
/// wait for a token until its deadline.
#[test]
fn a_person_whom_no_ring_can_prove_has_no_tokens() {
	let person = Arc::new(LonePerson::default());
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
	let person = Arc::new(LonePerson::default());
	let chain = chain_with_person(&person);

	assert_eq!(read_quota(&chain, Arc::new(NoPerson)), Err(ReadFailed), "no keys");
	chain.failing.store(true, Ordering::SeqCst);
	assert_eq!(read_quota(&chain, person), Err(ReadFailed), "no connection");
}
