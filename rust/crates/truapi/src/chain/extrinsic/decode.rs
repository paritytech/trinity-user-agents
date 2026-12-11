//! A signed extrinsic someone else built, read back into the era it was
//! signed with.

use subxt::{
	Metadata,
	ext::frame_decode::extrinsics::{Extrinsic, ExtrinsicDecodeError, decode_extrinsic},
	utils::{Era, H256},
};

use super::well_known::CHECK_MORTALITY;
use crate::{
	chain::{
		BlockBackend, ChainHeads, EncodedExtrinsic, HashAndNumber, MortalExtrinsic, Mortality,
		MortalityError,
	},
	chain_runtime::RuntimeFailure,
};

/// Why an encoded extrinsic is not a mortal extrinsic of the chain.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum IntoMortalError {
	/// The bytes are not an extrinsic of the chain.
	#[error("the bytes are not an extrinsic of the chain: {0}")]
	Malformed(ExtrinsicDecodeError),
	/// Bytes follow the extrinsic.
	#[error("{0} bytes follow the extrinsic, expected none")]
	LeftoverBytes(usize),
	/// The `CheckMortality` value is not an era.
	#[error("CheckMortality does not decode as an era: {0}")]
	MalformedEra(parity_scale_codec::Error),
	/// The extrinsic is immortal, or carries no era at all.
	#[error("the extrinsic is immortal, expected a mortal era")]
	Immortal,
	/// The era and the birth block it names form no mortal era.
	#[error(transparent)]
	Mortality(#[from] MortalityError),
	/// The best block or the birth block's hash could not be read.
	#[error(transparent)]
	Chain(#[from] RuntimeFailure),
	/// The chain has no block at the birth the era names.
	#[error("the chain has no block {0}, which the extrinsic's era starts at")]
	UnknownBirth(u64),
}

/// A mortal era as the extrinsic encodes it.
struct MortalEra {
	period: u64,
	phase: u64,
}

impl EncodedExtrinsic {
	/// The extrinsic with the era it was signed with.
	///
	/// Decodes the bytes against `metadata`, the current metadata of the chain
	/// `genesis`, and refuses trailing bytes and an immortal or missing era.
	/// The birth is the start of the era that is open at the best block. A
	/// birth above the finalized block can still be reorganized away; the
	/// durable engine keeps only its number.
	pub async fn into_mortal(
		self,
		genesis: H256,
		metadata: &Metadata,
		heads: &dyn ChainHeads,
		blocks: &dyn BlockBackend,
	) -> Result<MortalExtrinsic, IntoMortalError> {
		let era = self.mortal_era(metadata)?;
		let best = heads.heads(genesis).await?.best.number;
		let number = birth_number(era.period, era.phase, best);
		let hash = blocks.block_hash(genesis, number).await?;
		let hash = hash.ok_or(IntoMortalError::UnknownBirth(number))?;
		let birth = HashAndNumber { hash, number };
		let mortality = Mortality::new(birth, era.period)?;
		Ok(MortalExtrinsic { extrinsic: self, mortality })
	}

	/// The era of the one extrinsic the bytes hold.
	fn mortal_era(&self, metadata: &Metadata) -> Result<MortalEra, IntoMortalError> {
		use parity_scale_codec::Decode;

		let mut era_bytes = self.mortality_bytes(metadata)?;
		let era = Era::decode(&mut era_bytes).map_err(IntoMortalError::MalformedEra)?;
		match era {
			Era::Mortal { period, phase } => Ok(MortalEra { period, phase }),
			Era::Immortal => Err(IntoMortalError::Immortal),
		}
	}

	/// The `CheckMortality` value of the one extrinsic the bytes hold.
	fn mortality_bytes(&self, metadata: &Metadata) -> Result<&[u8], IntoMortalError> {
		let bytes = self.bytes();
		let decoded = decode_extrinsic_checked(bytes, metadata)?;
		let extensions =
			decoded.transaction_extension_payload().ok_or(IntoMortalError::Immortal)?;
		let mortality = extensions
			.iter()
			.find(|extension| extension.name() == CHECK_MORTALITY)
			.ok_or(IntoMortalError::Immortal)?;
		Ok(&bytes[mortality.range()])
	}
}

/// `bytes` decoded as exactly one extrinsic of `metadata`.
fn decode_extrinsic_checked<'m>(
	bytes: &[u8],
	metadata: &'m Metadata,
) -> Result<Extrinsic<'m, u32>, IntoMortalError> {
	let mut cursor = bytes;
	let decoded = decode_extrinsic(&mut cursor, metadata, metadata.types())
		.map_err(IntoMortalError::Malformed)?;
	if !cursor.is_empty() {
		return Err(IntoMortalError::LeftoverBytes(cursor.len()));
	}
	Ok(decoded)
}

/// The block an era of `period` and `phase` started at, while it is open at
/// `best`. Once the era has closed at `best`, it is the start of a later era
/// with the same phase.
fn birth_number(period: u64, phase: u64, best: u64) -> u64 {
	(best.max(phase) - phase) / period * period + phase
}

#[cfg(test)]
mod tests;
