//! The well-known transaction extensions, as typed values, and the defaults
//! the builder uses for extensions the caller leaves unset.

use scale_info::{PortableRegistry, TypeDef};
use subxt::{
	ext::{
		frame_decode::extrinsics::ExtrinsicExtensionInfoArg,
		scale_decode::visitor::{IgnoreVisitor, decode_with_visitor},
		scale_encode::EncodeAsType,
	},
	utils::{Era, H256},
};

use super::{
	ExtensionError, InheritedImplication, TransactionExtension, extension::SuppliedExtension,
	signature::VerifySignatureExtension,
};
use crate::chain::Mortality;

/// The V5 signature extension's name in metadata.
pub const VERIFY_MULTI_SIGNATURE: &str = "VerifyMultiSignature";

/// The era extension's name in metadata.
pub const CHECK_MORTALITY: &str = "CheckMortality";

/// Signed-extension identifier that carries the `AsResources` authorization.
pub const AS_RESOURCES: &str = "AsResources";

/// Signed-extension identifier that carries the `AsPgas` authorization.
pub const AS_PGAS: &str = "AsPgas";

/// Signed-extension identifier that carries the `AsCoinage` authorization.
pub const AS_COINAGE: &str = "AsCoinage";

/// The origin restriction extension's name in metadata.
pub const RESTRICT_ORIGINS: &str = "RestrictOrigins";

/// What the build knows when it fills well-known extensions.
#[derive(Clone)]
pub struct ChainValues {
	/// The genesis hash the caller configured, never one a node reports.
	pub genesis: H256,
	/// The runtime's spec version at the birth block.
	pub spec_version: u32,
	/// The runtime's transaction version at the birth block.
	pub transaction_version: u32,
	/// The era the extrinsic is signed with.
	pub mortality: Mortality,
	/// The nonce `CheckNonce` carries.
	pub nonce: u64,
}

/// One extension's encoded values.
#[derive(Clone)]
pub struct EncodedExtensionValues {
	/// What the extrinsic carries.
	pub explicit: Vec<u8>,
	/// What only the signer payload carries.
	pub implicit: Vec<u8>,
}

/// An extension whose values are known before the build starts.
#[derive(Clone)]
pub struct ConstantExtension<I, E> {
	name: &'static str,
	implicit: I,
	explicit: E,
}

impl<I, E> TransactionExtension for ConstantExtension<I, E>
where
	I: EncodeAsType + Clone + Send,
	E: EncodeAsType + Clone + Send,
{
	type Implicit = I;
	type Explicit = E;

	fn name(&self) -> &str {
		self.name
	}

	fn implicit(&self) -> I {
		self.implicit.clone()
	}

	fn explicit(&self, _implication: &InheritedImplication) -> Result<E, ExtensionError> {
		Ok(self.explicit.clone())
	}
}

/// `CheckSpecVersion`: the runtime's spec version, signed but not carried.
fn check_spec_version(spec_version: u32) -> ConstantExtension<u32, ()> {
	ConstantExtension { name: "CheckSpecVersion", implicit: spec_version, explicit: () }
}

/// `CheckTxVersion`: the runtime's transaction version, signed but not
/// carried.
fn check_tx_version(transaction_version: u32) -> ConstantExtension<u32, ()> {
	ConstantExtension { name: "CheckTxVersion", implicit: transaction_version, explicit: () }
}

/// `CheckGenesis`: the chain's genesis hash, signed but not carried.
fn check_genesis(genesis: H256) -> ConstantExtension<H256, ()> {
	ConstantExtension { name: "CheckGenesis", implicit: genesis, explicit: () }
}

/// `CheckMortality`'s value: the runtime wraps the era in a one-field struct,
/// which `Era`'s own encoder does not look through.
#[derive(Clone, EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct MortalityEra(pub Era);

/// `CheckMortality`: the era, and the birth block's hash it is signed over.
fn check_mortality(mortality: Mortality) -> ConstantExtension<H256, MortalityEra> {
	let birth = mortality.birth();
	let era = MortalityEra(Era::mortal(mortality.period(), birth.number));
	ConstantExtension { name: CHECK_MORTALITY, implicit: birth.hash, explicit: era }
}

/// `CheckNonce`: the sender's nonce.
fn check_nonce(nonce: u64) -> ConstantExtension<(), u64> {
	ConstantExtension { name: "CheckNonce", implicit: (), explicit: nonce }
}

/// `ChargeAssetTxPayment`'s value.
#[derive(Clone, EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct AssetTxPayment {
	/// The tip to the block author.
	pub tip: u128,
	/// The asset the fee is paid in; `None` is the native asset.
	pub asset_id: Option<()>,
}

/// `ChargeAssetTxPayment` with no tip, paid in the native asset.
fn charge_asset_tx_payment() -> ConstantExtension<(), AssetTxPayment> {
	let payment = AssetTxPayment { tip: 0, asset_id: None };
	ConstantExtension { name: "ChargeAssetTxPayment", implicit: (), explicit: payment }
}

