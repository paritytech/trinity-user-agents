//! E2 · Transaction assembly: one planned transaction as signed bytes, with
//! its call, its origin, its proofs, its validity window and its signature.
//!
//! Each origin has exactly one construction path here (invariant 1): a coin
//! signs as itself, an unload presents entry proofs and a person's free
//! token, and a load is signed by its funding account. Assembly reads nothing:
//! the ring, the person's ring and the nonce are arguments read beforehand, so
//! equal arguments give equal bytes, up to the randomness of the signatures.

mod calls;
mod funding;
mod keys;
mod origin;
mod token_holder;

pub use calls::chain_exponent;
pub use funding::{Funding, KeypairFunding};
pub use keys::AssetKeys;
pub use token_holder::{TokenHolder, free_token_context, token_alias};

use std::sync::Arc;

use subxt::{tx::Signer, utils::H256};

use self::{
	calls::{
		CodecPreservation, LoadWithCoinArgs, SplitArgs, TransferArgs, UnloadArgs, UnpaidBatchArgs,
		UnpaidLoadInput, split_into,
	},
	funding::FundingSigner,
	origin::{AsCoinageExtension, UnloadProofs},
};
use super::{
	Asset, ChainParams, CoinSecret, Exponent, chain,
	ledger::{AssetRecord, TokenId, total_value},
	namespace::InvalidEntropy,
	record_params::Call,
};
use crate::{
	chain::{
		ExtrinsicBuildError, ExtrinsicBuilder, ExtrinsicService, HashAndNumber, MortalExtrinsic,
	},
	host_internal::{extrinsic::Sr25519Signer, sso_messages::RingVrfError},
	runtime::membership::{RingSnapshot, RingVrfSignerError},
};

/// The context an unload's entry proofs are built in.
pub const UNLOADING_RECYCLER_CONTEXT: [u8; 32] = *b"pop:polkadot.network/coinrecyclr";

/// One transaction to build: the call, and its inputs and outputs as C1's
/// rows name them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
	/// The call.
	pub call: Call,
	/// What it consumes.
	pub inputs: Vec<Asset>,
	/// What it creates.
	pub outputs: Vec<AssetRecord>,
}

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

