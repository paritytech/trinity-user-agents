//! Personhood: the People and LitePeople ring collections, and which of them
//! a person can prove membership in.
//!
//! [`PersonhoodProver`] is the entry point. It looks for the person's key in
//! each [`PersonhoodCollection`] through the membership prover, with the keys
//! of one wallet session or fixed keys, and each [`PersonhoodMembership`] it
//! finds proves in that collection's ring.

mod personhood_collection;
mod personhood_prover;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod testing;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub use testing::{fixed_prover, lone_membership};

pub use personhood_collection::PersonhoodCollection;
pub use personhood_prover::{
	CollectionCandidate, FixedPersonhoodKeys, PersonhoodKeys, PersonhoodMembership,
	PersonhoodProofError, PersonhoodProver,
};
