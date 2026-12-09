//! A call decoded against a chain's metadata, and the JSON a confirmation
//! shows for it.

use alloy_primitives::{I256, U256};
use parity_scale_codec::Decode;
use scale_info::{PortableRegistry, TypeDef, TypeDefPrimitive};
use serde_json::{Map, Value as Json};
use subxt::{
	ArcMetadata, Metadata,
	ext::scale_value::{self, Composite, Primitive, Value, ValueDef, Variant},
};

use crate::chain_runtime::encode_hex;

/// The prefix of the generic Substrate address format, for a chain whose
/// metadata names none.
const GENERIC_SS58_PREFIX: u16 = 42;

/// A call of a chain, with the metadata it was decoded against.
#[derive(Debug)]
pub struct DecodedCall {
	module_name: String,
	function_name: String,
	value: Value<u32>,
	metadata: ArcMetadata,
}

/// Why call data is not a call of the chain.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum CallDecodeError {
	/// The bytes do not decode as the chain's `Call` enum.
	#[error("the call does not decode: {0}")]
	Malformed(scale_value::scale::DecodeError),
	/// The call decodes, and more bytes follow it.
	#[error("{0} bytes follow the call")]
	LeftoverBytes(usize),
	/// The metadata's `Call` enum does not hold one call enum per pallet.
	#[error("the metadata's Call enum does not nest a call in a pallet variant")]
	NotPalletCall,
}

impl DecodedCall {
	/// Decodes `call_data` as one call of the chain `metadata` describes.
	///
	/// Fails when the bytes do not decode or when bytes follow the call.
	pub fn decode(metadata: &ArcMetadata, call_data: &[u8]) -> Result<Self, CallDecodeError> {
		let value = decode_whole_call(metadata, call_data)?;
		Self::from_call_value(value, metadata.clone())
	}

	/// Reads the pallet and call names of a value of the outer `Call` enum,
	/// which holds the pallet's own call enum as its one field.
	fn from_call_value(value: Value<u32>, metadata: ArcMetadata) -> Result<Self, CallDecodeError> {
		let ValueDef::Variant(pallet) = &value.value else {
			return Err(CallDecodeError::NotPalletCall);
		};
		let Some(Value { value: ValueDef::Variant(call), .. }) = pallet.values.values().next()
		else {
			return Err(CallDecodeError::NotPalletCall);
		};
		let module_name = pallet.name.clone();
		let function_name = call.name.clone();
		Ok(Self { module_name, function_name, value, metadata })
	}

	/// The pallet the call belongs to, such as `Balances`.
	pub fn module_name(&self) -> &str {
		&self.module_name
	}

	/// The call within the pallet, such as `transfer_keep_alive`.
	pub fn function_name(&self) -> &str {
		&self.function_name
	}

	/// The whole call as JSON. A variant is an object keyed by its name, or
	/// its name alone when it has no fields. Byte sequences show in hex, and an
	/// `AccountId32` shows in SS58 with the chain's `System::SS58Prefix`.
	/// Integers wider than 64 bits show as decimal strings.
	pub fn to_json(&self) -> Json {
		let writer = CallJsonWriter {
			types: self.metadata.types(),
			ss58_prefix: ss58_prefix(&self.metadata),
		};
		writer.write(&self.value)
	}
}

fn decode_whole_call(metadata: &Metadata, call_data: &[u8]) -> Result<Value<u32>, CallDecodeError> {
	let mut cursor = call_data;
	let call_type = metadata.outer_enums().call_enum_ty();
	let value = scale_value::scale::decode_as_type(&mut cursor, call_type, metadata.types())
		.map_err(CallDecodeError::Malformed)?;
	if !cursor.is_empty() {
		return Err(CallDecodeError::LeftoverBytes(cursor.len()));
	}
	Ok(value)
}

/// The chain's address prefix from its `System::SS58Prefix` constant, or the
/// generic prefix when the chain declares none or one that is not a `u16`.
fn ss58_prefix(metadata: &Metadata) -> u16 {
	let system = metadata.pallet_by_name("System");
	let Some(constant) = system.and_then(|system| system.constant_by_name("SS58Prefix")) else {
		return GENERIC_SS58_PREFIX;
	};
	u16::decode(&mut constant.value()).unwrap_or_else(|error| {
		tracing::warn!(%error, "System::SS58Prefix is not a u16, so addresses show the generic prefix");
		GENERIC_SS58_PREFIX
	})
}

/// Writes decoded values as JSON, reading each value's type to spot byte
/// sequences and accounts.
struct CallJsonWriter<'types> {
	types: &'types PortableRegistry,
	ss58_prefix: u16,
}

