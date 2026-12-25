use futures::executor::block_on;
use parity_scale_codec::{DecodeAll, Encode};
use sp_crypto_hashing::blake2_256;
use subxt::{ext::frame_decode::extrinsics::decode_extrinsic, utils::H256};
use zeroize::Zeroizing;

use super::{origin::AsCoinageInfo, *};
use crate::{
	chain::{
		ExtrinsicVersion, HashAndNumber, InheritedImplication, TransactionExtension,
		extrinsic_service_serving,
	},
	coinage::{
		PurseId,
		namespace::{coin_key, entry_key},
		testing::{PEOPLE_METADATA_BYTES, chain_params, people_metadata},
	},
	installation::InstallationId,
	runtime::{
		load_vrf,
		membership::{
			RingExponent, RingVrfPublicKey, RingVrfSigner, signer_with_entropy, verified_alias,
		},
		personhood::{CollectionCandidate, PersonhoodCollection, fixed_prover},
	},
};

const GENESIS: H256 = H256([0xab; 32]);
const ENTROPY: [u8; 16] = [3; 16];
const INSTALLATION: InstallationId = InstallationId([9; 32]);

fn coin(index: u32) -> Asset {
	Asset::Coin { purse: PurseId::MAIN, installation: INSTALLATION, index }
}

fn entry(index: u32) -> Asset {
	Asset::Entry { purse: PurseId::MAIN, installation: INSTALLATION, index }
}

fn exponent(raw: u8) -> Exponent {
	Exponent::new(raw).unwrap()
}

fn output(asset: Asset, raw: u8) -> AssetRecord {
	AssetRecord { asset, exponent: exponent(raw) }
}

fn keys() -> AssetKeys {
	AssetKeys::new(Zeroizing::new(ENTROPY.to_vec()), block_on(load_vrf()).unwrap())
}

/// An assembler over a scripted node that serves the People fixture, which
/// carries `AsCoinage` in pipeline 0.
fn assembler() -> Assembler {
	let service = extrinsic_service_serving(PEOPLE_METADATA_BYTES, 0);
	let birth = HashAndNumber { hash: H256([4; 32]), number: 4 };
	let mortality = Mortality::new(birth, 32).unwrap();
	block_on(Assembler::with_mortality(mortality, &service, GENESIS, keys(), chain_params()))
		.unwrap()
}

/// `tx`, signed by the coin at index 0.
fn coin_spend(tx: &Transaction) -> MortalExtrinsic {
	let (secret, _) = coin_key(&ENTROPY, PurseId::MAIN, INSTALLATION, 0).unwrap();
	block_on(assembler().assemble_coin_spend(tx, &secret)).unwrap()
}

/// The call's pallet, name and argument bytes, and `AsCoinage`'s value.
fn decoded(extrinsic: &MortalExtrinsic) -> (String, String, Vec<u8>, Vec<u8>) {
	let metadata = people_metadata();
	let bytes = extrinsic.extrinsic.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &metadata, metadata.types()).unwrap();
	let extensions = decoded.transaction_extension_payload().unwrap();
	let origin = extensions.iter().find(|extension| extension.name() == "AsCoinage").unwrap();
	(
		decoded.pallet_name().to_owned(),
		decoded.call_name().to_owned(),
		bytes[decoded.call_data_args_range()].to_vec(),
		bytes[origin.range()].to_vec(),
	)
}

#[test]
fn a_transfer_is_signed_by_the_coin_and_moves_it_to_the_output_account() {
	let tx = Transaction {
		call: Call::Transfer,
		inputs: vec![coin(0)],
		outputs: vec![output(coin(1), 2)],
	};
	let extrinsic = coin_spend(&tx);
	let (pallet, call, args, origin) = decoded(&extrinsic);
	let (_, destination) = coin_key(&ENTROPY, PurseId::MAIN, INSTALLATION, 1).unwrap();
	assert_eq!(pallet, "Coinage");
	assert_eq!(call, "transfer");
	assert_eq!(args, destination);
	assert_eq!(origin, [1, 0], "Some(AsCoin)");
	assert_eq!(extrinsic.mortality.period(), 32);
}

#[test]
fn a_split_names_its_outputs_by_ascending_exponent() {
	let tx = Transaction {
		call: Call::Split,
		inputs: vec![coin(0)],
		outputs: vec![output(coin(1), 2), output(coin(2), 1), output(coin(3), 1)],
	};
	let extrinsic = coin_spend(&tx);
	let (_, call, args, _) = decoded(&extrinsic);
	let account = |index| coin_key(&ENTROPY, PurseId::MAIN, INSTALLATION, index).unwrap().1;
	let expected = vec![(1i8, vec![account(2), account(3)]), (2i8, vec![account(1)])].encode();
	assert_eq!(call, "split");
	assert_eq!(args, expected);
}

