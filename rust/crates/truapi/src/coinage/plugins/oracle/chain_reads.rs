//! [`ChainReads`]: what the chain shows for the assets of a pass at one head.

use std::collections::HashMap;

use itertools::Itertools;
use subxt::utils::H256;

use super::asset_keys::{ChainKeys, EntryKeys};
use crate::{
	coinage::{
		Asset,
		chain::{AliasState, ChainCoin, CoinageChain},
	},
	runtime::membership::MemberInclusion,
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
	pub async fn read_at_block(chain: &dyn CoinageChain, at: H256, keys: &ChainKeys) -> Self {
		Self {
			coins: read_coins(chain, at, keys).await,
			members: read_members(chain, at, keys).await,
			unloaded: read_unloaded(chain, at, keys).await,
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
async fn read_unloaded(
	chain: &dyn CoinageChain,
	at: H256,
	keys: &ChainKeys,
) -> HashMap<Asset, bool> {
	let by_exponent = keys.entries.iter().into_group_map_by(|(_, keys)| keys.exponent);
	let mut unloaded = HashMap::new();
	for (exponent, entries) in by_exponent {
		let places = read_places(chain, at, exponent, &entries).await.unwrap_or_default();
		let onboarding = places.iter().filter(|(_, place)| *place == MemberInclusion::Onboarding);
		unloaded.extend(onboarding.map(|((entry, _), _)| (**entry, false)));
		for (ring, entries) in group_by_ring(places) {
			let states = read_unloaded_in_ring(chain, at, (exponent, ring), &entries).await;
			unloaded.extend(states.unwrap_or_default());
		}
	}
	unloaded
}

/// Where each of `entries` that is a member stands, all of `exponent`. None when
/// the read failed.
async fn read_places<'a>(
	chain: &dyn CoinageChain,
	at: H256,
	exponent: i8,
	entries: &[KeyedEntry<'a>],
) -> Option<Vec<(KeyedEntry<'a>, MemberInclusion)>> {
	let members: Vec<[u8; 32]> = entries.iter().map(|(_, keys)| keys.member).collect();
	let places = chain.places_at(at, exponent, &members).await.ok()?;
	let placed = entries.iter().copied().zip(places);
	Some(placed.filter_map(|(entry, place)| Some((entry, place?))).collect())
}

/// The entries of `places` that are in a ring, by its index.
fn group_by_ring(
	places: Vec<(KeyedEntry<'_>, MemberInclusion)>,
) -> HashMap<u32, Vec<KeyedEntry<'_>>> {
	let in_ring = places.into_iter().filter_map(|(entry, place)| match place {
		MemberInclusion::Included { ring, .. } => Some((ring.ring_index, entry)),
		MemberInclusion::Onboarding | MemberInclusion::Suspended => None,
	});
	in_ring.into_group_map()
}

/// Whether the alias of each of `entries` in the ring `ring` of an exponent is
/// unloaded at `at`. None when the read failed.
async fn read_unloaded_in_ring(
	chain: &dyn CoinageChain,
	at: H256,
	(exponent, ring): (i8, u32),
	entries: &[KeyedEntry<'_>],
) -> Option<Vec<(Asset, bool)>> {
	let aliases: Vec<[u8; 32]> = entries.iter().map(|(_, keys)| keys.alias).collect();
	let states = chain.aliases_at(at, exponent, ring, &aliases).await.ok()?;
	let is_unloaded = states.into_iter().map(|state| state == Some(AliasState::Unloaded));
	Some(entries.iter().map(|(entry, _)| **entry).zip(is_unloaded).collect())
}
