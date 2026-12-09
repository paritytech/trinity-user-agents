//! The call an [`ExtrinsicBuilder`](super::ExtrinsicBuilder) carries: a subxt
//! payload, or call data the caller encoded already.

use scale_info::PortableRegistry;
use subxt::{
	Metadata,
	ext::{
		frame_decode::extrinsics::{ExtrinsicCallInfo, ExtrinsicTypeInfo},
		scale_encode::{EncodeAsFields, Error as ScaleEncodeError, Field, FieldIter, TypeResolver},
	},
	tx::Payload,
};

use super::{CallDecodeError, ExtrinsicBuildError, decoded_call::decode_whole_call};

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
		metadata
			.extrinsic_call_info_by_name(self.pallet_name(), self.call_name())
			.map_err(|error| call_error(self, error.to_string()))
	}

	fn encode_args(
		&self,
		call_info: &ExtrinsicCallInfo<'_, u32>,
		types: &PortableRegistry,
	) -> Result<Vec<u8>, ExtrinsicBuildError> {
		let mut fields = call_info.args.iter().map(|arg| Field::new(arg.id, Some(&*arg.name)));
		let mut args = Vec::new();
		self.call_data()
			.encode_as_fields_to(&mut fields, types, &mut args)
			.map_err(|error| call_error(self, error.to_string()))?;
		Ok(args)
	}
}

fn call_error(call: &impl Payload, reason: String) -> ExtrinsicBuildError {
	ExtrinsicBuildError::Call {
		pallet: call.pallet_name().to_string(),
		call: call.call_name().to_string(),
		reason,
	}
}

/// SCALE-encoded call data: the pallet index, the call index, then the
/// arguments. The build checks that it is exactly one call of the runtime it
/// is born at.
pub struct RawCall<'a> {
	call_data: &'a [u8],
}

impl<'a> RawCall<'a> {
	/// The call `call_data` encodes.
	pub fn new(call_data: &'a [u8]) -> Self {
		Self { call_data }
	}

	/// The pallet and call index, once the bytes decode as exactly one call
	/// of `metadata`.
	fn checked_indices(&self, metadata: &Metadata) -> Result<(u8, u8), ExtrinsicBuildError> {
		decode_whole_call(metadata, self.call_data)?;
		let (pallet_index, call_index, _) = self.split_indices()?;
		Ok((pallet_index, call_index))
	}

	/// The pallet index, the call index and the encoded arguments.
	fn split_indices(&self) -> Result<(u8, u8, &'a [u8]), CallDecodeError> {
		match self.call_data {
			[pallet_index, call_index, args @ ..] => Ok((*pallet_index, *call_index, args)),
			_ => Err(CallDecodeError::NotPalletCall),
		}
	}
}

impl AnyCall for RawCall<'_> {
	fn call_info<'m>(
		&self,
		metadata: &'m Metadata,
	) -> Result<ExtrinsicCallInfo<'m, u32>, ExtrinsicBuildError> {
		let (pallet_index, call_index) = self.checked_indices(metadata)?;
		metadata
			.extrinsic_call_info_by_index(pallet_index, call_index)
			.map_err(|error| ExtrinsicBuildError::Metadata(error.to_string()))
	}

	fn encode_args(
		&self,
		_call_info: &ExtrinsicCallInfo<'_, u32>,
		_types: &PortableRegistry,
	) -> Result<Vec<u8>, ExtrinsicBuildError> {
		let (_, _, args) = self.split_indices()?;
		Ok(args.to_vec())
	}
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
