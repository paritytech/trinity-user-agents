//! Durable product transactions through `Signing`, on a signing host, which
//! serves them once its durable engine runs.

use tempfile::TempDir;
use truapi::{
	latest::{HostCreateAndSubmitTransactionError, HostDurableGroupError},
	versioned::signing::{
		HostCreateAndSubmitTransactionError as VersionedError,
		HostDurableGroupError as VersionedGroupError, HostDurableGroupItem,
		HostDurableGroupRequest, HostDurableGroupResponse, HostListDurableGroupsRequest,
		HostListDurableGroupsResponse,
	},
};

use super::{cross_product_account::cache_grant, *};
use crate::{
	durable::{DurableRegistry, FakeChain, engine_on},
	product_transactions::{
		ProductDomains, ProductTransactions, ProductTransactionsDeps, offline_asset_hub,
		with_product_transactions,
	},
	store::open_temporary_core_db,
	test_support::remark_hand_over_request,
};

/// Installs products' transactions on `services`, signed by `authority`'s
/// wallet, as core services do. The directory holds their database.
fn install_product_transactions(
	services: &Arc<RuntimeServices>,
	authority: &Arc<SigningHost>,
) -> TempDir {
	let (dir, db) = open_temporary_core_db();
	let chains = services.stack().chains();
	let domains =
		ProductDomains { asset_hub: chains.asset_hub.into(), people: chains.people.into() };
	let signer = Arc::new(Arc::downgrade(authority));
	let extrinsics = offline_asset_hub();
	let registry = with_product_transactions(
		DurableRegistry::new(),
		&domains,
		signer.clone(),
		extrinsics.clone(),
	);
	let chain = FakeChain::new(130, 140);
	services.install_product_transactions(ProductTransactions::new(ProductTransactionsDeps {
		db: db.clone(),
		engine: engine_on(db, registry),
		domains,
		signer,
		extrinsics,
		heads: chain.clone(),
		blocks: chain,
	}));
	dir
}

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

