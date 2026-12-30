//! Transaction assembly: one transaction as signed bytes, with its call, what authorizes
//! it, its validity window and its signature.
//!
//! [`Assembler`] has one method for each way to authorize a transaction. A coin signs its
//! own spend, an unload presents proofs for its entries and a person's free token, and a
//! load is signed by the account that pays. The assembler reads only the runtime. The
//! rings and the nonce are arguments, so equal arguments give equal bytes, up to the
//! randomness of the signatures and proofs.

mod as_coinage_extension;
mod cached_asset_keys;
mod calls;
mod keys;
mod token_holder;
mod top_up_signer;

pub use as_coinage_extension::UnloadOrigin;
pub use cached_asset_keys::CachedAssetKeys;
pub use keys::{AssetKeys, KeysUnavailable, Seed};
pub use token_holder::TokenHolder;
pub use top_up_signer::{KeypairTopUpSigner, TopUpSigner};

use std::sync::Arc;

use subxt::{
	tx::Signer,
	utils::{AccountId32, H256},
};

use self::{
	as_coinage_extension::{AsCoinageExtension, UnloadProofs},
	calls::{
		CodecPreservation, LoadWithCoinArgs, SplitArgs, TransferArgs, UnloadArgs, UnpaidBatchArgs,
		UnpaidLoadInput, group_split_outputs,
	},
	top_up_signer::SubxtTopUpSigner,
};
use super::{
	Asset, ChainParams, CoinSecret, Exponent, chain,
	ledger::{AssetRecord, total_value},
	namespace::InvalidEntropy,
	record_params::Call,
};
use crate::{
	chain::{ExtrinsicBuildError, ExtrinsicBuilder, ExtrinsicService, MortalExtrinsic, Mortality},
	host_internal::{extrinsic::Sr25519Signer, sso_messages::RingVrfError},
	runtime::membership::RingVrfSignerError,
};

/// The context an unload's entry proofs are built in.
pub const UNLOADING_RECYCLER_CONTEXT: [u8; 32] = *b"pop:polkadot.network/coinrecyclr";

/// One transaction to build, as it was registered.
pub struct Transaction {
	/// The call.
	pub call: Call,
	/// What it consumes.
	pub inputs: Vec<Asset>,
	/// What it creates.
	pub outputs: Vec<AssetRecord>,
}