#[test]
fn a_recycle_loads_the_entry_key_and_proves_the_coin_owns_it() {
	let tx = Transaction {
		call: Call::Recycle,
		inputs: vec![coin(0)],
		outputs: vec![output(entry(0), 4)],
	};
	let extrinsic = coin_spend(&tx);
	let (_, call, args, _) = decoded(&extrinsic);
	let vrf = block_on(load_vrf()).unwrap();
	let (_, member) = entry_key(&ENTROPY, PurseId::MAIN, INSTALLATION, 0, &vrf).unwrap();
	assert_eq!(call, "load_recycler_with_coin");
	assert_eq!(args[..32], member);
	assert_eq!(args.len(), 32 + 64);
}

struct Declining;

impl Funding for Declining {
	fn account(&self) -> [u8; 32] {
		[5; 32]
	}

	fn sign(&self, _: &[u8]) -> Option<[u8; 64]> {
		None
	}
}

#[test]
fn a_load_its_funding_signer_declines_builds_nothing() {
	let tx = Transaction {
		call: Call::Load([5; 32]),
		inputs: Vec::new(),
		outputs: vec![output(entry(0), 4)],
	};
	let built = block_on(assembler().assemble_load(&tx, Arc::new(Declining), 3)).unwrap();
	assert!(built.is_none());
}

/// The entropy of the person whose token pays, and the ring that holds them.
const PERSON_ENTROPY: [u8; 32] = [6; 32];

/// A person who is alone in ring 3 of `collection` at revision 4.
fn person_in_collection(collection: PersonhoodCollection) -> TokenHolder {
	let member = signer_with_entropy(PERSON_ENTROPY).member_key().unwrap();
	let ring = RingSnapshot {
		collection: collection.ring_collection(),
		ring_index: 3,
		revision: 4,
		exponent: RingExponent::R2e9,
		members: vec![member],
		at: H256::zero(),
	};
	let prover = fixed_prover(&[CollectionCandidate { collection, entropy: PERSON_ENTROPY }]);
	TokenHolder::in_ring(Arc::new(prover), collection, ring)
}

/// Ring 5 of the entries of exponent 4 at revision 6. It lists the entry at
/// index 0 between two entries of other wallets.
fn entry_ring() -> RingSnapshot {
	let other = |seed| signer_with_entropy([seed; 32]).member_key().unwrap();
	let own = RingVrfPublicKey(keys().member(&entry(0)).unwrap());
	RingSnapshot {
		collection: chain::recycler_collection(0, 4),
		ring_index: 5,
		revision: 6,
		exponent: RingExponent::R2e9,
		members: vec![other(1), own, other(2)],
		at: H256::zero(),
	}
}

/// What an unload of the entry at index 0 presents, paid by a person of
/// `collection`.
fn unload_presented(collection: PersonhoodCollection) -> UnloadOrigin {
	UnloadOrigin {
		ring: entry_ring(),
		exponent: exponent(4),
		holder: person_in_collection(collection),
		token: TokenId { collection, period: 9, slot: 2 },
	}
}

/// The chain checks each proof against the root of the ring and revision that
/// the unload names. A proof over other members of the ring, such as those of
/// the next revision, is refused.
#[test]
fn an_unload_proof_verifies_against_the_ring_of_its_block() {
	let presented = unload_presented(PersonhoodCollection::People);
	let seed = keys().entry_seed(&entry(0)).unwrap();
	let proofs = UnloadProofs { origin: &presented, signers: keys().entry_signers(vec![seed]) };
	let implication =
		InheritedImplication::new(b"call".to_vec(), ExtrinsicVersion::V5 { extension_version: 0 });

	let origin = AsCoinageExtension::Token(proofs).explicit(&implication).unwrap();

	let Some(AsCoinageInfo::AsUnloadTokenPeople { proof, alias_proofs, .. }) = origin else {
		panic!("a person of People pays with their token")
	};
	let entry_message = implication.hash();
	let token_message = blake2_256(&[alias_proofs.encode().as_slice(), b"call"].concat());
	let (ring, person_ring) = (&presented.ring, presented.holder.ring());
	let context = free_token_context(presented.token);
	let verified_entry = |members: &[RingVrfPublicKey]| {
		verified_alias(members, &UNLOADING_RECYCLER_CONTEXT, &entry_message, &alias_proofs[0])
	};
	assert_eq!(verified_entry(&ring.members), Some(keys().alias(&entry(0)).unwrap()));
	assert_eq!(verified_entry(&ring.members[..2]), None);
	assert_eq!(
		verified_alias(&person_ring.members, &context, &token_message, &proof.proof),
		Some(presented.holder.token_alias(presented.token).unwrap())
	);
}

/// What an unload's origin names besides its proofs, whose bytes are random.
#[derive(Debug, PartialEq, Eq)]
struct UnloadOriginNames {
	/// The variant of `AsCoinageInfo`.
	variant: u8,
	person_ring: u32,
	person_ring_revision: u32,
	period: u32,
	slot: u32,
	entry_proofs: usize,
}

