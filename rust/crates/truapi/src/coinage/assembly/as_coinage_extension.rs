//! [`AsCoinageExtension`]: the pallet's `AsCoinage` transaction extension, which says who
//! authorizes a coinage transaction.
//!
//! An unload is authorized by proofs. They are made over the implication, which is what the
//! runtime calls the call together with all extensions that come after this one. So nobody
//! can use the proofs for another call.
//!
//! An [`UnloadOrigin`] goes in: the rings, the person and the token. [`UnloadProofs`] makes the
//! proofs from it once the implication is known, and an [`AsCoinageInfo`] with them comes out,
//! which is what the chain reads.

use parity_scale_codec::Encode;
use sp_crypto_hashing::blake2_256;
use subxt::ext::scale_encode::EncodeAsType;

use super::{AssemblyError, TokenHolder, UNLOADING_RECYCLER_CONTEXT};
use crate::{
	chain::{ExtensionError, InheritedImplication, TransactionExtension},
	coinage::{Exponent, chain::EXTENSION, tokens::TokenId},
	runtime::{
		membership::{EntropyRingVrfSigner, MembershipProofError, RingSnapshot, RingVrfSigner},
		personhood::{PersonhoodCollection, PersonhoodProofError},
	},
};

/// What an unload presents besides its entries.
pub struct UnloadOrigin {
	/// The ring that holds the entries, at one block.
	pub ring: RingSnapshot,
	/// The denomination of the entries.
	pub exponent: Exponent,
	/// The person whose free token pays.
	pub holder: TokenHolder,
	/// The token.
	pub token: TokenId,
}

/// Who authorizes a coinage transaction.
pub enum AsCoinageExtension<'a> {
	/// The coin that signs it.
	Coin,
	/// An account that loads entries without a fee.
	Unpaid {
		/// The account's nonce.
		nonce: u32,
	},
	/// A person whose free token pays.
	Token(UnloadProofs<'a>),
}

/// The pallet's `MembershipProof`.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct MembershipProof {
	/// The ring-VRF proof.
	pub proof: Vec<u8>,
	/// The index of the ring that it was made in.
	pub ring: u32,
	/// The revision of that ring.
	pub revision: u32,
}

/// The pallet's `AsCoinageInfo`, by variant name. An unload names its token by the period
/// and the counter, and has one alias proof for each entry.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub enum AsCoinageInfo {
	/// The coin that signs authorizes its own spend.
	AsCoin,
	/// A free token of a member of People pays.
	AsUnloadTokenPeople {
		proof: MembershipProof,
		period: u32,
		counter: u32,
		alias_proofs: Vec<Vec<u8>>,
	},
	/// A free token of a member of LitePeople pays.
	AsUnloadTokenLitePeople {
		proof: MembershipProof,
		period: u32,
		counter: u32,
		alias_proofs: Vec<Vec<u8>>,
	},
	/// An account loads entries without a fee.
	InfallibleUnpaidSigned { nonce: u32 },
}

impl TransactionExtension for AsCoinageExtension<'_> {
	type Implicit = ();
	type Explicit = Option<AsCoinageInfo>;

	fn name(&self) -> &str {
		EXTENSION
	}

	fn implicit(&self) {}

	fn explicit(
		&self,
		implication: &InheritedImplication,
	) -> Result<Option<AsCoinageInfo>, ExtensionError> {
		Ok(Some(match self {
			Self::Coin => AsCoinageInfo::AsCoin,
			Self::Unpaid { nonce } => AsCoinageInfo::InfallibleUnpaidSigned { nonce: *nonce },
			Self::Token(proofs) => proofs.prove(implication).map_err(ExtensionError::new)?,
		}))
	}
}

/// Makes the proofs of an unload. Each entry proves its alias over the hash of the
/// implication, and the person proves the free token over the proofs of the entries and the
/// implication.
pub struct UnloadProofs<'a> {
	/// The rings and the token to prove with.
	pub origin: &'a UnloadOrigin,
	/// The signer of each entry.
	pub signers: Vec<EntropyRingVrfSigner>,
}

impl UnloadProofs<'_> {
	/// The alias of each entry, which the call names.
	pub fn aliases(&self) -> Result<Vec<[u8; 32]>, AssemblyError> {
		let alias = |signer: &EntropyRingVrfSigner| signer.alias(&UNLOADING_RECYCLER_CONTEXT);
		Ok(self.signers.iter().map(alias).collect::<Result<_, _>>()?)
	}

	fn prove(
		&self,
		implication: &InheritedImplication,
	) -> Result<AsCoinageInfo, PersonhoodProofError> {
		let UnloadOrigin { holder, token, .. } = self.origin;
		let alias_proofs = self.prove_aliases(&implication.hash())?;
		let message = [alias_proofs.encode().as_slice(), implication.encoded()].concat();
		let proof = MembershipProof {
			proof: holder.prove(*token, &blake2_256(&message))?,
			ring: holder.ring().ring_index,
			revision: holder.ring().revision,
		};
		let (period, counter) = (token.period(), token.slot());
		Ok(match token.collection() {
			PersonhoodCollection::LitePeople => {
				AsCoinageInfo::AsUnloadTokenLitePeople { proof, period, counter, alias_proofs }
			},
			PersonhoodCollection::People => {
				AsCoinageInfo::AsUnloadTokenPeople { proof, period, counter, alias_proofs }
			},
		})
	}

	/// The proof over `message` that the ring holds each entry.
	fn prove_aliases(&self, message: &[u8]) -> Result<Vec<Vec<u8>>, MembershipProofError> {
		let ring = &self.origin.ring;
		let prove = |signer: &EntropyRingVrfSigner| {
			Ok(ring.create_proof(signer, &UNLOADING_RECYCLER_CONTEXT, message)?.proof)
		};
		self.signers.iter().map(prove).collect()
	}
}