/// Why a transaction could not be built.
#[must_use]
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
	/// A coin signs only splits, transfers and recyclings.
	#[display("no coin signs the call {_0:?}")]
	#[from(skip)]
	NotACoinCall(#[error(not(source))] Call),
	/// Only an unload is authorized by the proofs of entries.
	#[display("the call {_0:?} is no unload")]
	#[from(skip)]
	NotAnUnloadCall(#[error(not(source))] Call),
	/// An unload cannot give back more than its entries are worth.
	#[display("the change is worth {change} cents, and the unloaded entries only {unloaded}")]
	#[from(skip)]
	ChangeTooLarge {
		/// The value of the change, in cents.
		change: u64,
		/// The value of the entries, in cents.
		unloaded: u64,
	},
	/// Every coin spend creates something.
	#[display("a coin spend has no output")]
	#[from(skip)]
	NoOutput,
	/// The call needs a coin that this layer derived.
	#[display("an asset is no coin of this layer")]
	#[from(skip)]
	NotAnOwnCoin,
	/// The call needs an entry.
	#[display("an asset is no entry")]
	#[from(skip)]
	NotAnEntry,
	/// The proof that an account owns an entry's key has the wrong size.
	#[display("an ownership proof has {length} bytes, expected 64")]
	#[from(skip)]
	SignatureLength {
		/// Its size.
		length: usize,
	},
	/// The extrinsic builder failed.
	#[from]
	Build(ExtrinsicBuildError),
}

impl AssemblyError {
	/// Whether the call does not fit the inputs and outputs of the transaction, so that it can
	/// never be built.
	pub fn is_from_wrong_plan(&self) -> bool {
		match self {
			Self::NotACoinCall(_) |
			Self::NotAnUnloadCall(_) |
			Self::ChangeTooLarge { .. } |
			Self::NoOutput |
			Self::NotAnOwnCoin |
			Self::NotAnEntry => true,
			Self::Entropy(_) |
			Self::Vrf(_) |
			Self::CoinSecret(_) |
			Self::SignatureLength { .. } |
			Self::Build(_) => false,
		}
	}
}

/// Assembles transactions that all have one era.
pub struct Assembler {
	extrinsics: ExtrinsicService,
	mortality: Mortality,
	genesis: H256,
	keys: AssetKeys,
	params: ChainParams,
}

impl Assembler {
	/// An assembler for the chain `genesis`, whose transactions have the era
	/// `mortality`. The runtime at its first block is read once now.
	pub async fn new(
		mortality: Mortality,
		service: &ExtrinsicService,
		genesis: H256,
		keys: AssetKeys,
		params: ChainParams,
	) -> Result<Self, ExtrinsicBuildError> {
		let extrinsics = service.cache_runtime_at(genesis, mortality.birth()).await?;
		Ok(Self { extrinsics, mortality, genesis, keys, params })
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
		let builder = self.with_coin_call(tx, &signer.account_id())?;
		let builder = builder.with_extension(AsCoinageExtension::Coin).with_origin(&signer);
		Ok(builder.with_nonce(0).build().await?)
	}

	/// The builder of `tx`, a call that the coin at `account` signs.
	fn with_coin_call(
		&self,
		tx: &Transaction,
		account: &AccountId32,
	) -> Result<ExtrinsicBuilder<'_>, AssemblyError> {
		let builder = self.start_build();
		let output = tx.outputs.first().ok_or(AssemblyError::NoOutput)?;
		match tx.call {
			Call::Split => {
				let split_into = group_split_outputs(&tx.outputs, &self.keys)?;
				let args = SplitArgs { split_into };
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
				Err(AssemblyError::NotACoinCall(tx.call))
			},
		}
	}

	/// The arguments that recycle the coin at `account` into the entry `output`.
	fn recycle_args(
		&self,
		output: &AssetRecord,
		account: &AccountId32,
	) -> Result<LoadWithCoinArgs, AssemblyError> {
		let (member_key, proof_of_ownership) =
			self.keys.member_with_ownership_proof(&output.asset, account)?;
		Ok(LoadWithCoinArgs { member_key, proof_of_ownership })
	}

	/// The signed bytes of a load that the account of `signer` pays for with `nonce`. None
	/// when `signer` declined to sign.
	pub async fn assemble_load(
		&self,
		tx: &Transaction,
		signer: Arc<dyn TopUpSigner>,
		nonce: u32,
	) -> Result<Option<MortalExtrinsic>, AssemblyError> {
		let signer = SubxtTopUpSigner::new(signer);
		let account = signer.account_id();
		let items = tx.outputs.iter().map(|output| self.load_item(output, &account));
		let args = UnpaidBatchArgs {
			instance_id: self.params.config().instance,
			items: items.collect::<Result<_, _>>()?,
		};
		let builder = self
			.start_build()
			.with_call_args(chain::PALLET, chain::LOAD_UNPAID_BATCH, args)
			.with_extension(AsCoinageExtension::Unpaid { nonce })
			.with_origin(&signer)
			.with_nonce(u64::from(nonce));
		let built = builder.build().await?;
		Ok((!signer.has_declined()).then_some(built))
	}

	/// The part of a load that creates `output`, paid by `account`. A load may
	/// empty the account.
	fn load_item(
		&self,
		output: &AssetRecord,
		account: &AccountId32,
	) -> Result<UnpaidLoadInput, AssemblyError> {
		let (member_key, proof_of_ownership) =
			self.keys.member_with_ownership_proof(&output.asset, account)?;
		Ok(UnpaidLoadInput {
			preservation: CodecPreservation::Expendable,
			value: output.exponent.to_chain(),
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
			value: origin.exponent.to_chain(),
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
		match tx.call {
			Call::UnloadToCoins => {
				let args = args.into_coins(group_split_outputs(&tx.outputs, &self.keys)?);
				let builder = self.start_build();
				Ok(builder.with_call_args(chain::PALLET, chain::UNLOAD_INTO_COINS, args))
			},
			Call::UnloadToExternal(account) => {
				self.with_external_unload_call(tx, args, exponent, account)
			},
			Call::Split | Call::Transfer | Call::Recycle | Call::Load(_) => {
				Err(AssemblyError::NotAnUnloadCall(tx.call))
			},
		}
	}

	/// The builder of the unload `tx`, which pays `account` what its entries are worth, less
	/// the change. The change is loaded into fresh entries in the same transaction, and the
	/// pallet has a call of its own for that.
	fn with_external_unload_call(
		&self,
		tx: &Transaction,
		args: UnloadArgs,
		exponent: Exponent,
		account: AccountId32,
	) -> Result<ExtrinsicBuilder<'_>, AssemblyError> {
		let builder = self.start_build();
		if tx.outputs.is_empty() {
			let args = args.into_external(account.0);
			return Ok(builder.with_call_args(chain::PALLET, chain::UNLOAD_INTO_EXTERNAL, args));
		}
		let unloaded: u64 = tx.inputs.iter().map(|_entry| exponent.value()).sum();
		let change = total_value(&tx.outputs);
		let paid_out = unloaded
			.checked_sub(change)
			.ok_or(AssemblyError::ChangeTooLarge { change, unloaded })?;
		let amount = u128::from(paid_out) * self.params.asset_unit().get();
		let change_entries = self.change_entries(&tx.outputs)?;
		let args = args.into_external_and_loaded(account.0, amount, change_entries);
		Ok(builder.with_call_args(chain::PALLET, chain::UNLOAD_INTO_EXTERNAL_AND_LOADED, args))
	}

	/// The exponent and the member key of each entry that the change of an unload is loaded
	/// into.
	fn change_entries(&self, change: &[AssetRecord]) -> Result<Vec<(i8, [u8; 32])>, AssemblyError> {
		let entry =
			|entry: &AssetRecord| Ok((entry.exponent.to_chain(), self.keys.member(&entry.asset)?));
		change.iter().map(entry).collect()
	}

	/// A builder of an extrinsic with the era of this assembler.
	fn start_build(&self) -> ExtrinsicBuilder<'_> {
		self.extrinsics
			.build_mortal_extrinsic(self.genesis)
			.with_mortality_period(self.mortality.period())
	}
}

#[cfg(test)]
mod tests;
