//! Whether the inputs of a waiting transaction can be spent now.

use std::collections::{BTreeMap, HashMap};

use subxt::utils::H256;

use crate::{
	coinage::{
		Asset, ChainParams, Snapshot,
		assembly::{AssetKeys, chain_exponent},
		asset_reads::RingReads,
		chain::AliasState,
		ledger::{CoinRead, EntryRead, ReadOutcome, Subject},
		plugins::CoinageDeps,
	},
	runtime::membership::{MemberInclusion, RingVrfPublicKey},
};

/// Whether an input can be spent at the best block, ignoring that the
/// transaction itself holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputState {
	/// There and unlocked. It is used, however late.
	Usable,
	/// Locked, not in the ring's root yet, or not read. The transaction waits,
	/// also after its deadline.
	NotYet,
	/// No coin at the key, or an entry in no ring, onboarding, suspended or
	/// unloaded. The transaction waits, and ends once a read taken after its
	/// deadline says so.
	Absent,
	/// A peer's coin that the layer cannot use, because it is one of another
	/// coinage instance. The claim ends at once.
	OtherInstance,
}

/// The state of each input that `reads` show. An input without a read is
/// [`InputState::NotYet`].
pub fn judge_inputs(
	inputs: &[Asset],
	reads: &HashMap<Asset, ReadOutcome>,
	now: u64,
	params: &ChainParams,
) -> Vec<(Asset, InputState)> {
	let state = |input: &Asset| {
		let read = reads.get(input);
		(*input, read.map_or(InputState::NotYet, |read| input_state(input, read, now, params)))
	};
	inputs.iter().map(state).collect()
}

/// The state that `read` gives `input`.
fn input_state(input: &Asset, read: &ReadOutcome, now: u64, params: &ChainParams) -> InputState {
	match read {
		ReadOutcome::Coin(CoinRead::Present(coin)) => unlocked_state(coin.locked_until, now),
		ReadOutcome::Coin(CoinRead::OtherInstance) if matches!(input, Asset::PeerCoin(_)) => {
			InputState::OtherInstance
		},
		ReadOutcome::Coin(CoinRead::Absent | CoinRead::OtherInstance) => InputState::Absent,
		ReadOutcome::Entry(entry) => entry_state(entry, now, params),
		ReadOutcome::Failed | ReadOutcome::Token { .. } | ReadOutcome::UnloadAllowance(_) => {
			InputState::NotYet
		},
	}
}

/// The state that `read` gives an entry.
fn entry_state(read: &EntryRead, now: u64, params: &ChainParams) -> InputState {
	match read {
		EntryRead::Included(entry) if entry.key_included(params.config().ring_page_size) => {
			unlocked_state(entry.locked_until, now)
		},
		EntryRead::Included(_) => InputState::NotYet,
		EntryRead::Absent |
		EntryRead::Onboarding |
		EntryRead::Suspended |
		EntryRead::Unloaded(_) => InputState::Absent,
	}
}

/// The state of an input that is there, locked until `locked_until`.
fn unlocked_state(locked_until: Option<u64>, now: u64) -> InputState {
	if locked_until.is_none_or(|until| until <= now) {
		InputState::Usable
	} else {
		InputState::NotYet
	}
}

/// What F1 last stored for each of `inputs`.
pub fn stored_reads(inputs: &[Asset], view: &Snapshot) -> HashMap<Asset, ReadOutcome> {
	let stored = |input: &Asset| {
		let observation = view.observation(&Subject::Asset(*input))?;
		Some((*input, observation.value.clone()?))
	};
	inputs.iter().filter_map(stored).collect()
}

/// Reads inputs at one best block.
pub struct InputReader<'a> {
	/// Reads the People chain.
	pub deps: &'a CoinageDeps,
	/// The best block.
	pub at: H256,
	/// The keys of the layer's own assets.
	pub keys: &'a AssetKeys,
	/// The ledger, which knows the denomination of each entry.
	pub view: &'a Snapshot,
	/// The parameters of the chain.
	pub params: &'a ChainParams,
}

/// An entry that is read, with the keys the chain knows it by.
struct EntryKeys {
	asset: Asset,
	member: [u8; 32],
	alias: [u8; 32],
}

