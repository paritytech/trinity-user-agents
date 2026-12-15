//! A call decoded against a chain's metadata, and the text a confirmation
//! shows for it.

use core::fmt::{self, Write};

use parity_scale_codec::Decode;
use scale_info::{PortableRegistry, TypeDef, TypeDefPrimitive};
use subxt::{
	ArcMetadata, Metadata,
	ext::{
		frame_decode::extrinsics::ExtrinsicCallInfo,
		scale_value::{self, Composite, Value, ValueDef, Variant},
	},
};

use super::{
	ExtrinsicBuildError,
	call::{AnyCall, call_info_by_name, encode_call_args},
};
use crate::chain_runtime::encode_hex;

/// The prefix of the generic Substrate address format, for a chain whose
/// metadata names none.
const GENERIC_SS58_PREFIX: u16 = 42;

/// The largest prefix the SS58 format holds: it has 14 bits for one.
const MAX_SS58_PREFIX: u16 = (1 << 14) - 1;

/// A call of a chain, with the metadata it was decoded against.
#[derive(Debug)]
pub struct DecodedCall {
	pallet_name: String,
	call_name: String,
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
		let value = decode_call_checked(metadata, call_data)?;
		Self::from_call_value(value, metadata.clone())
	}

	/// Reads the pallet and call names of a value of the outer `Call` enum.
	fn from_call_value(value: Value<u32>, metadata: ArcMetadata) -> Result<Self, CallDecodeError> {
		let (pallet, call) = pallet_and_call(&value)?;
		let pallet_name = pallet.name.clone();
		let call_name = call.name.clone();
		Ok(Self { pallet_name, call_name, value, metadata })
	}

	/// The pallet the call belongs to, such as `Balances`.
	pub fn pallet_name(&self) -> &str {
		&self.pallet_name
	}

	/// The call within the pallet, such as `transfer_keep_alive`.
	pub fn call_name(&self) -> &str {
		&self.call_name
	}

	/// The whole call as text, in scale-value's notation with indentation.
	/// An `AccountId32` shows in SS58 with the chain's `System::SS58Prefix`.
	/// A byte list shows as quoted text when it holds printable UTF-8, and any
	/// other byte sequence shows in hex.
	pub fn to_text(&self) -> String {
		let formatter = CallTextFormatter {
			metadata: self.metadata.clone(),
			ss58_prefix: ss58_prefix(&self.metadata),
		};
		let mut text = String::new();
		scale_value::stringify::to_writer_custom()
			.pretty()
			.add_custom_formatter(move |value, writer: &mut &mut String| {
				formatter.write(value, writer)
			})
			.write(&self.value, &mut text)
			.expect("writing to a String does not fail");
		text
	}
}

/// A call decoded against one runtime is encoded again against the runtime
/// at birth, so its arguments follow that runtime's types.
impl AnyCall for DecodedCall {
	fn call_info<'m>(
		&self,
		metadata: &'m Metadata,
	) -> Result<ExtrinsicCallInfo<'m, u32>, ExtrinsicBuildError> {
		call_info_by_name(metadata, &self.pallet_name, &self.call_name)
	}

	fn encode_args(
		&self,
		call_info: &ExtrinsicCallInfo<'_, u32>,
		types: &PortableRegistry,
	) -> Result<Vec<u8>, ExtrinsicBuildError> {
		let (_, call) = pallet_and_call(&self.value).expect("decode checked the call's shape");
		encode_call_args(&call.values, call_info, types)
	}
}

/// The pallet's variant and its call's variant in a value of the outer
/// `Call` enum, which holds the pallet's own call enum as its one field.
fn pallet_and_call(value: &Value<u32>) -> Result<(&Variant<u32>, &Variant<u32>), CallDecodeError> {
	let ValueDef::Variant(pallet) = &value.value else {
		return Err(CallDecodeError::NotPalletCall);
	};
	let Some(Value { value: ValueDef::Variant(call), .. }) = pallet.values.values().next() else {
		return Err(CallDecodeError::NotPalletCall);
	};
	Ok((pallet, call))
}