fn unload_origin(collection: PersonhoodCollection) -> UnloadOriginNames {
	let tx = Transaction {
		call: Call::UnloadToCoins,
		inputs: vec![entry(0)],
		outputs: vec![output(coin(0), 4)],
	};
	let presented = unload_presented(collection);
	let extrinsic = block_on(assembler().assemble_unload(&tx, &presented)).unwrap();
	let (_, _, _, origin) = decoded(&extrinsic);
	type Encoded = (u8, u8, (Vec<u8>, u32, u32), u32, u32, Vec<Vec<u8>>);
	let (_some, variant, (_proof, person_ring, person_ring_revision), period, slot, entry_proofs) =
		Encoded::decode_all(&mut origin.as_slice()).unwrap();
	let entry_proofs = entry_proofs.len();
	UnloadOriginNames { variant, person_ring, person_ring_revision, period, slot, entry_proofs }
}

/// The runtime checks the token's proof against the ring and revision the
/// origin names, in the collection its variant names, so all three must be
/// those of the person's own ring, never those of the entries' ring.
#[test]
fn an_unload_names_the_persons_ring_and_collection() {
	let as_people = UnloadOriginNames {
		variant: 1,
		person_ring: 3,
		person_ring_revision: 4,
		period: 9,
		slot: 2,
		entry_proofs: 1,
	};
	let as_lite_people = UnloadOriginNames { variant: 2, ..as_people };
	assert_eq!(unload_origin(PersonhoodCollection::People), as_people);
	assert_eq!(unload_origin(PersonhoodCollection::LitePeople), as_lite_people);
}

/// The chain looks the root up that the proofs are checked against by the ring
/// and the revision in the call.
#[test]
fn an_unload_names_the_ring_and_revision_of_its_entries() {
	let tx = Transaction {
		call: Call::UnloadToCoins,
		inputs: vec![entry(0)],
		outputs: vec![output(coin(0), 4)],
	};
	let presented = unload_presented(PersonhoodCollection::People);
	let unload = block_on(assembler().assemble_unload(&tx, &presented)).unwrap();

	let (_, call, args, _) = decoded(&unload);
	let aliases = vec![keys().alias(&entry(0)).unwrap()];
	let split_into = vec![(4i8, vec![keys().coin_account(&coin(0)).unwrap()])];
	let (instance, ring, revision, max_fee) = (0u32, 5u32, 6u32, 0u128);
	assert_eq!(call, "unload_recycler_into_coins");
	assert_eq!(args, (instance, aliases, 4i8, ring, revision, split_into, max_fee).encode());
}

/// The external account gets what the entries hold beyond the change, in the
/// units of the external asset.
#[test]
fn an_unload_to_an_external_account_pays_out_what_is_not_change() {
	let tx = Transaction {
		call: Call::UnloadToExternal([0x88; 32]),
		inputs: vec![entry(0)],
		outputs: vec![output(entry(1), 2)],
	};
	let presented = unload_presented(PersonhoodCollection::People);
	let unload = block_on(assembler().assemble_unload(&tx, &presented)).unwrap();

	let (_, call, args, _) = decoded(&unload);
	let paid_out: u128 = (16 - 4) * 10_000;
	let loaded = vec![(2i8, keys().member(&entry(1)).unwrap())];
	assert_eq!(call, "unload_recycler_into_external_asset_and_loaded_coins");
	assert!(args.ends_with(&([0x88u8; 32], paid_out, loaded, 0u128).encode()));
}

#[test]
fn a_free_token_context_is_the_prefix_the_period_and_the_counter() {
	let context = free_token_context(TokenId {
		collection: PersonhoodCollection::People,
		period: 0x0102_0304,
		slot: 7,
	});
	assert_eq!(&context[..24], b"pop:polkadot.net/coinftk");
	assert_eq!(context[24..28], [4, 3, 2, 1]);
	assert_eq!(context[28..], [7, 0, 0, 0]);
}

mod app_vectors;

/// F1 reads the account that a short cut below a remembered key gives, and a coin is
/// spent with its secret. If the two differed, the wallet would look at empty accounts.
#[test]
fn the_account_of_a_coin_is_the_one_that_its_secret_controls() {
	let keys = keys();
	for (purse, index) in [(PurseId::MAIN, 0), (PurseId::MAIN, 7), (PurseId(3), 7)] {
		let coin = Asset::Coin { purse, installation: INSTALLATION, index };
		let (_, account) = keys.coin(&coin).unwrap();
		assert_eq!(keys.coin_account(&coin).unwrap(), account);
	}
}

/// A wallet of a thousand vouchers would otherwise derive two thousand keys at each block.
#[test]
fn a_public_key_is_derived_once() {
	let derived = DerivedKeys::default();
	let name = PublicKeyName::Member(entry(1));
	let derive_first = || Ok::<_, AssemblyError>([4; 32]);
	assert_eq!(derived.key(name, derive_first).unwrap(), [4; 32]);

	let derive_again = || -> Result<_, AssemblyError> { panic!("the key is remembered") };

	assert_eq!(derived.key(name, derive_again).unwrap(), [4; 32]);
	let other = PublicKeyName::UnloadAlias(entry(1));
	assert_eq!(derived.key(other, || Ok::<_, AssemblyError>([5; 32])).unwrap(), [5; 32]);
}
