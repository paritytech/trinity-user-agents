//! Fixtures shared by the coinage layer's tests.

use frame_metadata::{
	RuntimeMetadata, RuntimeMetadataPrefixed,
	v16::{PalletMetadata, RuntimeMetadataV16},
};
use parity_scale_codec::{Decode, Encode};
use scale_info::form::PortableForm;
use subxt::{Metadata, constants::Address, utils::H256};

use super::{
	ChainConfig, ChainParams,
	chain::PALLET,
	params::{InstanceRecord, validate},
};

/// Metadata of the Paseo Next People chain, which runs the coinage pallet.
pub const PEOPLE_METADATA_BYTES: &[u8] =
	include_bytes!("../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// [`PEOPLE_METADATA_BYTES`], decoded.
pub fn people_metadata() -> Metadata {
	decode_metadata(PEOPLE_METADATA_BYTES)
}

/// The metadata that `bytes` hold.
pub fn decode_metadata(bytes: &[u8]) -> Metadata {
	Metadata::try_from(decode_prefixed(bytes)).expect("the metadata fixture is subxt metadata")
}

fn decode_prefixed(bytes: &[u8]) -> RuntimeMetadataPrefixed {
	RuntimeMetadataPrefixed::decode(&mut &bytes[..]).expect("the metadata fixture decodes")
}

/// [`people_metadata`] after `change`, for a runtime that differs from the shipped
/// one.
pub fn changed_people_metadata(change: impl FnOnce(&mut RuntimeMetadataV16)) -> Metadata {
	let mut prefixed = decode_prefixed(PEOPLE_METADATA_BYTES);
	let RuntimeMetadata::V16(runtime) = &mut prefixed.1 else {
		panic!("the People fixture is metadata V16");
	};
	change(runtime);
	Metadata::try_from(prefixed).expect("the changed metadata is subxt metadata")
}

/// [`people_metadata`] with `value` as the coinage pallet's constant at `address`.
pub fn people_metadata_with_constant<Constant: Address>(
	address: Constant,
	value: impl Encode,
) -> Metadata {
	changed_people_metadata(|runtime| {
		let mut constants = coinage_pallet(runtime).constants.iter_mut();
		let constant = constants.find(|constant| constant.name == address.constant_name());
		constant.expect("the pallet has the constant").value = value.encode();
	})
}

/// The coinage pallet of `runtime`.
pub fn coinage_pallet(runtime: &mut RuntimeMetadataV16) -> &mut PalletMetadata<PortableForm> {
	let mut pallets = runtime.pallets.iter_mut();
	pallets
		.find(|pallet| pallet.name == PALLET)
		.expect("the runtime has the coinage pallet")
}

/// The shipped configuration of a test network, such as Paseo Next.
pub fn chain_config() -> ChainConfig {
	let test_network = H256::zero();
	ChainConfig::shipped(0, test_network)
}

/// The record of the instance [`chain_config`] names.
pub fn instance_record() -> InstanceRecord {
	InstanceRecord { asset_unit: 10_000 }
}

/// The extension pipeline of the People fixture that carries the coinage
/// origins, as a host maps it.
pub const PEOPLE_EXTENSION_VERSION: Option<u8> = Some(0);

/// Parameters validated from the People fixture with [`chain_config`] and a
/// maximum coin age of 16.
pub fn chain_params() -> ChainParams {
	validate(
		&people_metadata(),
		Some(&instance_record()),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	)
	.expect("the People fixture serves the layer")
}
