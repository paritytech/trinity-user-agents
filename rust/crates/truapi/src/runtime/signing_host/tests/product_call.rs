//! A call a product hands over through `create_and_submit_transaction`, on a
//! signing host, which serves it.

use super::*;
use crate::test_support::remark_hand_over_request;
use truapi::{
	latest::HostCreateAndSubmitTransactionError,
	versioned::signing::HostCreateAndSubmitTransactionError as VersionedError,
};

fn hand_over(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
	origin_owner: &str,
	genesis_hash: [u8; 32],
) -> Result<(), CallError<HostCreateAndSubmitTransactionError>> {
	let request = remark_hand_over_request(origin_owner, genesis_hash);
	futures::executor::block_on(
		runtime.create_and_submit_transaction(&CallContext::default(), request),
	)
	.map(|_| ())
	.map_err(|error| error.map_domain(|VersionedError::V1(error)| error))
}

fn signed_in_runtime() -> ProductRuntimeHost<WalletAccountHolder> {
	let (services, activation) = signing_runtime();
	futures::executor::block_on(activation.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("the local session activates");
	product_runtime(services, activation)
}

/// Only the stack's Asset Hub and People take product calls.
#[test]
fn a_call_on_a_chain_outside_the_stack_is_unsupported() {
	let runtime = signed_in_runtime();

	let error =
		hand_over(&runtime, "myapp.dot", [0x99; 32]).expect_err("the chain is not the stack's");

	std::assert_matches!(
		error,
		CallError::Domain(HostCreateAndSubmitTransactionError::UnsupportedChain)
	);
}

/// Without a signed-in user there is no account to sign with.
#[test]
fn a_call_without_a_signed_in_user_is_denied() {
	let (services, activation) = signing_runtime();
	let asset_hub = services.stack().chains().asset_hub;
	let runtime = product_runtime(services, activation);

	let error = hand_over(&runtime, "myapp.dot", asset_hub).expect_err("nobody is signed in");

	std::assert_matches!(
		error,
		CallError::Domain(HostCreateAndSubmitTransactionError::PermissionDenied)
	);
}

/// Another product's account needs that product's grant, as signing with it
/// does.
#[test]
fn a_call_for_an_account_the_product_was_not_granted_is_denied() {
	let runtime = signed_in_runtime();
	let asset_hub = runtime.connection.services.stack().chains().asset_hub;

	let error =
		hand_over(&runtime, "other-product.dot", asset_hub).expect_err("no grant covers it");

	std::assert_matches!(
		error,
		CallError::Domain(HostCreateAndSubmitTransactionError::PermissionDenied)
	);
}
