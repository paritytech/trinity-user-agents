//! A call a product hands over through `create_and_submit_transaction`, on a
//! signing host, which serves it once its durable engine runs.

use tempfile::TempDir;

use super::*;
use crate::{
	durable::{DurableRegistry, engine_on},
	store::open_temporary_core_db,
	test_support::remark_hand_over_request,
};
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

/// Installs a durable engine on `services`, as core services do. The
/// directory holds its database.
fn install_durable_engine(services: &RuntimeServices) -> TempDir {
	let (dir, db) = open_temporary_core_db();
	services.install_durable_engine(engine_on(db, DurableRegistry::new()));
	dir
}

/// A signing host with the user signed in.
fn signed_in_host() -> (Arc<RuntimeServices>, Arc<SigningHost>) {
	let (services, activation) = signing_runtime();
	futures::executor::block_on(activation.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("the local session activates");
	(services, activation)
}

/// A runtime on a signing host whose durable engine runs, with the user
/// signed in. The directory holds the engine's database.
fn signed_in_runtime() -> (TempDir, ProductRuntimeHost<WalletAccountHolder>) {
	let (services, activation) = signed_in_host();
	let dir = install_durable_engine(&services);
	(dir, product_runtime(services, activation))
}

/// A host whose durable engine does not run cannot keep a product's calls.
#[test]
fn a_host_without_the_durable_engine_does_not_serve_product_calls() {
	let (services, activation) = signed_in_host();
	let asset_hub = services.stack().chains().asset_hub;
	let runtime = product_runtime(services, activation);

	let error = hand_over(&runtime, "myapp.dot", asset_hub).expect_err("no engine runs");

	std::assert_matches!(error, CallError::Unsupported);
}

/// Without a signed-in user there is no account to sign with.
#[test]
fn a_call_without_a_signed_in_user_is_denied() {
	let (services, activation) = signing_runtime();
	let _dir = install_durable_engine(&services);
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
	let (_dir, runtime) = signed_in_runtime();
	let asset_hub = runtime.connection.services.stack().chains().asset_hub;

	let error =
		hand_over(&runtime, "other-product.dot", asset_hub).expect_err("no grant covers it");

	std::assert_matches!(
		error,
		CallError::Domain(HostCreateAndSubmitTransactionError::PermissionDenied)
	);
}
