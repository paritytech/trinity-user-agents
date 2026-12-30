//! The derivation paths of coin and entry keys, and the keys
//! computed from them.
//!
//! ```text
//! coins      //coinage //<purse> //<installation> /<item>             sr25519; the item junction is soft
//! entries    //coinage-ring-vrf //<purse> //<installation> //<item>   bandersnatch; every junction is hard
//! ```
//!
//! Chain codes are built from the junction values as the design defines them,
//! never by parsing a path string: `sp-core`'s parser would read the
//! installation's hex as text and derive different keys.

use core::ops::Range;

use parity_scale_codec::{Decode, Encode, Error as CodecError, Input};
use schnorrkel::{
	ExpansionMode, Keypair, PublicKey, SecretKey,
	derive::{ChainCode, Derivation},
};
use subxt::utils::AccountId32;
use zeroize::Zeroizing;

use crate::{
	host_internal::sso_messages::RingVrfError,
	host_logic::{
		keyed_hash::blake2b_256_keyed, product_account::normalize_chain_code,
		root_entropy::RootEntropy,
	},
	installation::InstallationId,
	runtime::Vrf,
};

/// One isolated balance. The main purse is [`PurseId::MAIN`]; other purses
/// count up from zero, so none can equal it.
#[derive(
	Clone,
	Copy,
	Debug,
	PartialEq,
	Eq,
	PartialOrd,
	Ord,
	Hash,
	Encode,
	Decode,
	derive_more::Display,
	derive_more::From,
)]
pub struct PurseId(pub u32);

/// [`PurseId`] under the name it has over UniFFI, where the NFT purses' own
/// `PurseId` takes the plain one.
type CoinagePurseId = PurseId;

uniffi::custom_type!(CoinagePurseId, u32, {
	lower: |purse| purse.0,
	try_lift: |id| Ok(PurseId(id)),
});

impl PurseId {
	/// The main purse, which every wallet has.
	pub const MAIN: Self = Self(u32::MAX);
}

/// The sr25519 secret controlling one coin account: the secret scalar, then
/// the nonce, 32 bytes each, in schnorrkel's canonical layout. Wiped from
/// memory when dropped.
#[derive(Clone, PartialEq, Eq, derive_more::Debug)]
#[debug("CoinSecret(..)")]
pub struct CoinSecret(Zeroizing<[u8; 64]>);

impl CoinSecret {
	/// The scalar, then the nonce.
	pub fn as_bytes(&self) -> &[u8; 64] {
		&self.0
	}
}

impl From<[u8; 64]> for CoinSecret {
	fn from(secret: [u8; 64]) -> Self {
		Self(Zeroizing::new(secret))
	}
}

impl Encode for CoinSecret {
	fn size_hint(&self) -> usize {
		self.as_bytes().size_hint()
	}

	fn using_encoded<Returned, Use: FnOnce(&[u8]) -> Returned>(
		&self,
		use_encoded: Use,
	) -> Returned {
		self.as_bytes().using_encoded(use_encoded)
	}
}

impl Decode for CoinSecret {
	fn decode<Source: Input>(input: &mut Source) -> Result<Self, CodecError> {
		<[u8; 64]>::decode(input).map(Self::from)
	}
}

uniffi::custom_type!(CoinSecret, Vec<u8>, {
	lower: |secret| secret.as_bytes().to_vec(),
	try_lift: |bytes| Ok(CoinSecret::from(<[u8; 64]>::try_from(bytes.as_slice())?)),
});

/// The bytes are not a canonical sr25519 secret key.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[display("the coin secret is not a canonical sr25519 key")]
pub struct InvalidCoinSecret;

/// A coin that a peer handed over, with its secret and the account that the
/// secret controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerCoin {
	account: [u8; 32],
	secret: CoinSecret,
}

impl PeerCoin {
	/// The account that holds the coin.
	pub fn account(&self) -> [u8; 32] {
		self.account
	}

	/// The secret that controls the account.
	pub fn secret(&self) -> &CoinSecret {
		&self.secret
	}
}

impl TryFrom<CoinSecret> for PeerCoin {
	type Error = InvalidCoinSecret;

	fn try_from(secret: CoinSecret) -> Result<Self, InvalidCoinSecret> {
		let key = SecretKey::from_bytes(secret.as_bytes()).map_err(|_| InvalidCoinSecret)?;
		Ok(Self { account: key.to_public().to_bytes(), secret })
	}
}

/// The seed of an entry's Bandersnatch secret. Wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq, derive_more::Debug)]
#[debug("EntrySeed(..)")]
pub struct EntrySeed(Zeroizing<[u8; 32]>);

impl EntrySeed {
	/// The seed's bytes, which the ring-VRF operations take.
	pub fn as_bytes(&self) -> &[u8; 32] {
		&self.0
	}
}

