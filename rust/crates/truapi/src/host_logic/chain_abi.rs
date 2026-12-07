//! Typed host-only Solidity ABI and sr25519 operations outside product wire traits.

use alloy_dyn_abi::{DynSolType, DynSolValue};
use alloy_primitives::{Address, B256, U256, keccak256};
use schnorrkel::{PublicKey, SecretKey, Signature};
use serde::{Deserialize, Serialize};
use subxt::tx::Signer;

use crate::{
	host_internal::extrinsic::Sr25519Signer,
	host_logic::{product_account::SR25519_SIGNING_CONTEXT, raw_signing::raw_payload_bytes},
};

const MAX_ABI_FIELDS: usize = 32;
const MAX_ABI_BYTES: usize = 4 * 1024 * 1024;

/// Supported scalar ABI fields. Argument and return tuples carry explicit types.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AbiType {
	/// A 20-byte Ethereum address.
	Address,
	/// A fixed 32-byte word.
	Bytes32,
	/// Dynamic bytes.
	Bytes,
	/// A Boolean.
	Bool,
	/// An unsigned 256-bit value.
	Uint256,
}

/// An ABI value paired with its declared type, not inferred from JS numbers.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum AbiValue {
	/// A 20-byte Ethereum address.
	Address([u8; 20]),
	/// A fixed 32-byte word.
	Bytes32([u8; 32]),
	/// Dynamic bytes.
	Bytes(Vec<u8>),
	/// A Boolean.
	Bool(bool),
	/// An unsigned 256-bit integer as a decimal string.
	Uint256(String),
}

impl AbiType {
	fn solidity(self) -> &'static str {
		match self {
			Self::Address => "address",
			Self::Bytes32 => "bytes32",
			Self::Bytes => "bytes",
			Self::Bool => "bool",
			Self::Uint256 => "uint256",
		}
	}

	fn dynamic(self) -> DynSolType {
		match self {
			Self::Address => DynSolType::Address,
			Self::Bytes32 => DynSolType::FixedBytes(32),
			Self::Bytes => DynSolType::Bytes,
			Self::Bool => DynSolType::Bool,
			Self::Uint256 => DynSolType::Uint(256),
		}
	}
}

impl AbiValue {
	fn into_dynamic(self) -> Result<(AbiType, DynSolValue), String> {
		Ok(match self {
			Self::Address(value) => (AbiType::Address, DynSolValue::Address(Address::from(value))),
			Self::Bytes32(value) => {
				(AbiType::Bytes32, DynSolValue::FixedBytes(B256::from(value), 32))
			},
			Self::Bytes(value) => (AbiType::Bytes, DynSolValue::Bytes(value)),
			Self::Bool(value) => (AbiType::Bool, DynSolValue::Bool(value)),
			Self::Uint256(value) => {
				let parsed = U256::from_str_radix(&value, 10)
					.map_err(|_| "invalid uint256 decimal value")?;
				(AbiType::Uint256, DynSolValue::Uint(parsed, 256))
			},
		})
	}

	fn from_dynamic(value: DynSolValue) -> Result<Self, String> {
		match value {
			DynSolValue::Address(value) => Ok(Self::Address(value.into_array())),
			DynSolValue::FixedBytes(value, 32) => Ok(Self::Bytes32(value.0)),
			DynSolValue::Bytes(value) => Ok(Self::Bytes(value)),
			DynSolValue::Bool(value) => Ok(Self::Bool(value)),
			DynSolValue::Uint(value, 256) => Ok(Self::Uint256(value.to_string())),
			_ => Err("unsupported ABI value".into()),
		}
	}
}

/// Derive the selector from the named function and typed arguments and encode its parameters.
pub fn encode_call(name: &str, fields: Vec<AbiValue>) -> Result<Vec<u8>, String> {
	let valid = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
	if name.len() > 128 ||
		!name.bytes().next().is_some_and(|b| valid(b) && !b.is_ascii_digit()) ||
		!name.bytes().all(valid)
	{
		return Err("invalid Solidity function name".into());
	}
	if fields.len() > MAX_ABI_FIELDS {
		return Err("too many ABI fields".into());
	}
	let mut signature = name.to_string();
	signature.push('(');
	let mut values = Vec::with_capacity(fields.len());
	let mut dynamic_bytes = 0usize;
	for value in fields {
		if let AbiValue::Bytes(bytes) = &value {
			dynamic_bytes =
				dynamic_bytes.checked_add(bytes.len()).ok_or("ABI bytes exceed limit")?;
			if dynamic_bytes > MAX_ABI_BYTES {
				return Err("ABI bytes exceed limit".into());
			}
		}
		let (kind, value) = value.into_dynamic()?;
		if !values.is_empty() {
			signature.push(',');
		}
		signature.push_str(kind.solidity());
		values.push(value);
	}
	signature.push(')');
	let encoded = DynSolValue::Tuple(values).abi_encode_params();
	let mut call = Vec::with_capacity(4 + encoded.len());
	call.extend_from_slice(&keccak256(signature)[..4]);
	call.extend_from_slice(&encoded);
	Ok(call)
}