/// `call_data` decoded as one call of the chain `metadata` describes, with
/// nothing after it.
fn decode_call_checked(
	metadata: &Metadata,
	call_data: &[u8],
) -> Result<Value<u32>, CallDecodeError> {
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
	declared_ss58_prefix(metadata).unwrap_or(GENERIC_SS58_PREFIX)
}

/// The address prefix a chain's runtime declares in `System::SS58Prefix`.
///
/// `None` when the runtime declares none, or one that is not a `u16` up to
/// the largest prefix SS58 holds, which is logged.
pub fn declared_ss58_prefix(metadata: &Metadata) -> Option<u16> {
	let system = metadata.pallet_by_name("System");
	let constant = system.and_then(|system| system.constant_by_name("SS58Prefix"))?;
	let prefix = u16::decode(&mut constant.value())
		.inspect_err(|error| tracing::warn!(%error, "System::SS58Prefix is not a u16"))
		.ok()?;
	if prefix > MAX_SS58_PREFIX {
		tracing::warn!(prefix, "System::SS58Prefix is beyond the prefixes SS58 holds");
		return None;
	}
	Some(prefix)
}

/// Writes the values whose type calls for it: accounts as addresses and byte
/// sequences as text or hex. scale-value writes every other value itself.
struct CallTextFormatter {
	metadata: ArcMetadata,
	ss58_prefix: u16,
}

impl CallTextFormatter {
	/// Writes `value` when its type calls for it, and answers `None` to leave
	/// it to scale-value.
	fn write(&self, value: &Value<u32>, writer: &mut impl Write) -> Option<fmt::Result> {
		let text = self.account_text(value).or_else(|| self.bytes_text(value))?;
		Some(writer.write_str(&text))
	}

	/// An `AccountId32` as its SS58 address.
	fn account_text(&self, value: &Value<u32>) -> Option<String> {
		if self.type_name(value.context) != Some("AccountId32") {
			return None;
		}
		let public_key: [u8; 32] = self.inner_bytes(value)?.try_into().ok()?;
		Some(ss58_address(public_key, self.ss58_prefix))
	}

	/// A byte list as quoted text when it is printable UTF-8, and any other
	/// byte sequence in hex. Fixed-size arrays are hashes and keys, so they
	/// always show in hex.
	fn bytes_text(&self, value: &Value<u32>) -> Option<String> {
		let bytes = self.bytes(value)?;
		let is_list = matches!(self.type_def(value.context), Some(TypeDef::Sequence(_)));
		let text = if is_list { printable_text(&bytes) } else { None };
		Some(text.map_or_else(|| encode_hex(&bytes), |text| format!("{text:?}")))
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
		let element = match self.type_def(type_id) {
			Some(TypeDef::Sequence(sequence)) => sequence.type_param.id,
			Some(TypeDef::Array(array)) => array.type_param.id,
			_ => return false,
		};
		let element_def = self.type_def(element);
		matches!(element_def, Some(TypeDef::Primitive(TypeDefPrimitive::U8)))
	}

	fn type_def(&self, type_id: u32) -> Option<&TypeDef<scale_info::form::PortableForm>> {
		self.metadata.types().resolve(type_id).map(|ty| &ty.type_def)
	}

	fn type_name(&self, type_id: u32) -> Option<&str> {
		self.metadata.types().resolve(type_id)?.path.segments.last().map(String::as_str)
	}
}

/// `bytes` as text when they are non-empty UTF-8 with no control characters.
fn printable_text(bytes: &[u8]) -> Option<&str> {
	let text = core::str::from_utf8(bytes).ok()?;
	let printable = !text.is_empty() && !text.chars().any(char::is_control);
	printable.then_some(text)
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
