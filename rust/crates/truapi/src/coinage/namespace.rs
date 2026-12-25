//! A2 · Namespace: the derivation paths of coin and entry keys, and the keys
//! computed from them.
//!
//! ```text
//! coins      //coinage //<purse> //<installation> /<item>             sr25519; the item junction is soft
//! entries    //coinage-ring-vrf //<purse> //<installation> //<item>   bandersnatch; every junction is hard
//! registry   //datastore                                              sr25519
//! ```
//!
//! Chain codes are built from the junction values as the design defines them,
//! never by parsing a path string: `sp-core`'s parser would read the
//! installation's hex as text and derive different keys.

use parity_scale_codec::{Decode, Encode, Error as CodecError, Input};
use schnorrkel::{
	ExpansionMode, Keypair,
	derive::{ChainCode, Derivation},
};

use zeroize::Zeroizing;

use crate::{
	host_internal::sso_messages::RingVrfError, host_logic::keyed_hash::blake2b_256_keyed,
	installation::InstallationId, runtime::Vrf,
};

/// One isolated balance. The main purse is [`PurseId::MAIN`]; other purses
/// count up from zero, so none can equal it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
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
		let encoded = match self {
			Self::Name(name) => name.encode(),
			Self::Number(number) => number.encode(),
			Self::Installation(installation) => return installation.0,
		};
		let mut code = [0u8; 32];
		code[..encoded.len()].copy_from_slice(&encoded);
		code
	}
}

const COINS: &str = "coinage";
const ENTRIES: &str = "coinage-ring-vrf";
const DATASTORE: &str = "datastore";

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
	let junctions = [
		Junction::Name(COINS),
		Junction::Number(u64::from(purse.0)),
		Junction::Installation(installation),
	];
	let parent = derive_hard_path(root_keypair(entropy)?, &junctions);
	let code = ChainCode(Junction::Number(u64::from(item)).chain_code());
	let (coin, _) = parent.derived_key_simple(code, []);
	Ok((CoinSecret::from(coin.secret.to_bytes()), coin.public.to_bytes()))
}

/// The key of the `//datastore` account, which pays for the installation
/// registry's appends: its secret, in the layout of [`CoinSecret`], and its
/// account.
pub fn datastore_key(entropy: &[u8]) -> Result<(CoinSecret, [u8; 32]), InvalidEntropy> {
	let keypair = derive_hard_path(root_keypair(entropy)?, &[Junction::Name(DATASTORE)]);
	Ok((CoinSecret::from(keypair.secret.to_bytes()), keypair.public.to_bytes()))
}

/// The seed of the entry at `item` of `purse` under `installation`: the
/// entropy hashed once per junction, with keyed BLAKE2b-256 whose key is the
/// junction's chain code.
pub fn entry_seed(entropy: &[u8], purse: PurseId, installation: InstallationId, item: u32) -> EntrySeed {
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

/// The root key of the recovery phrase whose entropy is `entropy`.
fn root_keypair(entropy: &[u8]) -> Result<Keypair, InvalidEntropy> {
	let mini_secret = substrate_bip39::mini_secret_from_entropy(entropy, "").map_err(|_| InvalidEntropy)?;
	Ok(mini_secret.expand_to_keypair(ExpansionMode::Ed25519))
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
