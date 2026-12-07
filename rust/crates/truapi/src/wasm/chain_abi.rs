use serde::{Deserialize, de::DeserializeOwned};
use subxt::ext::scale_value::Value;
use wasm_bindgen::prelude::*;
#[cfg(feature = "wasm-signing-host")]
use zeroize::Zeroizing;

use crate::{
	chain::{EvmContractError, PinnedChainAbi, ReviveSimulation},
	host_logic::chain_abi,
};
#[cfg(feature = "wasm-signing-host")]
use crate::host_logic::chain_abi::{HostSr25519, SigningMode};

/// An offline host context; metadata must have been verified at the given chain and block.
#[wasm_bindgen(js_name = PinnedChainAbi)]
pub struct WasmPinnedChainAbi(PinnedChainAbi);

#[wasm_bindgen(js_class = PinnedChainAbi)]
impl WasmPinnedChainAbi {
	/// Supply the block/genesis, runtime versions and exact SCALE metadata for that block.
	#[wasm_bindgen(constructor)]
	pub fn new(pin_json: &str, metadata: &[u8]) -> Result<Self, JsValue> {
		PinnedChainAbi::new(parse(pin_json)?, metadata).map(Self).map_err(rejected)
	}

	/// Build a pinned storage read using metadata-defined key types and hashers.
	#[wasm_bindgen(js_name = storageRead)]
	pub fn storage_read(
		&self,
		pallet: &str,
		entry: &str,
		keys_json: &str,
	) -> Result<String, JsValue> {
		let keys: Vec<StorageKeyPart> = parse(keys_json)?;
		let keys = keys
			.into_iter()
			.map(StorageKeyPart::into_value)
			.collect::<Result<Vec<_>, _>>()?;
		let request = self.0.storage_read(pallet, entry, &keys).map_err(rejected)?;
		serde_json::to_string(&request).map_err(rejected)
	}

	/// Build the pinned storage read for a Revive original account by its H160.
	#[wasm_bindgen(js_name = reviveOriginalAccountRead)]
	pub fn revive_original_account_read(&self, address: &[u8]) -> Result<String, JsValue> {
		let request = self.0.revive_original_account(fixed(address)?).map_err(rejected)?;
		serde_json::to_string(&request).map_err(rejected)
	}

	/// Decode the value of `Revive.OriginalAccount`, for a response that actually exists.
	#[wasm_bindgen(js_name = decodeReviveOriginalAccount)]
	pub fn decode_revive_original_account(&self, bytes: &[u8]) -> Result<Vec<u8>, JsValue> {
		self.0
			.decode_storage::<[u8; 32]>("Revive", "OriginalAccount", bytes)
			.map(|account| account.to_vec())
			.map_err(rejected)
	}

	/// Decode the account nonce using this block's `System.Account` layout.
	#[wasm_bindgen(js_name = decodeAccountNonce)]
	pub fn decode_account_nonce(&self, bytes: &[u8]) -> Result<u64, JsValue> {
		self.0.decode_account_nonce(bytes).map_err(rejected)
	}

	/// Build a pinned read request. It does not send the call or fetch metadata.
	#[wasm_bindgen(js_name = reviveSimulation)]
	pub fn revive_simulation(
		&self,
		account: &[u8],
		dest: &[u8],
		input: &[u8],
	) -> Result<String, JsValue> {
		let request = self
			.0
			.revive_simulation(&fixed(account)?, &fixed(dest)?, input)
			.map_err(rejected)?;
		serde_json::to_string(&request).map_err(rejected)
	}

	/// Distinguish a success from contract revert, dispatch failure, and invalid bytes.
	#[wasm_bindgen(js_name = decodeReviveSimulation)]
	pub fn decode_revive_simulation(&self, bytes: &[u8]) -> Result<WasmReviveSimulation, JsValue> {
		self.0
			.decode_simulation(bytes)
			.map(WasmReviveSimulation)
			.map_err(simulation_error)
	}

	/// Encode a typed Revive transaction call without signing.
	#[wasm_bindgen(js_name = reviveCallData)]
	pub fn revive_call_data(&self, call_json: &str) -> Result<Vec<u8>, JsValue> {
		self.0.revive_call_data(parse(call_json)?).map_err(rejected)
	}

	#[cfg(feature = "wasm-signing-host")]
	/// Build a signed transaction using the specified signer, nonce, era and pipeline. Does not
	/// submit.
	#[wasm_bindgen(js_name = signReviveCall)]
	pub async fn sign_revive_call(
		&self,
		signer: &WasmHostSr25519,
		transaction_json: String,
		call_json: String,
	) -> Result<Vec<u8>, JsValue> {
		self.0
			.sign_revive_call(signer.0.signer(), parse(&transaction_json)?, parse(&call_json)?)
			.await
			.map(|result| result.extrinsic.into_bytes())
			.map_err(rejected)
	}
}

/// A successful Revive simulation's ABI output and execution limits.
#[wasm_bindgen(js_name = ReviveSimulation)]
pub struct WasmReviveSimulation(ReviveSimulation);