/// The BIP-39 entropy is not 16 or 32 bytes long.
#[derive(Clone, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[display("the recovery phrase's entropy is not 16 or 32 bytes")]
pub struct InvalidEntropy;

/// One junction of a derivation path.
enum Junction<'a> {
	Name(&'a str),
	Number(u64),
	Installation(InstallationId),
}

impl Junction<'_> {
	/// The junction's 32-byte chain code: a name or a number SCALE-encoded
	/// and padded with zeros, an installation's own bytes.
	fn chain_code(&self) -> [u8; 32] {
		match self {
			Self::Name(name) => normalize_chain_code(name.encode()),
			Self::Number(number) => normalize_chain_code(number.encode()),
			Self::Installation(installation) => installation.0,
		}
	}
}

const COINS: &str = "coinage";
const ENTRIES: &str = "coinage-ring-vrf";

/// The secret and the account of the coin at `item` of `purse` under
/// `installation`.
///
/// The secret's scalar half and the account are the same on every call; the
/// nonce half is not, because a soft-derived key's nonce is drawn afresh.
pub fn coin_key(
	entropy: &[u8],
	purse: PurseId,
	installation: InstallationId,
	item: u32,
) -> Result<(CoinSecret, [u8; 32]), InvalidEntropy> {
	let parent = coins_parent(entropy, purse, installation)?;
	let (coin, _) = parent.derived_key_simple(item_code(item), []);
	Ok((CoinSecret::from(coin.secret.to_bytes()), coin.public.to_bytes()))
}

/// The accounts of the coins at `items` of `purse` under `installation`, in order. The key above
/// the items is derived once, which makes a long range much cheaper than one
/// [`coin_key`] for each item.
pub fn coin_accounts(
	entropy: &[u8],
	purse: PurseId,
	installation: InstallationId,
	items: Range<u32>,
) -> Result<Vec<AccountId32>, InvalidEntropy> {
	let parent = coins_parent(entropy, purse, installation)?.public;
	Ok(items.map(|item| AccountId32(coin_account(&parent, item))).collect())
}

/// The account of the coin at `item` below `parent`, the public key of a
/// [`coins_parent`].
pub fn coin_account(parent: &PublicKey, item: u32) -> [u8; 32] {
	let (coin, _) = parent.derived_key_simple(item_code(item), []);
	coin.to_bytes()
}

/// The key above the coins of `purse` under `installation`. Deriving it takes much longer
/// than deriving a coin from it.
pub fn coins_parent(
	entropy: &[u8],
	purse: PurseId,
	installation: InstallationId,
) -> Result<Keypair, InvalidEntropy> {
	let junctions = [
		Junction::Name(COINS),
		Junction::Number(u64::from(purse.0)),
		Junction::Installation(installation),
	];
	let root = RootEntropy::new(entropy).derive_root_keypair().map_err(|_| InvalidEntropy)?;
	Ok(derive_hard_path(root, &junctions))
}

/// The chain code of the soft junction of a coin's item.
fn item_code(item: u32) -> ChainCode {
	ChainCode(Junction::Number(u64::from(item)).chain_code())
}

/// The seed of the entry at `item` of `purse` under `installation`: the
/// entropy hashed once per junction, with keyed BLAKE2b-256 whose key is the
/// junction's chain code.
pub fn entry_seed(
	entropy: &[u8],
	purse: PurseId,
	installation: InstallationId,
	item: u32,
) -> EntrySeed {
	let junctions = [
		Junction::Number(u64::from(purse.0)),
		Junction::Installation(installation),
		Junction::Number(u64::from(item)),
	];
	let entries_code = Junction::Name(ENTRIES).chain_code();
	let entries_seed = Zeroizing::new(blake2b_256_keyed(entropy, &entries_code));
	let seed = junctions.iter().fold(entries_seed, |parent, junction| {
		Zeroizing::new(blake2b_256_keyed(parent.as_slice(), &junction.chain_code()))
	});
	EntrySeed(seed)
}

/// The seed of the entry at `item` of `purse` under `installation`, and its
/// public member key as a ring lists it.
pub fn entry_key(
	entropy: &[u8],
	purse: PurseId,
	installation: InstallationId,
	item: u32,
	vrf: &Vrf,
) -> Result<(EntrySeed, [u8; 32]), RingVrfError> {
	let seed = entry_seed(entropy, purse, installation, item);
	let member = vrf.member(seed.as_bytes())?;
	Ok((seed, member))
}

/// `keypair` derived along hard junctions.
fn derive_hard_path(mut keypair: Keypair, junctions: &[Junction<'_>]) -> Keypair {
	for junction in junctions {
		let code = ChainCode(junction.chain_code());
		let (mini_secret, _) = keypair.secret.hard_derive_mini_secret_key(Some(code), b"");
		keypair = mini_secret.expand_to_keypair(ExpansionMode::Ed25519);
	}
	keypair
}

#[cfg(test)]
mod tests;
