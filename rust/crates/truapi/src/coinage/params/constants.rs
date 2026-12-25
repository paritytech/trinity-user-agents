//! The coinage pallet's constants, read by name from the runtime description.

use core::time::Duration;

use scale_info::PortableRegistry;
use subxt::{
	Metadata,
	ext::scale_decode::DecodeAsType,
	metadata::{ConstantMetadata, PalletMetadata},
};

use super::UnsupportedRuntime;
use crate::runtime::membership::RingExponent;

/// The constants of one pallet, with the types they are encoded in.
pub struct PalletConstants<'runtime> {
	pallet: PalletMetadata<'runtime>,
	types: &'runtime PortableRegistry,
}

impl<'runtime> PalletConstants<'runtime> {
	/// The constants of `pallet`, which is one of the pallets of `runtime`.
	pub fn new(runtime: &'runtime Metadata, pallet: PalletMetadata<'runtime>) -> Self {
		Self { pallet, types: runtime.types() }
	}

	/// The integer constant `name`.
	pub fn number(&self, name: &str) -> Result<i128, UnsupportedRuntime> {
		let constant = self.constant(name)?;
		i128::decode_as_type(&mut constant.value(), constant.ty(), self.types)
			.map_err(|error| UnsupportedRuntime::new(format!("constant {name}: {error}")))
	}

	/// The constant `name`, which counts something.
	pub fn count(&self, name: &str) -> Result<u32, UnsupportedRuntime> {
		u32::try_from(self.number(name)?).map_err(|_| out_of_range(name))
	}

	/// The constant `name`, which is a time in seconds.
	pub fn duration(&self, name: &str) -> Result<Duration, UnsupportedRuntime> {
		let seconds = u64::try_from(self.number(name)?).map_err(|_| out_of_range(name))?;
		Ok(Duration::from_secs(seconds))
	}

	/// The ring size that the constant `name` holds.
	pub fn ring_exponent(&self, name: &str) -> Result<RingExponent, UnsupportedRuntime> {
		let constant = self.constant(name)?;
		RingExponent::decode_as_type(&mut constant.value(), constant.ty(), self.types)
			.map_err(|error| UnsupportedRuntime::new(format!("constant {name}: {error}")))
	}

	fn constant(&self, name: &str) -> Result<&'runtime ConstantMetadata, UnsupportedRuntime> {
		self.pallet
			.constant_by_name(name)
			.ok_or_else(|| UnsupportedRuntime::new(format!("no constant {name}")))
	}
}

fn out_of_range(name: &str) -> UnsupportedRuntime {
	UnsupportedRuntime::new(format!("constant {name} is out of range"))
}