/// `ChargeTransactionPayment` with no tip.
fn charge_transaction_payment() -> ConstantExtension<(), u128> {
	ConstantExtension { name: "ChargeTransactionPayment", implicit: (), explicit: 0 }
}

/// `CheckMetadataHash`'s mode.
#[derive(Clone, EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub enum MetadataHashMode {
	/// The extrinsic does not commit to a metadata hash.
	Disabled,
}

/// `CheckMetadataHash` disabled: no metadata hash in the signed content.
fn check_metadata_hash_disabled() -> ConstantExtension<Option<[u8; 32]>, MetadataHashMode> {
	let mode = MetadataHashMode::Disabled;
	ConstantExtension { name: "CheckMetadataHash", implicit: None, explicit: mode }
}

/// `RestrictOrigins`: whether the call's origin is restricted.
pub fn restrict_origins(restrict: bool) -> ConstantExtension<(), bool> {
	ConstantExtension { name: RESTRICT_ORIGINS, implicit: (), explicit: restrict }
}

/// How the builder fills `name` from the chain's values when the caller
/// leaves it unset, or `None` when `name` has no well-known value.
fn well_known_extension(name: &str) -> Option<fn(&ChainValues) -> SuppliedExtension<'static>> {
	let build: fn(&ChainValues) -> SuppliedExtension<'static> = match name {
		"CheckSpecVersion" => |chain| Box::new(check_spec_version(chain.spec_version)),
		"CheckTxVersion" => |chain| Box::new(check_tx_version(chain.transaction_version)),
		"CheckGenesis" => |chain| Box::new(check_genesis(chain.genesis)),
		CHECK_MORTALITY => |chain| Box::new(check_mortality(chain.mortality)),
		"CheckNonce" => |chain| Box::new(check_nonce(chain.nonce)),
		"ChargeAssetTxPayment" => |_| Box::new(charge_asset_tx_payment()),
		"ChargeTransactionPayment" => |_| Box::new(charge_transaction_payment()),
		"CheckMetadataHash" => |_| Box::new(check_metadata_hash_disabled()),
		RESTRICT_ORIGINS => |_| Box::new(restrict_origins(false)),
		VERIFY_MULTI_SIGNATURE => |_| Box::new(VerifySignatureExtension::disabled()),
		_ => return None,
	};
	Some(build)
}

/// The values an unset extension with no well-known value takes: the
/// defaults of its explicit and implicit types, or `None` when either type
/// has no default.
fn default_values(
	declared: &ExtrinsicExtensionInfoArg<'_, u32>,
	types: &PortableRegistry,
) -> Option<EncodedExtensionValues> {
	let explicit = default_value_for_type(declared.id, types)?;
	let implicit = default_value_for_type(declared.implicit_id, types)?;
	Some(EncodedExtensionValues { explicit, implicit })
}

/// How the builder fills an extension the caller leaves unset.
pub enum UnsetExtension {
	/// With its well-known value, built from the chain's values.
	WellKnown(fn(&ChainValues) -> SuppliedExtension<'static>),
	/// With the defaults of its value types.
	Defaults(EncodedExtensionValues),
}

impl UnsetExtension {
	/// How the builder fills `declared` when the caller leaves it unset.
	///
	/// Its well-known value comes first, then the defaults of its value
	/// types. `None` when it has neither, so a build that leaves it unset
	/// fails and no version whose pipeline lists it can carry that build.
	pub fn try_new(
		declared: &ExtrinsicExtensionInfoArg<'_, u32>,
		types: &PortableRegistry,
	) -> Option<Self> {
		match well_known_extension(&declared.name) {
			Some(build) => Some(Self::WellKnown(build)),
			None => default_values(declared, types).map(Self::Defaults),
		}
	}
}

/// The value an unset extension value of type `type_id` takes: nothing for an
/// empty type, `None` for an `Option`, and no default for anything else.
pub fn default_value_for_type(type_id: u32, types: &PortableRegistry) -> Option<Vec<u8>> {
	if is_empty_type(type_id, types) {
		return Some(Vec::new());
	}
	defaults_to_none(type_id, types).then(|| vec![0x00])
}

/// Whether a type encodes to zero bytes. Every type that is not empty needs
/// at least one byte, so it cannot decode from none.
fn is_empty_type(type_id: u32, types: &PortableRegistry) -> bool {
	decode_with_visitor(&mut &[][..], type_id, types, IgnoreVisitor::new()).is_ok()
}

/// Whether a type is an `Option`, or a one-field struct wrapping one, such as
/// `AsPgas(Option<..>)`.
fn defaults_to_none(type_id: u32, types: &PortableRegistry) -> bool {
	let Some(resolved) = types.resolve(type_id) else {
		return false;
	};
	match &resolved.type_def {
		TypeDef::Variant(_) => resolved.path.segments.last().is_some_and(|name| name == "Option"),
		TypeDef::Composite(composite) if composite.fields.len() == 1 => {
			defaults_to_none(composite.fields[0].ty.id, types)
		},
		_ => false,
	}
}
