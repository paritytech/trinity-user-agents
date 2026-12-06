use parity_scale_codec::DecodeAll;
use serde::{Deserialize, Serialize};
use subxt::{
	Metadata,
	ext::{
		frame_decode::{
			extrinsics::encode_call_data,
			storage::{IntoEncodableValues, StorageTypeInfo, encode_storage_key_with_info},
		},
		scale_decode::DecodeAsType,
		scale_value::Value,
	},
	utils::{AccountId32, H256},
};

use crate::{
	chain::{HashAndNumber, MortalExtrinsic},
	chain_runtime::encode_hex,
	evm_contract::{ReviveCallArgs, Simulation, Weight, encode_simulation},
	host_logic::dotns_gateway::account_to_h160,
};

use super::{
	ExtrinsicBuildError, ExtrinsicVersion, SubstrateSigner,
	builder::{BuildSource, RuntimeAtBirth, start_build},
};

const MAX_METADATA: usize = 8 * 1024 * 1024;
const MAX_IO_BYTES: usize = 4 * 1024 * 1024;

/// Explicit pin for an offline chain operation. The caller verifies provenance of each value.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainPin {
	/// Genesis hash of the chain selected by the trusted host.
	pub genesis: [u8; 32],
	/// Block header hash where the supplied metadata and versions apply.
	pub block: [u8; 32],
	/// Block number of that header, also used as transaction era birth.
	pub number: u64,
	/// Runtime spec version at that block.
	pub spec_version: u32,
	/// Runtime transaction version at that block.
	pub transaction_version: u32,
}

/// Metadata-backed operations pinned to one already verified chain block.
/// Does not open a connection, submit transactions, or widen product permissions.
pub struct PinnedChainAbi {
	pin: ChainPin,
	runtime: RuntimeAtBirth,
}

/// Read request descriptor; a trusted caller sends it through its selected provider.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedChainRead {
	/// Genesis hash for provider selection.
	pub genesis: String,
	/// Pinned block hash, also the final RPC parameter.
	pub block: String,
	/// JSON-RPC method.
	pub method: &'static str,
	/// Exact ordered RPC parameters.
	pub params: Vec<String>,
}

/// A local typed Revive call. Fee limits are explicit; this type does not estimate them.
#[derive(Deserialize)]
#[serde(tag = "call", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ReviveCall {
	/// `Revive.map_account` for the signing account.
	MapAccount,
	/// `Revive.call` with ABI bytes and caller-approved resource limits.
	Call {
		/// Destination contract address.
		contract: [u8; 20],
		/// ABI calldata.
		input: Vec<u8>,
		/// Reference time limit.
		ref_time: u64,
		/// Maximum proof size.
		proof_size: u64,
		/// Maximum storage deposit as a decimal, unsigned 128-bit amount.
		storage_deposit_limit: String,
		/// Balance sent to the contract as a decimal, unsigned 128-bit amount.
		value: String,
	},
}

/// Explicit signer version, nonce, and mortality inputs for a portable build.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionPin {
	/// `None` for V4; `Some(pipeline)` explicitly selects V5.
	pub v5_pipeline: Option<u8>,
	/// Signer nonce provided by the trusted host.
	pub nonce: u64,
	/// Mortal era length in blocks.
	pub period: u64,
	/// Optional explicit `RestrictOrigins` policy for pipelines that declare it.
	pub restrict_origins: Option<bool>,
}

impl PinnedChainAbi {
	/// Decode exact SCALE metadata supplied for this pin.
	pub fn new(pin: ChainPin, mut metadata: &[u8]) -> Result<Self, String> {
		if metadata.len() > MAX_METADATA {
			return Err("runtime metadata exceeds byte limit".into());
		}
		let metadata =
			Metadata::decode_all(&mut metadata).map_err(|e| format!("metadata: {e}"))?.arc();
		let runtime = RuntimeAtBirth {
			birth: HashAndNumber { hash: H256(pin.block), number: pin.number },
			spec_version: pin.spec_version,
			transaction_version: pin.transaction_version,
			metadata,
		};
		Ok(Self { pin, runtime })
	}

	fn metadata(&self) -> &Metadata {
		&self.runtime.metadata
	}

	fn read(&self, method: &'static str, mut params: Vec<String>) -> PinnedChainRead {
		let block = encode_hex(&self.pin.block);
		params.push(block.clone());
		PinnedChainRead { genesis: encode_hex(&self.pin.genesis), block, method, params }
	}

	/// Encode a metadata-backed storage key with caller-supplied typed SCALE values.
	pub fn storage_read(
		&self,
		pallet: &str,
		entry: &str,
		keys: impl IntoEncodableValues,
	) -> Result<PinnedChainRead, String> {
		let metadata = self.metadata();
		let storage = metadata.storage_info(pallet, entry).map_err(|e| e.to_string())?;
		if storage.keys.len() != keys.num_encodable_values() {
			return Err("wrong number of storage key fields".into());
		}
		let key = encode_storage_key_with_info(pallet, entry, keys, &storage, metadata.types())
			.map_err(|e| e.to_string())?;
		Ok(self.read("state_getStorage", vec![encode_hex(&key)]))
	}

