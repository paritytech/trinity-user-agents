//! A product's Bulletin allowance target and renewal list, as the wallet
//! answers a paired host about them.
//!
//! The wallet grants allowances unchecked here unless a test says otherwise,
//! so it stores a target without a claim on a chain.

use super::*;
use crate::{
	host_internal::sso_messages::{
		AutoRenewChange, OnExistingAllowancePolicy, ResourceAllocationRequest,
		SsoAllocatableResource, SsoAllocationOutcome,
	},
	platform::CoreStorage,
};
use truapi::latest::{AutoRenewItem, BulletinAmount, RemotePreimageSetAutoRenewError};

const PHOTOS: &str = "photos.dot";
const NOTES: &str = "notes.dot";

/// A platform whose user approves every allocation prompt.
fn approving_platform() -> Arc<StubPlatform> {
	Arc::new(StubPlatform { resource_allocation_confirmed: true, ..StubPlatform::default() })
}

/// A platform whose user declines every allocation prompt.
fn declining_platform() -> Arc<StubPlatform> {
	Arc::new(StubPlatform::default())
}

/// A signing host on `platform`'s storage with a local session, as after an
/// app start.
fn wallet_host(platform: Arc<StubPlatform>) -> Arc<SigningHost> {
	let (_services, authority) = signing_runtime_with_platform(platform);
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	authority.set_grant_allowances_unchecked(true);
	authority
}

fn prompts(platform: &StubPlatform) -> usize {
	platform
		.resource_allocation_reviews
		.lock()
		.expect("review list mutex poisoned")
		.len()
}

/// The storage slot of the active wallet's Bulletin records.
fn records_key(authority: &SigningHost) -> CoreStorageKey {
	let session = authority.accounts().current_session().expect("a session is active");
	CoreStorageKey::BulletinRenewals { root_public_key: session.public_key }
}

/// What the wallet answers a paired host that requests `bytes` as `product`'s
/// target, without the allowance key an allocation carries.
fn request_target(authority: &SigningHost, product: &str, bytes: u64) -> &'static str {
	let request = RemoteMessage::request(
		"target".to_string(),
		ResourceAllocationRequest {
			calling_product_id: ProductId::for_test(product),
			resources: vec![SsoAllocatableResource::BulletinAllowanceTarget(BulletinAmount {
				bytes,
				transactions: 4,
			})],
			on_existing: OnExistingAllowancePolicy::Increase,
		},
	);
	let Ok(Dispatch::Response(answer)) =
		futures::executor::block_on(sso_service(authority).answer(request))
	else {
		panic!("the target request is answered");
	};
	let RemoteMessageData::V1(message) = answer.message.data;
	let outcomes = ResourceAllocationRequest::response_from_message(message)
		.expect("the answer is the request's own response")
		.payload
		.expect("the wallet serves the request");
	match outcomes.as_slice() {
		[SsoAllocationOutcome::Allocated(resource)] => resource.into(),
		[SsoAllocationOutcome::Rejected] => "rejected",
		[SsoAllocationOutcome::NotAvailable] => "not-available",
		_ => panic!("one outcome answers one resource"),
	}
}

fn set_auto_renew(
	authority: &SigningHost,
	product: &str,
	change: AutoRenewChange,
) -> Result<(), RemotePreimageSetAutoRenewError> {
	paired_request(authority, product, change)
}

fn renewal_list(authority: &SigningHost, product: &str) -> Vec<AutoRenewItem> {
	paired_request(authority, product, ()).expect("the wallet answers its renewal list")
}

/// A change that turns auto-renew on for `items`, given as key and size.
fn on(items: &[(u8, u64)]) -> AutoRenewChange {
	AutoRenewChange::On { items: items.iter().map(|(key, size)| item(*key, *size)).collect() }
}

fn item(key: u8, size: u64) -> AutoRenewItem {
	AutoRenewItem { key: vec![key; 32], size }
}

#[test]
fn only_a_target_that_differs_from_the_active_one_prompts() {
	// A product requests its target at every start. The person approved the
	// recurring claims once, so the same target must not ask again, and a
	// lower one still changes what the person agreed to.
	let platform = approving_platform();
	let authority = wallet_host(platform.clone());

	let answers = [
		request_target(&authority, PHOTOS, 1 << 20),
		request_target(&authority, PHOTOS, 1 << 20),
		request_target(&authority, PHOTOS, 1 << 10),
	];

	assert_eq!((answers, prompts(&platform)), (["bulletin-allowance-target"; 3], 2));
}

#[test]
fn a_declined_target_does_not_become_the_active_one() {
	// The wallet claims for a target without asking again, so a target the
	// person declined must leave nothing to claim or renew for.
	let authority = wallet_host(declining_platform());

	let answer = request_target(&authority, PHOTOS, 1 << 20);
	let added = set_auto_renew(&authority, PHOTOS, on(&[(1, 6)]));

	assert_eq!((answer, added), ("rejected", Err(RemotePreimageSetAutoRenewError::NoTarget)));
}

