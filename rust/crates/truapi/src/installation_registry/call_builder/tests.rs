use std::sync::Arc;

use futures::executor::block_on;
use parity_scale_codec::{Compact, Encode};
use serde_json::Value;
use subxt::ext::frame_decode::extrinsics::decode_extrinsic;

use super::*;
use crate::{
	chain::{ExecReturnValue, ExtrinsicService, RawDispatchError, V4OnlyHost},
	installation_registry::testing::{
		BEST_BLOCK, CONTRACT, DEPOSIT, PlainRecords, asset_hub_metadata, scripted_asset_hub,
		simulation_output,
	},
};

const INSTALLATION: InstallationId = InstallationId([0x5a; 32]);

/// The fee the node estimates for every extrinsic.
const FEE: u128 = 50;

/// What a write needs: the deposit, 20 percent on top of it, and the fee.
const REQUIRED: u128 = DEPOSIT + DEPOSIT / 5 + FEE;

/// Whether a write is funded when its payer holds `balance`, on a node where
/// the simulation ends in `simulation`.
fn is_funded(
	balance: Option<u128>,
	simulation: fn() -> Result<ExecReturnValue, RawDispatchError>,
) -> bool {
	let keys: Arc<dyn DataStoreKeys> = Arc::new(PlainRecords);
	let writer = writer_with_balance(balance, simulation, &keys);
	block_on(writer.read_funds(CONTRACT, INSTALLATION)).unwrap().covers_write
}

fn writer_with_balance(
	balance: Option<u128>,
	simulation: fn() -> Result<ExecReturnValue, RawDispatchError>,
	keys: &Arc<dyn DataStoreKeys>,
) -> ContractRegistryWriter {
	let asset_hub = scripted_asset_hub(move |method, params: &Value| match method {
		"state_getStorage" => balance.map(|balance| balance.encode()),
		"state_call" if params[0] == "ReviveApi_call" => Some(simulation_output(simulation())),
		"state_call" if params[0] == "TransactionPaymentApi_query_info" => {
			let (weight, normal_class) = ((Compact(1u64), Compact(1u64)), 0u8);
			Some((weight, normal_class, FEE).encode())
		},
		_ => None,
	});
	let extrinsics = ExtrinsicService::over_chain(asset_hub.runtime.clone(), Arc::new(V4OnlyHost));
	let caller = EvmContractCaller::new(asset_hub.runtime.clone(), extrinsics, asset_hub.genesis);
	ContractRegistryWriter { caller, asset_hub, keys: Arc::downgrade(keys) }
}

fn succeeds() -> Result<ExecReturnValue, RawDispatchError> {
	Ok(ExecReturnValue { flags: 0, data: Vec::new() })
}

/// A dispatch error of the simulation, as a deposit that the payer cannot cover
/// gives it.
fn cannot_reserve_the_deposit() -> Result<ExecReturnValue, RawDispatchError> {
	Err(RawDispatchError(vec![3, 60, 9, 0, 0, 0]))
}

#[test]
fn a_payer_needs_the_deposit_its_margin_and_the_fee() {
	assert!(is_funded(Some(REQUIRED), succeeds));
	assert!(!is_funded(Some(REQUIRED - 1), succeeds));
}

/// The simulation of an account without a balance fails, so it is not asked. The
/// one of an account with very little ends in a dispatch error. Neither may read
/// as a failed read, or the core would ask again for ever and never claim.
#[test]
fn a_payer_whose_call_cannot_be_simulated_is_not_funded() {
	assert!(!is_funded(None, succeeds));
	assert!(!is_funded(Some(1), cannot_reserve_the_deposit));
}

/// A node that still syncs shows the balance of an old block. Whoever judges the
/// balance has to know that.
#[test]
fn the_funds_name_the_best_block_of_the_node() {
	let keys: Arc<dyn DataStoreKeys> = Arc::new(PlainRecords);
	let writer = writer_with_balance(None, succeeds, &keys);

	let funds = block_on(writer.read_funds(CONTRACT, INSTALLATION)).unwrap();

	assert_eq!(funds, PayerFunds { covers_write: false, block: BEST_BLOCK });
}

/// Other accounts write to the contract between the simulation and the block. A
/// call with exactly the measured limits would then fail on chain.
#[test]
fn a_write_names_the_record_and_limits_20_percent_above_the_measured_ones() {
	let keys: Arc<dyn DataStoreKeys> = Arc::new(PlainRecords);
	let writer = writer_with_balance(Some(REQUIRED), succeeds, &keys);

	let write = block_on(writer.build_write(CONTRACT, INSTALLATION)).unwrap();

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