#[wasm_bindgen(js_class = ReviveSimulation)]
impl WasmReviveSimulation {
	/// Take the ABI return buffer.
	#[wasm_bindgen(js_name = intoOutput)]
	pub fn into_output(self) -> Vec<u8> {
		self.0.output
	}

	/// Required reference time.
	#[wasm_bindgen(getter, js_name = refTime)]
	pub fn ref_time(&self) -> u64 {
		self.0.weight_required.ref_time
	}

	/// Required proof size.
	#[wasm_bindgen(getter, js_name = proofSize)]
	pub fn proof_size(&self) -> u64 {
		self.0.weight_required.proof_size
	}

	/// Peak deposit, as an atomic-unit decimal string.
	#[wasm_bindgen(getter, js_name = storageDeposit)]
	pub fn storage_deposit(&self) -> String {
		self.0.storage_deposit.to_string()
	}
}

#[cfg(feature = "wasm-signing-host")]
/// An explicitly imported trusted signing key; no access to runtime-held account secrets.
#[wasm_bindgen(js_name = HostSr25519)]
pub struct WasmHostSr25519(HostSr25519);

#[cfg(feature = "wasm-signing-host")]
#[wasm_bindgen(js_class = HostSr25519)]
impl WasmHostSr25519 {
	/// Open a key for the expected public account and explicit `schnorrkel` or `ed25519Expanded`
	/// encoding.
	#[wasm_bindgen(constructor)]
	pub fn new(secret: Vec<u8>, encoding: &str, public: &[u8]) -> Result<Self, JsValue> {
		let secret = Zeroizing::new(secret);
		HostSr25519::new(
			secret.as_slice().try_into().map_err(|_| rejected("expected 64 secret bytes"))?,
			named(encoding)?,
			fixed(public)?,
		)
		.map(Self)
		.map_err(rejected)
	}

	/// Sign exact `substrate` bytes or a `watermarked` raw message.
	pub fn sign(&self, mode: &str, bytes: Vec<u8>) -> Result<Vec<u8>, JsValue> {
		self.0
			.sign(named::<SigningMode>(mode)?, bytes)
			.map(|signature| signature.to_vec())
			.map_err(rejected)
	}
}

/// Verify Substrate sr25519 with the caller's explicit signing mode and account.
#[wasm_bindgen(js_name = verifyHostSr25519)]
pub fn verify_host_sr25519(
	public: &[u8],
	mode: &str,
	bytes: Vec<u8>,
	signature: &[u8],
) -> Result<bool, JsValue> {
	chain_abi::verify_sr25519(fixed(public)?, named(mode)?, bytes, fixed(signature)?)
		.map_err(rejected)
}

/// Build a selector and calldata for typed arguments, without embedding a contract interface.
#[wasm_bindgen(js_name = encodeHostAbiCall)]
pub fn encode_host_abi_call(function: &str, arguments_json: &str) -> Result<Vec<u8>, JsValue> {
	chain_abi::encode_call(function, parse(arguments_json)?).map_err(rejected)
}

/// Decode canonical returns according to the trusted caller's supplied scalar ABI types.
#[wasm_bindgen(js_name = decodeHostAbiReturns)]
pub fn decode_host_abi_returns(types_json: &str, output: &[u8]) -> Result<String, JsValue> {
	let fields: Vec<chain_abi::AbiType> = parse(types_json)?;
	let result = chain_abi::decode_returns(&fields, output).map_err(rejected)?;
	serde_json::to_string(&result).map_err(rejected)
}

/// Apply the canonical Revive AccountId32-to-H160 mapping.
#[wasm_bindgen(js_name = hostReviveAddress)]
pub fn host_revive_address(account: &[u8]) -> Result<Vec<u8>, JsValue> {
	Ok(PinnedChainAbi::revive_address(&fixed(account)?).to_vec())
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
enum StorageKeyPart {
	Bytes(Vec<u8>),
	Unsigned(String),
	Text(String),
}

impl StorageKeyPart {
	fn into_value(self) -> Result<Value, JsValue> {
		Ok(match self {
			Self::Bytes(bytes) => Value::from_bytes(bytes),
			Self::Unsigned(number) => Value::u128(number.parse().map_err(rejected)?),
			Self::Text(text) => Value::string(text),
		})
	}
}

fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N], JsValue> {
	bytes.try_into().map_err(|_| rejected(format!("expected {N} bytes")))
}

fn parse<T: DeserializeOwned>(json: &str) -> Result<T, JsValue> {
	if json.len() > 16 * 1024 * 1024 {
		return Err(rejected("typed input exceeds byte limit"));
	}
	serde_json::from_str(json).map_err(rejected)
}

fn named<T: DeserializeOwned>(name: &str) -> Result<T, JsValue> {
	T::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name))
		.map_err(rejected)
}

fn simulation_error(error: EvmContractError) -> JsValue {
	let name = match error {
		EvmContractError::Reverted { .. } => "ContractReverted",
		EvmContractError::Dispatch { .. } => "ContractDispatchFailed",
		_ => "InvalidContractResult",
	};
	let error = js_sys::Error::new(&error.to_string());
	error.set_name(name);
	error.into()
}

fn rejected(error: impl core::fmt::Display) -> JsValue {
	js_sys::Error::new(&error.to_string()).into()
}