#[test]
fn a_renewal_list_takes_what_fits_the_target() {
	let authority = wallet_host(approving_platform());
	request_target(&authority, PHOTOS, 10);

	let changes = [
		set_auto_renew(&authority, PHOTOS, on(&[(1, 6)])),
		set_auto_renew(&authority, PHOTOS, on(&[(2, 5)])),
		set_auto_renew(&authority, PHOTOS, on(&[(3, 4)])),
		set_auto_renew(&authority, PHOTOS, AutoRenewChange::Off { keys: vec![vec![1; 32]] }),
	];

	assert_eq!(
		(changes, renewal_list(&authority, PHOTOS)),
		(
			[Ok(()), Err(RemotePreimageSetAutoRenewError::TargetExceeded), Ok(()), Ok(())],
			vec![item(3, 4)]
		)
	);
}

#[test]
fn a_request_for_several_keys_is_applied_whole_or_not_at_all() {
	// One request carries the parts of one file. The parts that fit must not
	// be listed without the others.
	let authority = wallet_host(approving_platform());
	request_target(&authority, PHOTOS, 10);

	let changes = [
		set_auto_renew(&authority, PHOTOS, on(&[(1, 6), (2, 5)])),
		set_auto_renew(&authority, PHOTOS, on(&[(3, 6), (4, 4)])),
	];

	assert_eq!(
		(changes, renewal_list(&authority, PHOTOS)),
		(
			[Err(RemotePreimageSetAutoRenewError::TargetExceeded), Ok(())],
			vec![item(3, 6), item(4, 4)]
		)
	);
}

#[test]
fn a_product_reaches_only_its_own_target_and_list() {
	// The paired host names the calling product. One product's target must
	// not pay for another's data, and one product's list is not another's to
	// read.
	let authority = wallet_host(approving_platform());
	request_target(&authority, PHOTOS, 10);
	set_auto_renew(&authority, PHOTOS, on(&[(1, 6)])).expect("photos has a target");

	let added = set_auto_renew(&authority, NOTES, on(&[(2, 1)]));

	assert_eq!(
		(added, renewal_list(&authority, NOTES), renewal_list(&authority, PHOTOS)),
		(Err(RemotePreimageSetAutoRenewError::NoTarget), vec![], vec![item(1, 6)])
	);
}

#[test]
fn a_target_and_its_list_remain_after_an_app_restart() {
	// A target lost on restart would prompt at every launch, and a lost list
	// would stop the renewals without the product learning of it.
	let platform = approving_platform();
	let authority = wallet_host(platform.clone());
	request_target(&authority, PHOTOS, 10);
	set_auto_renew(&authority, PHOTOS, on(&[(1, 6)])).expect("photos has a target");

	let restarted = wallet_host(platform.clone());
	let answer = request_target(&restarted, PHOTOS, 10);

	assert_eq!(
		(answer, prompts(&platform), renewal_list(&restarted, PHOTOS)),
		("bulletin-allowance-target", 1, vec![item(1, 6)])
	);
}

#[test]
fn records_the_wallet_cannot_read_are_discarded() {
	// Bytes in another layout, or a longer encoding whose prefix happens to
	// decode, must not read as targets the person approved. They must not
	// block the product either: it requests its target again.
	let platform = approving_platform();
	let authority = wallet_host(platform.clone());
	request_target(&authority, PHOTOS, 10);
	set_auto_renew(&authority, PHOTOS, on(&[(1, 6)])).expect("photos has a target");
	let key = records_key(&authority);
	let mut longer = futures::executor::block_on(platform.read_core_storage(key.clone()))
		.expect("the stub reads")
		.expect("the wallet stored its records");
	longer.push(0);

	let mut lists = Vec::new();
	for unreadable in [vec![0xff; 8], longer] {
		futures::executor::block_on(platform.write_core_storage(key.clone(), unreadable))
			.expect("the stub writes");
		lists.push(renewal_list(&authority, PHOTOS));
	}
	let answer = request_target(&authority, PHOTOS, 10);

	assert_eq!(
		(lists, answer, prompts(&platform)),
		(vec![vec![], vec![]], "bulletin-allowance-target", 2)
	);
}

#[test]
fn a_target_the_wallet_cannot_review_leaves_the_other_resources_served() {
	// The review reads the person's unused claims from the People chain. With
	// the chain out of reach the target is not available, as when a claim
	// fails, and the rest of the request is still answered.
	let platform = Arc::new(StubPlatform {
		chain_connect_error: Some("people chain unavailable"),
		resource_allocation_confirmed: true,
		..StubPlatform::default()
	});
	let (_services, authority) = signing_runtime_with_platform(platform);
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	let session = authority.accounts().current_session().expect("a session is active");

	let response = futures::executor::block_on(authority.accounts().allocate_resources(
		&CallContext::default(),
		&session,
		&connection(&authority, PHOTOS),
		latest::HostRequestResourceAllocationRequest {
			resources: vec![
				latest::AllocatableResource::BulletinAllowance(Some(BulletinAmount {
					bytes: 1 << 20,
					transactions: 4,
				})),
				latest::AllocatableResource::AutoSigning,
			],
		},
	))
	.expect("the request is answered");

	assert_eq!(
		response.outcomes,
		vec![
			latest::AllocationOutcome::NotAvailable,
			latest::AllocationOutcome::Allocated(latest::AllocatedResource::AutoSigning),
		]
	);
}
