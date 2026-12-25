//! The check that the runtime has the coinage origins.

use scale_info::{PortableRegistry, TypeDef, TypeDefVariant, form::PortableForm};
use subxt::Metadata;

use super::UnsupportedRuntime;
use crate::coinage::chain;

/// Checks that pipeline `extension_version` carries the coinage origins and
/// the signature a coin origin needs, and that the origins exist by name.
///
/// Every coinage transaction is built with the host's pipeline. Without this
/// check, a wrong mapping would show only when the chain refuses the first
/// transaction.
pub fn check_origins(runtime: &Metadata, extension_version: u8) -> Result<(), UnsupportedRuntime> {
	let pipeline = ExtensionPipeline::find(runtime, extension_version)?;
	let origin_type = pipeline.require_extension(chain::EXTENSION)?;
	pipeline.require_extension(chain::VERIFY_SIGNATURE)?;
	let declared = origin_names(runtime.types(), origin_type)
		.ok_or_else(|| UnsupportedRuntime::new(format!("{} names no origins", chain::EXTENSION)))?;
	let missing = chain::ORIGINS.into_iter().find(|origin| !declared.contains(origin));
	missing.map_or(Ok(()), |origin| {
		Err(UnsupportedRuntime::new(format!("no origin {}::{origin}", chain::EXTENSION)))
	})
}

/// One version of the runtime's transaction extensions.
struct ExtensionPipeline<'runtime> {
	version: u8,
	/// Each extension's identifier and the type of its value.
	extensions: Vec<(&'runtime str, u32)>,
}

impl<'runtime> ExtensionPipeline<'runtime> {
	fn find(runtime: &'runtime Metadata, version: u8) -> Result<Self, UnsupportedRuntime> {
		let extensions = runtime
			.extrinsic()
			.transaction_extensions_by_version(version)
			.ok_or_else(|| UnsupportedRuntime::new(format!("no extension pipeline {version}")))?
			.map(|extension| (extension.identifier(), extension.extra_ty()))
			.collect();
		Ok(Self { version, extensions })
	}

	/// The type of the value of the extension `name`, which the pipeline has to
	/// carry.
	fn require_extension(&self, name: &str) -> Result<u32, UnsupportedRuntime> {
		let found = self.extensions.iter().find(|(identifier, _)| *identifier == name);
		found.map(|(_, value_type)| *value_type).ok_or_else(|| {
			UnsupportedRuntime::new(format!("pipeline {} has no {name}", self.version))
		})
	}
}

/// The variant names of the origin enum inside the extension's value, which
/// is wrapped in a single-field struct and an `Option`.
fn origin_names(types: &PortableRegistry, value_type: u32) -> Option<Vec<&str>> {
	const MAX_WRAPPERS: usize = 4;
	let mut definition = &types.resolve(value_type)?.type_def;
	for _ in 0..MAX_WRAPPERS {
		let Some(wrapped) = wrapped_type(definition) else {
			return variant_names(definition);
		};
		definition = &types.resolve(wrapped)?.type_def;
	}
	None
}

/// The type inside a single-field struct or an `Option`; none for any other
/// type.
fn wrapped_type(definition: &TypeDef<PortableForm>) -> Option<u32> {
	match definition {
		TypeDef::Composite(composite) if composite.fields.len() == 1 => {
			Some(composite.fields[0].ty.id)
		},
		TypeDef::Variant(variant) => option_value_type(variant),
		_ => None,
	}
}

/// The type of the value an `Option` holds; none when the enum is no `Option`.
fn option_value_type(definition: &TypeDefVariant<PortableForm>) -> Option<u32> {
	if definition.variants.len() != 2 {
		return None;
	}
	let some = definition
		.variants
		.iter()
		.find(|variant| variant.name == "Some" && variant.fields.len() == 1)?;
	Some(some.fields[0].ty.id)
}

fn variant_names(definition: &TypeDef<PortableForm>) -> Option<Vec<&str>> {
	let TypeDef::Variant(definition) = definition else { return None };
	Some(definition.variants.iter().map(|variant| variant.name.as_str()).collect())
}