/// Why a transaction could not be built.
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
pub enum AssemblyError {
	/// The recovery phrase's entropy gives no key.
	#[from]
	Entropy(InvalidEntropy),
	/// A ring-VRF operation failed.
	#[from(RingVrfError, RingVrfSignerError)]
	Vrf(RingVrfSignerError),
	/// The secret of a coin is not a key.
	#[display("a coin secret is unusable: {_0}")]
	#[from(skip)]
	CoinSecret(#[error(not(source))] String),
	/// The rows of the record do not fit its call.
	#[display("the rows of a transaction lack {_0}")]
	#[from(skip)]
	Missing(#[error(not(source))] &'static str),
	/// The extrinsic builder failed.
	#[from]
	Build(ExtrinsicBuildError),
}

/// Assembles transactions that are all born at one block.
pub struct Assembler {
	extrinsics: ExtrinsicService,
	genesis: H256,
	keys: AssetKeys,
	params: ChainParams,
}

impl Assembler {
	/// An assembler for the chain `genesis`, whose transactions are born at
	/// `birth`. The runtime there is read once now.
	pub async fn with_birth_block(
		birth: HashAndNumber,
		service: &ExtrinsicService,
		genesis: H256,
		keys: AssetKeys,
		params: ChainParams,
	) -> Result<Self, ExtrinsicBuildError> {
		let extrinsics = service.cache_runtime_at(genesis, birth).await?;
		Ok(Self { extrinsics, genesis, keys, params })
	}

	/// The signed bytes of a split, a transfer or a recycling of the coin that
	/// `secret` controls.
	pub async fn assemble_coin_spend(
		&self,
		tx: &Transaction,
		secret: &CoinSecret,
	) -> Result<MortalExtrinsic, AssemblyError> {
		let signer = Sr25519Signer::from_secret_bytes(secret.as_bytes())
			.map_err(AssemblyError::CoinSecret)?;
		let builder = self.with_coin_call(tx, signer.account_id().0)?;
		let builder = builder.with_extension(AsCoinageExtension::Coin).with_origin(&signer);
		Ok(builder.with_nonce(0).build().await?)
	}

	/// The builder of `tx`, a call that the coin at `account` signs.
	fn with_coin_call(
		&self,
		tx: &Transaction,
		account: [u8; 32],
	) -> Result<ExtrinsicBuilder<'_>, AssemblyError> {
		let builder = self.start_build(self.params.config().longest_window);
		let output = tx.outputs.first().ok_or(AssemblyError::Missing("an output"))?;
		match tx.call {
			Call::Split => {
				let args = SplitArgs { split_into: split_into(&tx.outputs, &self.keys)? };
				Ok(builder.with_call_args(chain::PALLET, chain::SPLIT, args))
			},
			Call::Transfer => {
				let args = TransferArgs { to: self.keys.coin_account(&output.asset)? };
				Ok(builder.with_call_args(chain::PALLET, chain::TRANSFER, args))
			},
			Call::Recycle => {
				let args = self.recycle_args(output, account)?;
				Ok(builder.with_call_args(chain::PALLET, chain::LOAD_WITH_COIN, args))
			},
			Call::UnloadToCoins | Call::UnloadToExternal(_) | Call::Load(_) => {
				Err(AssemblyError::Missing("a coin input"))
			},
		}
	}

	/// The arguments that recycle the coin at `account` into the entry `output`.
	fn recycle_args(
		&self,
		output: &AssetRecord,
		account: [u8; 32],
	) -> Result<LoadWithCoinArgs, AssemblyError> {
		let (member_key, proof_of_ownership) = self.keys.owned_member(&output.asset, account)?;
		Ok(LoadWithCoinArgs { member_key, proof_of_ownership })
	}

	/// The signed bytes of a load that `funding` pays for with `nonce`, valid for
	/// `period` blocks. None when `funding` declined to sign.
	pub async fn assemble_load(
		&self,
		tx: &Transaction,
		funding: Arc<dyn Funding>,
		nonce: u32,
		period: u32,
	) -> Result<Option<MortalExtrinsic>, AssemblyError> {
		let signer = FundingSigner::new(funding);
		let account = signer.account_id().0;
		let items = tx.outputs.iter().map(|output| self.load_item(output, account));
		let args = UnpaidBatchArgs {
			instance_id: self.params.config().instance,
			items: items.collect::<Result<_, _>>()?,
		};
		let builder = self
			.start_build(period)
			.with_call_args(chain::PALLET, chain::LOAD_UNPAID_BATCH, args)
			.with_extension(AsCoinageExtension::Unpaid { nonce })
			.with_origin(&signer)
			.with_nonce(u64::from(nonce));
		let built = builder.build().await?;
		Ok((!signer.has_declined()).then_some(built))
	}

	/// The part of a load that creates `output`, paid by `account`. A load may
	/// empty the account, as the shipped wallet's loads do.
	fn load_item(
		&self,
		output: &AssetRecord,
		account: [u8; 32],
	) -> Result<UnpaidLoadInput, AssemblyError> {
		let (member_key, proof_of_ownership) = self.keys.owned_member(&output.asset, account)?;
		Ok(UnpaidLoadInput {
			preservation: CodecPreservation::Expendable,
			value: chain_exponent(output.exponent),
			member_key,
			proof_of_ownership,
		})
	}

	/// The bytes of an unload that presents `origin`. The proofs take seconds of
	/// computing, so this must not run where other tasks wait for the thread.
	pub async fn assemble_unload(
		&self,
		tx: &Transaction,
		origin: &UnloadOrigin,
	) -> Result<MortalExtrinsic, AssemblyError> {
		let seeds = tx.inputs.iter().map(|entry| self.keys.entry_seed(entry));
		let seeds: Vec<_> = seeds.collect::<Result<_, _>>()?;
		let proofs = UnloadProofs { origin, signers: self.keys.entry_signers(seeds) };
		let args = UnloadArgs {
			instance_id: self.params.config().instance,
			aliases: proofs.aliases()?,
			value: chain_exponent(origin.exponent),
			index: origin.ring.ring_index,
			revision: origin.ring.revision,
		};
		let builder = self.with_unload_call(tx, args, origin.exponent)?;
		let builder = builder.with_extension(AsCoinageExtension::Token(proofs));
		Ok(builder.build().await?)
	}

	/// The builder of the unload `tx` of entries of `exponent`.
	fn with_unload_call(
		&self,
		tx: &Transaction,
		args: UnloadArgs,
		exponent: Exponent,
	) -> Result<ExtrinsicBuilder<'_>, AssemblyError> {
		let builder = self.start_build(self.params.config().longest_window);
		let Call::UnloadToExternal(to) = tx.call else {
			let args = args.into_coins(split_into(&tx.outputs, &self.keys)?);
			return Ok(builder.with_call_args(chain::PALLET, chain::UNLOAD_INTO_COINS, args));
		};
		if tx.outputs.is_empty() {
			let args = args.into_external(to);
			return Ok(builder.with_call_args(chain::PALLET, chain::UNLOAD_INTO_EXTERNAL, args));
		}
		let unloaded = exponent.value() * tx.inputs.len() as u64;
		let paid_out = unloaded.saturating_sub(total_value(&tx.outputs));
		let amount = u128::from(paid_out) * self.params.instance().asset_unit;
		let args = args.into_external_and_loaded(to, amount, self.loaded_coins(&tx.outputs)?);
		Ok(builder.with_call_args(chain::PALLET, chain::UNLOAD_INTO_EXTERNAL_AND_LOADED, args))
	}

	/// The exponent and member key of each entry that an unload's change is loaded
	/// into.
	fn loaded_coins(&self, change: &[AssetRecord]) -> Result<Vec<(i8, [u8; 32])>, AssemblyError> {
		let loaded = |entry: &AssetRecord| {
			Ok((chain_exponent(entry.exponent), self.keys.member(&entry.asset)?))
		};
		change.iter().map(loaded).collect()
	}

	/// A builder of an extrinsic that is valid for `period` blocks.
	fn start_build(&self, period: u32) -> ExtrinsicBuilder<'_> {
		self.extrinsics
			.build_mortal_extrinsic(self.genesis)
			.with_mortality_period(u64::from(period))
	}
}

#[cfg(test)]
mod tests;