impl CallJsonWriter<'_> {
	fn write(&self, value: &Value<u32>) -> Json {
		if let Some(text) = self.account_or_bytes_text(value) {
			return Json::String(text);
		}
		match &value.value {
			ValueDef::Composite(composite) if self.sequence_element(value.context).is_some() => {
				self.write_elements(composite)
			},
			ValueDef::Composite(composite) => self.write_fields(composite),
			ValueDef::Variant(variant) => self.write_variant(variant),
			ValueDef::Primitive(primitive) => primitive_json(primitive),
			ValueDef::BitSequence(bits) => {
				let bit_text: String = bits.iter().map(bit_char).collect();
				Json::String(bit_text)
			},
		}
	}

	/// The fields of a struct, a tuple or a variant. A single unnamed field
	/// stands for the value it wraps.
	fn write_fields(&self, composite: &Composite<u32>) -> Json {
		match composite {
			Composite::Named(fields) => {
				let fields = fields.iter().map(|(name, value)| (name.clone(), self.write(value)));
				Json::Object(fields.collect())
			},
			Composite::Unnamed(values) if values.len() == 1 => self.write(&values[0]),
			Composite::Unnamed(_) => self.write_elements(composite),
		}
	}

	/// The elements of a sequence, an array or a tuple, as a JSON array.
	fn write_elements(&self, composite: &Composite<u32>) -> Json {
		let elements: Vec<Json> = composite.values().map(|value| self.write(value)).collect();
		Json::Array(elements)
	}

	fn write_variant(&self, variant: &Variant<u32>) -> Json {
		if variant.values.is_empty() {
			return Json::String(variant.name.clone());
		}
		let fields = self.write_fields(&variant.values);
		Json::Object(Map::from_iter([(variant.name.clone(), fields)]))
	}

	/// An account as its SS58 address, or a byte sequence as hex.
	fn account_or_bytes_text(&self, value: &Value<u32>) -> Option<String> {
		if self.type_name(value.context) == Some("AccountId32") {
			let public_key: [u8; 32] = self.inner_bytes(value)?.try_into().ok()?;
			return Some(ss58_address(public_key, self.ss58_prefix));
		}
		self.bytes(value).map(|bytes| encode_hex(&bytes))
	}

	/// The bytes of a newtype over a byte sequence, such as `AccountId32`.
	fn inner_bytes(&self, value: &Value<u32>) -> Option<Vec<u8>> {
		let ValueDef::Composite(Composite::Unnamed(values)) = &value.value else {
			return None;
		};
		let [inner] = values.as_slice() else { return None };
		self.bytes(inner)
	}

	/// The bytes of a value whose type is a sequence or array of `u8`.
	fn bytes(&self, value: &Value<u32>) -> Option<Vec<u8>> {
		if !self.is_byte_sequence(value.context) {
			return None;
		}
		let ValueDef::Composite(composite) = &value.value else { return None };
		composite
			.values()
			.map(|byte| byte.as_u128().and_then(|byte| u8::try_from(byte).ok()))
			.collect()
	}

	fn is_byte_sequence(&self, type_id: u32) -> bool {
		let Some(element) = self.sequence_element(type_id) else { return false };
		let element_def = self.types.resolve(element).map(|ty| &ty.type_def);
		matches!(element_def, Some(TypeDef::Primitive(TypeDefPrimitive::U8)))
	}

	/// The element type of a sequence or array type.
	fn sequence_element(&self, type_id: u32) -> Option<u32> {
		match &self.types.resolve(type_id)?.type_def {
			TypeDef::Sequence(sequence) => Some(sequence.type_param.id),
			TypeDef::Array(array) => Some(array.type_param.id),
			_ => None,
		}
	}

	fn type_name(&self, type_id: u32) -> Option<&str> {
		self.types.resolve(type_id)?.path.segments.last().map(String::as_str)
	}
}

fn primitive_json(primitive: &Primitive) -> Json {
	match primitive {
		Primitive::Bool(value) => Json::Bool(*value),
		Primitive::Char(value) => Json::String(value.to_string()),
		Primitive::String(value) => Json::String(value.clone()),
		Primitive::U128(value) => {
			u64::try_from(*value).map_or_else(|_| Json::String(value.to_string()), Json::from)
		},
		Primitive::I128(value) => {
			i64::try_from(*value).map_or_else(|_| Json::String(value.to_string()), Json::from)
		},
		Primitive::U256(bytes) => Json::String(U256::from_le_bytes(*bytes).to_string()),
		Primitive::I256(bytes) => {
			let raw = U256::from_le_bytes(*bytes);
			Json::String(I256::from_raw(raw).to_string())
		},
	}
}

fn bit_char(bit: bool) -> char {
	if bit { '1' } else { '0' }
}

/// `public_key` as an SS58 address with `prefix`, as Substrate encodes it.
fn ss58_address(public_key: [u8; 32], prefix: u16) -> String {
	let mut data = ss58_prefix_bytes(prefix);
	data.extend_from_slice(&public_key);
	let checksum_preimage = [b"SS58PRE".as_slice(), &data].concat();
	let checksum = sp_crypto_hashing::blake2_512(&checksum_preimage);
	data.extend_from_slice(&checksum[..2]);
	bs58::encode(data).into_string()
}

/// The prefix's 14 bits as Substrate writes them: one byte below 64,
/// otherwise the two-byte form that sets bit 6 of the first byte.
fn ss58_prefix_bytes(prefix: u16) -> Vec<u8> {
	let ident = prefix & 0b0011_1111_1111_1111;
	let [low, high] = ident.to_le_bytes();
	if ident < 64 {
		return vec![low];
	}
	vec![(low >> 2) | 0b0100_0000, high | ((low & 0b11) << 6)]
}

#[cfg(test)]
mod tests;
