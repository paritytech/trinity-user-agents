use std::sync::Arc;

use futures::executor::block_on;
use parity_scale_codec::{Compact, Encode};
use subxt::ext::frame_decode::extrinsics::decode_extrinsic;

use super::*;
use crate::{
	chain::{ExtrinsicService, V4OnlyHost},
	installation_registry::testing::{
		CONTRACT, PlainRecords, asset_hub_metadata, scripted_asset_hub, simulation_output,
	},
};

const INSTALLATION: InstallationId = InstallationId([0x5a; 32]);

/// A builder on a node where every simulated call succeeds.
fn call_builder(keys: &Arc<dyn DataStoreKeys>) -> ContractRegistryCallBuilder {
	let asset_hub = scripted_asset_hub(|method, params| {
		let is_simulation = method == "state_call" && params[0] == "ReviveApi_call";
		is_simulation.then(|| simulation_output(Vec::new()))
	});
	let extrinsics = ExtrinsicService::over_chain(asset_hub.runtime.clone(), Arc::new(V4OnlyHost));
	let caller = EvmContractCaller::new(asset_hub.runtime.clone(), extrinsics, asset_hub.genesis);
	ContractRegistryCallBuilder::new(caller, Arc::downgrade(keys))
}

/// Other accounts write to the contract between the simulation and the block. A
/// call with exactly the measured limits would then fail on chain.
#[test]
fn a_write_names_the_record_and_limits_20_percent_above_the_measured_ones() {
	let keys: Arc<dyn DataStoreKeys> = Arc::new(PlainRecords);
	let write = block_on(call_builder(&keys).build_write(CONTRACT, INSTALLATION)).unwrap();

	let metadata = asset_hub_metadata();
	let bytes = write.extrinsic.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &metadata, metadata.types()).unwrap();
	let record = INSTALLATION.0.to_vec();
	let input = registerCoinageInstallationCall { record: record.into() }.abi_encode();
	let limits = (Compact(360u64), Compact(480u64), Compact(720u128));
	let expected = (CONTRACT, Compact(0u128), limits, input).encode();
	assert_eq!(decoded.call_name(), "call");
	assert_eq!(bytes[decoded.call_data_args_range()], expected);
}

/// The call that both apps make, as their ABI coder tests pin it.
#[test]
fn a_registration_encodes_the_record_as_dynamic_bytes_after_the_selector() {
	let record = hex::decode(concat!(
		"b3ee8017efe8450090d9237a0f28236d6b9f3ffbd0629e41fa89da7ce1577e9e",
		"80acfc55b81559e511662b8d79151ac504ca50de705fe6736054d586",
	))
	.unwrap();
	let expected = concat!(
		"e561868d",
		"0000000000000000000000000000000000000000000000000000000000000020",
		"000000000000000000000000000000000000000000000000000000000000003c",
		"b3ee8017efe8450090d9237a0f28236d6b9f3ffbd0629e41fa89da7ce1577e9e",
		"80acfc55b81559e511662b8d79151ac504ca50de705fe6736054d58600000000",
	);
	let call = registerCoinageInstallationCall { record: record.into() }.abi_encode();
	assert_eq!(hex::encode(call), expected);
}
