//! [`ChainReads`]: what the chain shows for the assets of a pass at one head.

use std::collections::HashMap;

use subxt::utils::H256;

use super::asset_keys::{ChainKeys, EntryKeys};
use crate::{
	coinage::{
		Asset,
		chain::{AliasState, ChainCoin, CoinageChain, RecyclerRing},
		plugins::CoinageDeps,
	},
	runtime::membership::{CollectionMember, MemberInclusion, RingVrfPublicKey},
};

/// What the chain showed at one head; none where a read failed.
pub struct ChainReads {
	/// The coin at each account.
	pub coins: Option<HashMap<[u8; 32], Option<ChainCoin>>>,
	/// For each member key, the exponent it was loaded under.
	pub members: Option<HashMap<[u8; 32], Option<i8>>>,
	/// Whether each entry's alias is unloaded, for the entries whose
	/// position and alias state were read: an onboarding entry was never in a
	/// ring, so it was never unloaded. A suspended entry, and one whose read
	/// failed, is absent.
	pub unloaded: HashMap<Asset, bool>,
}

/// An entry of a pass, with the keys the chain knows it by.
type KeyedEntry<'a> = (&'a Asset, &'a EntryKeys);

impl ChainReads {
	/// Reads the assets of `keys` at the block `at`.
	pub async fn read_at_block(deps: &CoinageDeps, at: H256, keys: &ChainKeys) -> Self {
		Self {
			coins: read_coins(&*deps.people, at, keys).await,
			members: read_members(&*deps.people, at, keys).await,
			unloaded: read_unloaded(deps, at, keys).await,
		}
	}
}

async fn read_coins(
	chain: &dyn CoinageChain,
	at: H256,
	keys: &ChainKeys,
) -> Option<HashMap<[u8; 32], Option<ChainCoin>>> {
	let accounts: Vec<[u8; 32]> = keys.accounts.values().copied().collect();
	let coins = chain.coins_at(at, &accounts).await.ok()?;
	Some(accounts.into_iter().zip(coins).collect())
}

async fn read_members(
	chain: &dyn CoinageChain,
	at: H256,
	keys: &ChainKeys,
) -> Option<HashMap<[u8; 32], Option<i8>>> {
	let members: Vec<[u8; 32]> = keys.entries.values().map(|entry| entry.member).collect();
	let loaded = chain.members_at(at, &members).await.ok()?;
	let exponents = loaded.into_iter().map(|loaded| loaded.map(|(_, exponent)| exponent));
	Some(members.into_iter().zip(exponents).collect())
}

/// Whether each entry's alias is unloaded at `at`, for the entries the chain
/// answers for (see [`ChainReads`]).
async fn read_unloaded(deps: &CoinageDeps, at: H256, keys: &ChainKeys) -> HashMap<Asset, bool> {
	let inclusions = read_inclusions(deps, at, keys).await.unwrap_or_default();
	let onboarding = inclusions
		.iter()
		.filter(|(_, inclusion)| *inclusion == MemberInclusion::Onboarding);
	let mut unloaded: HashMap<Asset, bool> =
		onboarding.map(|((entry, _), _)| (**entry, false)).collect();
	let in_rings = find_entries_in_rings(&inclusions);
	let states = read_unloaded_in_rings(&*deps.people, at, &in_rings).await;
	unloaded.extend(states.unwrap_or_default());
	unloaded
}

/// Whether and where each entry of `keys` that is a member is in a ring. None when
/// the read failed.
async fn read_inclusions<'a>(
	deps: &CoinageDeps,
	at: H256,
	keys: &'a ChainKeys,
) -> Option<Vec<(KeyedEntry<'a>, MemberInclusion)>> {
	let entries: Vec<KeyedEntry<'a>> = keys.entries.iter().collect();
	let member = |(_, keys): &KeyedEntry<'_>| CollectionMember {
		collection: deps.recycler_collection(keys.exponent),
		key: RingVrfPublicKey(keys.member),
	};
	let members: Vec<CollectionMember> = entries.iter().map(member).collect();
	let read = deps.members.member_inclusions(deps.people_genesis, at, &members);
	let found = entries.into_iter().zip(read.await.ok()?);
	Some(found.filter_map(|(entry, inclusion)| Some((entry, inclusion?))).collect())
}

/// The entries of `inclusions` that are in a ring, with that ring.
fn find_entries_in_rings<'a>(
	inclusions: &[(KeyedEntry<'a>, MemberInclusion)],
) -> Vec<(KeyedEntry<'a>, RecyclerRing)> {
	let in_rings = inclusions.iter().filter_map(|((entry, keys), inclusion)| match inclusion {
		MemberInclusion::Included { ring, .. } => {
			let ring = RecyclerRing { exponent: keys.exponent, index: ring.ring_index };
			Some(((*entry, *keys), ring))
		},
		MemberInclusion::Onboarding | MemberInclusion::Suspended => None,
	});
	in_rings.collect()
}

/// Whether the alias of each of `entries` is unloaded in its ring at `at`. None when
/// the read failed.
async fn read_unloaded_in_rings(
	chain: &dyn CoinageChain,
	at: H256,
	entries: &[(KeyedEntry<'_>, RecyclerRing)],
) -> Option<Vec<(Asset, bool)>> {
	let aliases: Vec<(RecyclerRing, [u8; 32])> =
		entries.iter().map(|((_, keys), ring)| (*ring, keys.alias)).collect();
	let states = chain.aliases_at(at, &aliases).await.ok()?;
	let is_unloaded = states.into_iter().map(|state| state == Some(AliasState::Unloaded));
	Some(entries.iter().map(|((entry, _), _)| **entry).zip(is_unloaded).collect())
}