/// Decode an exact canonical ABI tuple, rejecting trailing bytes, nonzero padding and offset
/// aliases.
pub fn decode_returns(fields: &[AbiType], data: &[u8]) -> Result<Vec<AbiValue>, String> {
	if fields.len() > MAX_ABI_FIELDS || data.len() > MAX_ABI_BYTES {
		return Err("ABI return exceeds limit".into());
	}
	let tuple = DynSolType::Tuple(fields.iter().map(|field| field.dynamic()).collect());
	let decoded = tuple.abi_decode_params(data).map_err(|error| error.to_string())?;
	if decoded.abi_encode_params() != data {
		return Err("noncanonical ABI return bytes".into());
	}
	let DynSolValue::Tuple(values) = decoded else {
		return Err("ABI result is not a tuple".into());
	};
	values.into_iter().map(AbiValue::from_dynamic).collect()
}

/// The encoding of an explicitly imported 64-byte sr25519 secret.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SecretEncoding {
	/// Schnorrkel canonical scalar encoding.
	Schnorrkel,
	/// Ed25519-expanded scalar encoding used by some host key stores.
	Ed25519Expanded,
}

/// Whether the operation signs exact bytes or a raw-message watermark.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SigningMode {
	/// Substrate sr25519 signing context over the exact payload bytes.
	Substrate,
	/// Same context with the standard `<Bytes>` watermark for raw messages.
	Watermarked,
}

/// An explicit trusted host signing key. It never looks up authority in a runtime.
pub struct HostSr25519(Sr25519Signer);

impl HostSr25519 {
	/// Import a key only when it matches the expected public account.
	pub fn new(
		secret: &[u8; 64],
		encoding: SecretEncoding,
		expected: [u8; 32],
	) -> Result<Self, String> {
		let secret = match encoding {
			SecretEncoding::Schnorrkel => SecretKey::from_bytes(secret),
			SecretEncoding::Ed25519Expanded => SecretKey::from_ed25519_bytes(secret),
		}
		.map_err(|_| "invalid sr25519 secret")?;
		let signer = Sr25519Signer::from_secret(secret);
		if signer.account_id().0 != expected {
			return Err("sr25519 key does not match the expected signer".into());
		}
		Ok(Self(signer))
	}

	/// The explicit signer for an offline chain build.
	pub fn signer(&self) -> &Sr25519Signer {
		&self.0
	}

	/// Sign exact or watermarked bytes without exposing a key or calling a provider.
	pub fn sign(&self, mode: SigningMode, payload: Vec<u8>) -> Result<[u8; 64], String> {
		let message = signing_bytes(mode, payload)?;
		Ok(self.0.sign_sr25519(&message))
	}
}

/// Verify an exact or watermarked signature in Substrate's sr25519 context.
pub fn verify_sr25519(
	public: [u8; 32],
	mode: SigningMode,
	payload: Vec<u8>,
	signature: [u8; 64],
) -> Result<bool, String> {
	let public = PublicKey::from_bytes(&public).map_err(|_| "invalid sr25519 public key")?;
	let signature = Signature::from_bytes(&signature).map_err(|_| "invalid sr25519 signature")?;
	let message = signing_bytes(mode, payload)?;
	Ok(public.verify_simple(SR25519_SIGNING_CONTEXT, &message, &signature).is_ok())
}

fn signing_bytes(mode: SigningMode, payload: Vec<u8>) -> Result<Vec<u8>, String> {
	match mode {
		SigningMode::Substrate => Ok(payload),
		SigningMode::Watermarked => {
			raw_payload_bytes(truapi::latest::RawPayload::Bytes { bytes: payload }, true)
				.map_err(|error| error.to_string())
		},
	}
}

#[cfg(test)]
mod tests;