fn group_keys(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> Result<Vec<String>, CallError<HostDurableGroupError>> {
	let request =
		HostDurableGroupRequest::V1(v01::HostDurableGroupRequest { group: "group".into() });
	let group = futures::executor::block_on(runtime.query_group(&CallContext::default(), request));
	group
		.map(|HostDurableGroupResponse::V1(group)| {
			group.transactions.into_iter().map(|transaction| transaction.key).collect()
		})
		.map_err(|error| error.map_domain(|VersionedGroupError::V1(error)| error))
}

/// The keys in the first item that observing the group "group" through
/// `runtime` yields.
fn first_observed_keys(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> Result<Vec<String>, CallError<HostDurableGroupError>> {
	use futures::StreamExt;

	let request =
		HostDurableGroupRequest::V1(v01::HostDurableGroupRequest { group: "group".into() });
	let mut observed =
		futures::executor::block_on(runtime.observe_group(&CallContext::default(), request));
	let first = futures::executor::block_on(observed.next()).expect("the observation yields");
	first
		.map(|HostDurableGroupItem::V1(group)| {
			group.transactions.into_iter().map(|transaction| transaction.key).collect()
		})
		.map_err(|error| error.map_domain(|VersionedGroupError::V1(error)| error))
}

/// A host whose durable engine runs, with the user signed in. The directory
/// holds the engine's database.
fn signed_in_host(platform: Arc<StubPlatform>) -> (TempDir, Arc<SigningHost>) {
	let (services, activation) = signing_runtime_with_platform(platform);
	let dir = install_product_transactions(&services, &activation);
	futures::executor::block_on(activation.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("the local session activates");
	(dir, activation)
}

/// A runtime of `caller` on a host from [`signed_in_host`].
fn signed_in_runtime_for(
	platform: Arc<StubPlatform>,
	caller: &str,
) -> (TempDir, ProductRuntimeHost<WalletAccountHolder>) {
	let (dir, host) = signed_in_host(platform);
	(dir, product_runtime_for(host.services.clone(), host, caller))
}

fn asset_hub(runtime: &ProductRuntimeHost<WalletAccountHolder>) -> [u8; 32] {
	runtime.connection.services.stack().chains().asset_hub
}

/// A host whose durable engine does not run cannot keep a product's calls.
#[test]
fn a_host_without_the_durable_engine_does_not_serve_product_calls() {
	let (services, activation) = signing_runtime();
	futures::executor::block_on(activation.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("the local session activates");
	let runtime = product_runtime(services, activation);
	let asset_hub = asset_hub(&runtime);

	let error = hand_over(&runtime, "myapp.dot", asset_hub).expect_err("no engine runs");

	std::assert_matches!(error, CallError::Unsupported);
}

/// Without a signed-in user there is no account to sign with.
#[test]
fn a_call_without_a_signed_in_user_is_denied() {
	let (services, activation) = signing_runtime();
	let _dir = install_product_transactions(&services, &activation);
	let runtime = product_runtime(services, activation);
	let asset_hub = asset_hub(&runtime);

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
	let (_dir, runtime) = signed_in_runtime_for(Arc::new(StubPlatform::default()), "myapp.dot");
	let asset_hub = asset_hub(&runtime);

	let error =
		hand_over(&runtime, "other-product.dot", asset_hub).expect_err("no grant covers it");

	std::assert_matches!(
		error,
		CallError::Domain(HostCreateAndSubmitTransactionError::PermissionDenied)
	);
}

/// The product's own account needs no prompt, and its call is kept under
/// the product's group and key.
#[test]
fn a_products_own_call_is_kept_without_a_prompt() {
	let platform = Arc::new(StubPlatform::default());
	let (_dir, runtime) = signed_in_runtime_for(platform.clone(), "myapp.dot");
	let asset_hub = asset_hub(&runtime);

	hand_over(&runtime, "myapp.dot", asset_hub).expect("the call is kept");

	assert_eq!(group_keys(&runtime), Ok(vec!["key".to_owned()]));
	assert_eq!(*platform.content_reviews.lock().unwrap(), vec![]);
}

/// A call the user declines is never registered, so nothing signs it.
#[test]
fn a_declined_call_is_rejected_and_not_kept() {
	let platform = Arc::new(StubPlatform::default());
	cache_grant(&platform, "dim2.dot", r#"{"dim2next":["context"]}"#);
	let (_dir, runtime) = signed_in_runtime_for(platform, "dim2next.dot");
	let asset_hub = asset_hub(&runtime);

	let error = hand_over(&runtime, "dim2.dot", asset_hub).expect_err("the user declines");

	std::assert_matches!(error, CallError::Domain(HostCreateAndSubmitTransactionError::Rejected));
	assert_eq!(group_keys(&runtime), Err(CallError::Domain(HostDurableGroupError::GroupNotFound)));
}

/// The host keeps calls only on the chains it has a product domain for.
#[test]
fn a_call_on_another_chain_is_unsupported_chain() {
	let (_dir, runtime) = signed_in_runtime_for(Arc::new(StubPlatform::default()), "myapp.dot");

	let error = hand_over(&runtime, "myapp.dot", [0x01; 32]).expect_err("no domain serves it");

	std::assert_matches!(
		error,
		CallError::Domain(HostCreateAndSubmitTransactionError::UnsupportedChain)
	);
}

/// A product follows its call's progress by observing its group, and another
/// product finds no such group.
#[test]
fn a_product_observes_only_its_own_group() {
	let (_dir, host) = signed_in_host(Arc::new(StubPlatform::default()));
	let runtime = product_runtime_for(host.services.clone(), host.clone(), "myapp.dot");
	let other = product_runtime_for(host.services.clone(), host, "other.dot");
	hand_over(&runtime, "myapp.dot", asset_hub(&runtime)).expect("the call is kept");

	assert_eq!(first_observed_keys(&runtime), Ok(vec!["key".to_owned()]));
	assert_eq!(
		first_observed_keys(&other),
		Err(CallError::Domain(HostDurableGroupError::GroupNotFound))
	);
}

/// A product lists only its own groups.
#[test]
fn a_product_lists_only_its_own_groups() {
	let (_dir, host) = signed_in_host(Arc::new(StubPlatform::default()));
	let runtime = product_runtime_for(host.services.clone(), host.clone(), "myapp.dot");
	let other = product_runtime_for(host.services.clone(), host, "other.dot");
	hand_over(&runtime, "myapp.dot", asset_hub(&runtime)).expect("the call is kept");

	let list = |runtime: &ProductRuntimeHost<WalletAccountHolder>| {
		let request = HostListDurableGroupsRequest::V1(v01::HostListDurableGroupsRequest {});
		futures::executor::block_on(runtime.list_groups(&CallContext::default(), request))
			.map(|HostListDurableGroupsResponse::V1(groups)| groups)
			.expect("groups are listed")
	};

	assert_eq!(list(&runtime), vec!["group".to_owned()]);
	assert_eq!(list(&other), Vec::<String>::new());
}

/// A signed transaction is tracked only for a signed-in user, whose products
/// it belongs to.
#[test]
fn a_signed_transaction_without_a_signed_in_user_is_denied() {
	use truapi::{
		latest::HostSubmitTransactionError, versioned::signing::HostSubmitTransactionRequest,
	};

	let (services, activation) = signing_runtime();
	let _dir = install_product_transactions(&services, &activation);
	let runtime = product_runtime(services, activation);
	let request = HostSubmitTransactionRequest::V1(v01::HostSubmitTransactionRequest {
		name: v01::DurableTransactionName { group: "group".into(), key: "key".into() },
		genesis_hash: asset_hub(&runtime),
		transaction: vec![0x04],
	});

	let submitted =
		futures::executor::block_on(runtime.submit_transaction(&CallContext::default(), request));

	let submitted = submitted.map_err(|error| {
		error.map_domain(|error| match error {
			truapi::versioned::signing::HostSubmitTransactionError::V1(error) => error,
		})
	});

	std::assert_matches!(
		submitted,
		Err(CallError::Domain(HostSubmitTransactionError::PermissionDenied))
	);
}
