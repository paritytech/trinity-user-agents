//! The call an [`ExtrinsicBuilder`](super::ExtrinsicBuilder) carries: a subxt
//! payload, or a call decoded from the bytes a caller encoded.

use scale_info::PortableRegistry;
use subxt::{
	Metadata,
	ext::{
		frame_decode::extrinsics::{ExtrinsicCallInfo, ExtrinsicTypeInfo},
		scale_encode::{EncodeAsFields, Error as ScaleEncodeError, Field, FieldIter, TypeResolver},
	},
	tx::Payload,
};

use super::ExtrinsicBuildError;

/// A call of any payload type, kept unencoded until the build is assembled.
/// `Payload` cannot be boxed itself, since its call data type differs per call.
pub trait AnyCall: Send {
	/// The call's metadata entry.
	fn call_info<'m>(
		&self,
		metadata: &'m Metadata,
	) -> Result<ExtrinsicCallInfo<'m, u32>, ExtrinsicBuildError>;

	/// The call's arguments, encoded against the types `call_info` lists.
	fn encode_args(
		&self,
		call_info: &ExtrinsicCallInfo<'_, u32>,
		types: &PortableRegistry,
	) -> Result<Vec<u8>, ExtrinsicBuildError>;
}

impl<P: Payload + Send> AnyCall for P {
	fn call_info<'m>(
		&self,
		metadata: &'m Metadata,
	) -> Result<ExtrinsicCallInfo<'m, u32>, ExtrinsicBuildError> {
		call_info_by_name(metadata, self.pallet_name(), self.call_name())
	}

	fn encode_args(
		&self,
		call_info: &ExtrinsicCallInfo<'_, u32>,
		types: &PortableRegistry,
	) -> Result<Vec<u8>, ExtrinsicBuildError> {
		encode_call_args(self.call_data(), call_info, types)
	}
}

/// The metadata entry of `pallet`'s call `call`.
pub fn call_info_by_name<'m>(
	metadata: &'m Metadata,
	pallet: &str,
	call: &str,
) -> Result<ExtrinsicCallInfo<'m, u32>, ExtrinsicBuildError> {
	metadata
		.extrinsic_call_info_by_name(pallet, call)
		.map_err(|error| call_error(pallet, call, error.to_string()))
}

/// `args` encoded against the argument types `call_info` lists.
pub fn encode_call_args(
	args: &impl EncodeAsFields,
	call_info: &ExtrinsicCallInfo<'_, u32>,
	types: &PortableRegistry,
) -> Result<Vec<u8>, ExtrinsicBuildError> {
	let mut fields = call_info.args.iter().map(|arg| Field::new(arg.id, Some(&*arg.name)));
	let mut encoded = Vec::new();
	args.encode_as_fields_to(&mut fields, types, &mut encoded).map_err(|error| {
		call_error(&call_info.pallet_name, &call_info.call_name, error.to_string())
	})?;
	Ok(encoded)
}

fn call_error(pallet: &str, call: &str, reason: String) -> ExtrinsicBuildError {
	ExtrinsicBuildError::Call { pallet: pallet.to_string(), call: call.to_string(), reason }
}

/// Call arguments that are already SCALE encoded, written unchanged.
///
/// frame-decode still resolves the pallet and the call from metadata, and
/// writes their indices itself, so these are the bytes after the indices.
pub struct PreencodedCallArgs<'a>(pub &'a [u8]);

impl EncodeAsFields for PreencodedCallArgs<'_> {
	fn encode_as_fields_to<R: TypeResolver>(
		&self,
		_fields: &mut dyn FieldIter<'_, R::TypeId>,
		_types: &R,
		out: &mut Vec<u8>,
	) -> Result<(), ScaleEncodeError> {
		out.extend_from_slice(self.0);
		Ok(())
	}
}

#[cfg(test)]
mod tests;