impl InputReader<'_> {
	/// What the best block shows for each of `inputs`. An input whose read failed
	/// is missing.
	pub async fn read(&self, inputs: &[Asset]) -> HashMap<Asset, ReadOutcome> {
		let (entries, coins): (Vec<Asset>, Vec<Asset>) =
			inputs.iter().copied().partition(Asset::is_entry);
		let mut reads = self.read_coins(&coins).await.unwrap_or_default();
		for (exponent, entries) in self.derive_keys_by_exponent(&entries) {
			reads.extend(self.read_entries(exponent, &entries).await.unwrap_or_default());
		}
		reads
	}

	async fn read_coins(&self, coins: &[Asset]) -> Option<HashMap<Asset, ReadOutcome>> {
		let account = |coin: &Asset| match coin {
			Asset::PeerCoin(account) => Some(*account),
			Asset::Coin { .. } | Asset::Entry { .. } => self.keys.coin_account(coin).ok(),
		};
		let accounts: Vec<[u8; 32]> = coins.iter().map(account).collect::<Option<_>>()?;
		let found = self.deps.people.coins_at(self.at, &accounts).await.ok()?;
		let reads = found
			.into_iter()
			.map(|coin| ReadOutcome::Coin(CoinRead::from_chain_data(coin, self.params)));
		Some(coins.iter().copied().zip(reads).collect())
	}

	/// The keys of `entries`, by the exponent that the chain stores them under.
	fn derive_keys_by_exponent(&self, entries: &[Asset]) -> BTreeMap<i8, Vec<EntryKeys>> {
		let mut groups: BTreeMap<i8, Vec<EntryKeys>> = BTreeMap::new();
		for entry in entries {
			let exponent = self.view.asset(entry).map(|record| chain_exponent(record.exponent));
			let keys = (self.keys.member(entry), self.keys.alias(entry));
			if let (Some(exponent), (Ok(member), Ok(alias))) = (exponent, keys) {
				let keys = EntryKeys { asset: *entry, member, alias };
				groups.entry(exponent).or_default().push(keys);
			}
		}
		groups
	}

	/// What the best block shows for `entries`, all of `exponent`. None when a read
	/// failed.
	async fn read_entries(
		&self,
		exponent: i8,
		entries: &[EntryKeys],
	) -> Option<Vec<(Asset, ReadOutcome)>> {
		let members: Vec<RingVrfPublicKey> =
			entries.iter().map(|entry| RingVrfPublicKey(entry.member)).collect();
		let inclusions = self.read_inclusions(exponent, &members).await?;
		let aliases = self.read_aliases(exponent, entries, &inclusions).await?;
		let read = |(entry, inclusion): (&EntryKeys, Option<MemberInclusion>)| {
			let ring = RingReads { alias: aliases.get(&entry.alias).copied(), unloaded: None };
			let read = EntryRead::from_chain_data(inclusion, ring, self.params);
			(entry.asset, ReadOutcome::Entry(read))
		};
		Some(entries.iter().zip(inclusions).map(read).collect())
	}

	/// Whether and where each of `members`, all of `exponent`, is in a ring. None
	/// when the read failed.
	async fn read_inclusions(
		&self,
		exponent: i8,
		members: &[RingVrfPublicKey],
	) -> Option<Vec<Option<MemberInclusion>>> {
		let deps = self.deps;
		let (people, collection) = (deps.people_genesis, deps.recycler_collection(exponent));
		deps.members.member_inclusions(people, self.at, collection, members).await.ok()
	}

	/// The state of the alias of each of `entries` that is in a ring, by alias. A
	/// free alias is missing. None when a read failed.
	async fn read_aliases(
		&self,
		exponent: i8,
		entries: &[EntryKeys],
		inclusions: &[Option<MemberInclusion>],
	) -> Option<HashMap<[u8; 32], AliasState>> {
		let mut rings: BTreeMap<u32, Vec<[u8; 32]>> = BTreeMap::new();
		for (entry, inclusion) in entries.iter().zip(inclusions) {
			if let Some(MemberInclusion::Included { ring, .. }) = inclusion {
				rings.entry(ring.ring_index).or_default().push(entry.alias);
			}
		}
		let mut found = HashMap::new();
		for (ring, aliases) in rings {
			let states =
				self.deps.people.aliases_at(self.at, exponent, ring, &aliases).await.ok()?;
			let held = aliases.into_iter().zip(states);
			found.extend(held.filter_map(|(alias, state)| Some((alias, state?))));
		}
		Some(found)
	}
}
