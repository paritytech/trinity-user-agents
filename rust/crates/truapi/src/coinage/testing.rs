//! Fixtures shared by the coinage layer's tests.

use parity_scale_codec::Decode;
use subxt::{Metadata, utils::H256};

use super::{
	ChainConfig, ChainParams,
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
	let prefixed = frame_metadata::RuntimeMetadataPrefixed::decode(&mut &bytes[..])
		.expect("the metadata fixture decodes");
	Metadata::try_from(prefixed).expect("the metadata fixture is subxt metadata")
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
