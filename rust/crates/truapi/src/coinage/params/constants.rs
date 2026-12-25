//! The coinage pallet's constants, read by name from the runtime description.

use core::time::Duration;

use scale_info::{PortableRegistry, TypeDef};
use subxt::{
	Metadata,
	ext::scale_decode::DecodeAsType,
	metadata::{ConstantMetadata, PalletMetadata},
};

use super::UnsupportedRuntime;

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

	/// The exponent `x` of the ring size that the constant `name` holds. A ring
	/// of that size has `2^x − 257` members.
	pub fn ring_exponent(&self, name: &str) -> Result<u8, UnsupportedRuntime> {
		let constant = self.constant(name)?;
		self.variant_name(constant)
			.and_then(ring_exponent_from_variant)
			.ok_or_else(|| UnsupportedRuntime::new(format!("unknown {name}")))
	}

	fn constant(&self, name: &str) -> Result<&'runtime ConstantMetadata, UnsupportedRuntime> {
		self.pallet
			.constant_by_name(name)
			.ok_or_else(|| UnsupportedRuntime::new(format!("no constant {name}")))
	}

	/// The name of the enum variant that `constant` holds.
	fn variant_name(&self, constant: &ConstantMetadata) -> Option<&'runtime str> {
		let index = *constant.value().first()?;
		let TypeDef::Variant(definition) = &self.types.resolve(constant.ty())?.type_def else {
			return None;
		};
		let variant = definition.variants.iter().find(|variant| variant.index == index)?;
		Some(&variant.name)
	}
}

fn out_of_range(name: &str) -> UnsupportedRuntime {
	UnsupportedRuntime::new(format!("constant {name} is out of range"))
}

/// The ring exponent that a variant of the runtime's `RingExponent` stands for,
/// such as 10 for `R2e10`.
fn ring_exponent_from_variant(name: &str) -> Option<u8> {
	let exponent: u8 = name.strip_prefix("R2e")?.parse().ok()?;
	(9..=16).contains(&exponent).then_some(exponent)
}