	/// Decode a complete value as an expected type using the pinned metadata.
	pub fn decode_storage<T: DecodeAsType>(
		&self,
		pallet: &str,
		entry: &str,
		mut bytes: &[u8],
	) -> Result<T, String> {
		if bytes.len() > MAX_IO_BYTES {
			return Err("storage value exceeds byte limit".into());
		}
		let metadata = self.metadata();
		let storage = metadata.storage_info(pallet, entry).map_err(|e| e.to_string())?;
		let value = T::decode_as_type(&mut bytes, storage.value_id, metadata.types())
			.map_err(|e| e.to_string())?;
		if !bytes.is_empty() {
			return Err("trailing storage bytes".into());
		}
		Ok(value)
	}

	/// Look up the mapped original accounts without hard-coded storage hashers.
	pub fn revive_original_account(&self, address: [u8; 20]) -> Result<PinnedChainRead, String> {
		self.storage_read("Revive", "OriginalAccount", &[Value::from_bytes(address)])
	}

	/// Project the nonce from `System.Account` using the block's storage layout.
	pub fn decode_account_nonce(&self, bytes: &[u8]) -> Result<u64, String> {
		#[derive(DecodeAsType)]
		#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
		struct Nonce {
			nonce: u64,
		}
		self.decode_storage::<Nonce>("System", "Account", bytes)
			.map(|account| account.nonce)
	}

	/// Build the exact scoped `ReviveApi_call` query for a trusted provider.
	pub fn revive_simulation(
		&self,
		origin: &[u8; 32],
		dest: &[u8; 20],
		input: &[u8],
	) -> Result<PinnedChainRead, String> {
		if input.len() > MAX_IO_BYTES {
			return Err("Revive input exceeds byte limit".into());
		}
		Ok(self.read(
			"state_call",
			vec!["ReviveApi_call".into(), encode_hex(&encode_simulation(origin, dest, input))],
		))
	}

	/// Decode the runtime return. Dispatch failure, revert, and invalid bytes remain distinct.
	pub fn decode_simulation(
		&self,
		bytes: &[u8],
	) -> Result<Simulation, crate::evm_contract::EvmContractError> {
		if bytes.len() > MAX_IO_BYTES {
			return Err(crate::evm_contract::EvmContractError::Malformed(
				"Revive output exceeds byte limit".into(),
			));
		}
		Simulation::decode(bytes)
	}

	/// Convert a Substrate AccountId32 using the shared Revive mapper.
	pub fn revive_address(public: &[u8; 32]) -> [u8; 20] {
		account_to_h160(public)
	}

	/// Encode the call against this context without signing anything.
	pub fn revive_call_data(&self, call: ReviveCall) -> Result<Vec<u8>, String> {
		let metadata = self.metadata();
		let result = match call.arguments()? {
			None => encode_call_data("Revive", "map_account", &(), metadata, metadata.types()),
			Some(args) => encode_call_data("Revive", "call", &args, metadata, metadata.types()),
		};
		result.map_err(|e| e.to_string())
	}

	/// Build and sign a mortal Revive call completely offline; never submit or open a provider.
	pub async fn sign_revive_call(
		&self,
		signer: &SubstrateSigner,
		transaction: TransactionPin,
		call: ReviveCall,
	) -> Result<MortalExtrinsic, String> {
		let source = OfflineSource { context: self, transaction };
		let version = transaction.v5_pipeline.map_or(ExtrinsicVersion::V4, |extension_version| {
			ExtrinsicVersion::V5 { extension_version }
		});
		let builder = start_build(&source, H256(self.pin.genesis))
			.with_signer(signer)
			.with_extrinsic_version(version)
			.with_mortality_period(transaction.period);
		let builder = match transaction.restrict_origins {
			Some(restrict) => builder.with_restrict_origins(restrict),
			None => builder,
		};
		let builder = match call.arguments()? {
			None => builder.with_call_args("Revive", "map_account", ()),
			Some(args) => builder.with_call_args("Revive", "call", args),
		};
		builder.build().await.map_err(|e| e.to_string())
	}
}

impl ReviveCall {
	fn arguments(self) -> Result<Option<ReviveCallArgs>, String> {
		match self {
			Self::MapAccount => Ok(None),
			Self::Call { contract, input, ref_time, proof_size, storage_deposit_limit, value } => {
				if input.len() > MAX_IO_BYTES {
					return Err("Revive input exceeds byte limit".into());
				}
				Ok(Some(ReviveCallArgs {
					dest: contract,
					value: value.parse().map_err(|_| "invalid Revive balance")?,
					weight_limit: Weight { ref_time, proof_size },
					storage_deposit_limit: storage_deposit_limit
						.parse()
						.map_err(|_| "invalid Revive storage deposit")?,
					data: input,
				}))
			},
		}
	}
}

struct OfflineSource<'a> {
	context: &'a PinnedChainAbi,
	transaction: TransactionPin,
}

#[async_trait::async_trait]
impl BuildSource for OfflineSource<'_> {
	async fn runtime_at_birth(
		&self,
		_genesis: H256,
	) -> Result<RuntimeAtBirth, ExtrinsicBuildError> {
		Ok(self.context.runtime.clone())
	}

	async fn host_extension_version(
		&self,
		_genesis: H256,
	) -> Result<Option<u8>, ExtrinsicBuildError> {
		Ok(self.transaction.v5_pipeline)
	}

	async fn account_nonce(
		&self,
		_genesis: H256,
		_account: AccountId32,
	) -> Result<u64, ExtrinsicBuildError> {
		Ok(self.transaction.nonce)
	}
}
