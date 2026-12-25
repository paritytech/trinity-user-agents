//! The unload tokens that a round reads.

use super::*;
use crate::coinage::{
	assembly::token_alias,
	ledger::{TokenId, UnloadAllowance},
	tokens::token_period_number,
};

/// A person with one key in both personhood collections.
pub struct Person;

/// The secret of the key of [`Person`].
pub const PERSON_ENTROPY: [u8; 32] = [6; 32];

#[async_trait::async_trait]
impl PersonhoodSource for Person {
	async fn prover(&self) -> Option<PersonhoodProver<'static>> {
		let candidate = |collection| CollectionCandidate { collection, entropy: PERSON_ENTROPY };
		let candidates = PersonhoodCollection::ALL.map(candidate).to_vec();
		let keys = FixedPersonhoodKeys::load(candidates).await.ok()?;
		let rings = MembersChain::empty().prover();
		Some(PersonhoodProver::new(rings, GENESIS, Box::new(keys)))
	}
}

impl Bench {
	/// Lists the key of [`Person`] first in a ring of `collection` whose root includes
	/// `included` keys.
	fn put_person(&self, collection: PersonhoodCollection, included: u32) {
		let key = signer_with_entropy(PERSON_ENTROPY).member_key().unwrap();
		let ring =
			RingState { ring_index: 0, revision: 1, members: 1, included, immutable_since: None };
		let inclusion = MemberInclusion::Included { page: 0, position: 0, ring };
		self.chain.best_state.persons.lock().push((collection, key, inclusion));
	}

	fn allowance(&self) -> Option<UnloadAllowance> {
		self.observe();
		self.wallet.view().unload_allowance()
	}
}

/// Each collection has its own allowance, and it follows the unload fee, so
/// every block reads the one of the user's collection.
#[test]
fn every_block_reads_the_allowance_of_the_users_collection() {
	let bench = Bench::with_person(Arc::new(Person));
	*bench.chain.free_tokens.lock() = Some(FreeTokenLimits { people: 30, lite_people: 5 });
	let before = bench.wallet.view().unload_allowance();
	assert_eq!(bench.allowance(), before, "no ring holds the person");

	bench.put_person(PersonhoodCollection::LitePeople, 1);
	let lite = UnloadAllowance { collection: PersonhoodCollection::LitePeople, tokens: 5 };
	assert_eq!(bench.allowance(), Some(lite));

	bench.put_person(PersonhoodCollection::People, 1);
	let full = UnloadAllowance { collection: PersonhoodCollection::People, tokens: 30 };
	assert_eq!(bench.allowance(), Some(full));
}

/// The ring lists the person, but its root is older. No token could be proven yet,
/// so a send that counts on one would wait until its deadline.
#[test]
fn a_person_whom_no_ring_root_includes_has_no_allowance() {
	let bench = Bench::with_person(Arc::new(Person));
	*bench.chain.free_tokens.lock() = Some(FreeTokenLimits { people: 30, lite_people: 5 });
	let before = bench.wallet.view().unload_allowance();
	bench.put_person(PersonhoodCollection::People, 0);

	assert_eq!(bench.allowance(), before);
}

#[test]
fn a_token_that_the_chain_lists_as_used_is_recorded() {
	let bench = Bench::with_person(Arc::new(Person));
	*bench.chain.free_tokens.lock() = Some(FreeTokenLimits { people: 2, lite_people: 0 });
	bench.put_person(PersonhoodCollection::People, 1);
	let period = token_period_number(NOW, &chain_params());
	let token = |slot| TokenId { collection: PersonhoodCollection::People, period, slot };
	let alias = token_alias(&block_on(Person.prover()).unwrap(), token(1)).unwrap();
	bench.chain.best_state.consumed_tokens.lock().insert((period, alias));

	bench.observe();

	let view = bench.wallet.view();
	let consumed = |slot| view.observation(&Subject::Token(token(slot))).unwrap().value.clone();
	assert_eq!(consumed(0), Some(ReadOutcome::Token { consumed: false }));
	assert_eq!(consumed(1), Some(ReadOutcome::Token { consumed: true }));
}
