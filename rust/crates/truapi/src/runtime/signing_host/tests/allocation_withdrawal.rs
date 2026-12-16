//! A withdrawal that lands while an allowance registration is in flight:
//! what the chain, the host and the product are each left with, and what a
//! repeat request from the same product then costs.
//!
//! Also a period with no free slot: the replacement the person is asked to
//! agree to, and what each answer leaves on the chain.
//!
//! The chain is scripted end to end, so the registration extrinsic is built,
//! submitted and verified the way it is against People.

use super::*;
use std::sync::Mutex;

use futures::{FutureExt, StreamExt, channel::oneshot};
use frame_metadata::{RuntimeMetadata, RuntimeMetadataPrefixed};
use parity_scale_codec::{Decode, Encode};
use serde_json::{Value, json};
use sp_crypto_hashing::twox_128;

use crate::{
	chain::Node,
	host_internal::sso_messages::{
		self, OnExistingAllowancePolicy, SsoAllocatedResource, SsoAllocationOutcome, Withdrawal,
		v1,
	},
	host_logic::root_entropy::RootEntropy,
	platform::{CoreStorage, StatementSlotHolder, StatementSlotReplacementReview},
	runtime::{
		StatementRenewalTarget,
		allowances::AllowanceResource,
		authority::AccountGrantOutcome,
		signing_host::wallet_account_holder::{UndeliveredGrant, UndeliveredGrantKind},
		statement_allowance::{BulletinAuthorization, proof, slot},
	},
	test_support::{MemoryCoreStorage, RpcResponder},
};
use truapi::versioned::resource_allocation::HostRequestResourceAllocationError;

const PRODUCT_ID: &str = "myapp.dot";

/// A second product on the same wallet.
const OTHER_PRODUCT_ID: &str = "other.dot";

const PEOPLE_METADATA: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// `Members.Collections[LitePeople]` as the live People chain holds it.
const LIVE_LITE_COLLECTION: &str = "0x000001043e000900";

/// Slots each collection has per period, as the scripted budget views answer.
const SLOTS_PER_PERIOD: u32 = 10;

/// The chain's `Timestamp.Now`: later than every slot's `since` of 0 by more
/// than the replacement cooldown, which the scripted views answer as
/// [`SLOTS_PER_PERIOD`] seconds.
const CHAIN_NOW_MILLIS: u64 = 1_000_000;

/// The block every submitted extrinsic lands in.
const INCLUSION_BLOCK: &str = "0xb10c";

/// Long enough for the ring proof, which is the slow step before a submit.
const SUBMIT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Wallet [`ENTROPY`]'s lite-person ring-VRF entropy on the test network.
fn lite_entropy() -> [u8; 32] {
	RootEntropy::new(ENTROPY).derive_lite_person_ring_vrf_entropy(TEST_NETWORK_SUFFIX)
}

/// The product's statement-store allowance keypair.
fn allowance_keypair() -> schnorrkel::Keypair {
	RootEntropy::new(ENTROPY)
		.derive_sr25519_hard_path(&["allowance", "statement-store", PRODUCT_ID])
		.expect("allowance derivation succeeds")
}

/// The account the product's statement-store allowance is registered for.
fn allowance_target() -> [u8; 32] {
	allowance_keypair().public.to_bytes()
}

/// The account `product_id`'s Bulletin allowance is claimed for.
fn bulletin_target_for(product_id: &str) -> [u8; 32] {
	RootEntropy::new(ENTROPY)
		.derive_sr25519_hard_path(&["allowance", "bulletin", product_id])
		.expect("allowance derivation succeeds")
		.public
		.to_bytes()
}

/// Whether `extrinsic` claims long-term storage for a product's Bulletin
/// account.
fn claims_bulletin(extrinsic: &str) -> bool {
	[PRODUCT_ID, OTHER_PRODUCT_ID]
		.iter()
		.any(|product_id| extrinsic.contains(&hex::encode(bulletin_target_for(product_id))))
}

fn period() -> u32 {
	slot::current_period(crate::unix_time::current_unix_secs())
}

/// The hex prefix of every `TransactionStorage.Authorizations` key: what a
/// Bulletin authorization read, and nothing else, carries.
fn bulletin_authorization_prefix() -> &'static str {
	let prefix =
		[twox_128(b"TransactionStorage").as_slice(), twox_128(b"Authorizations").as_slice()].concat();
	Box::leak(hex::encode(prefix).into_boxed_str())
}

/// The id `Resources.get_long_term_storage_claims_per_period` is executed
/// by: the one budget view whose answer is a `u8`.
fn long_term_storage_claims_view_id() -> [u8; 32] {
	let RuntimeMetadataPrefixed(_, RuntimeMetadata::V16(metadata)) =
		RuntimeMetadataPrefixed::decode(&mut &PEOPLE_METADATA[..]).expect("the fixture decodes")
	else {
		panic!("the fixture is V16 metadata")
	};
	metadata
		.pallets
		.iter()
		.find(|pallet| pallet.name == "Resources")
		.expect("People has a Resources pallet")
		.view_functions
		.iter()
		.find(|function| function.name == "get_long_term_storage_claims_per_period")
		.expect("Resources declares the long-term storage claims view")
		.id
}

/// A JSON storage value: `"0x…"` of `bytes`.
fn hex_value(bytes: Vec<u8>) -> Value {
	json!(format!("0x{}", hex::encode(bytes)))
}

/// `Resources.StatementStoreAllowances` entries for the wallet's lite alias
/// of every slot `0..SLOTS_PER_PERIOD`, each holding `target`, in `seq`
/// order: the storage key and the JSON value.
fn slot_entries(target: [u8; 32]) -> Vec<(String, Value)> {
	let entries: Vec<Option<String>> = (0..SLOTS_PER_PERIOD)
		.map(|seq| {
			let entry =
				slot::StatementStoreAllowanceEntry { account_id: target, seq, since: 0 }.encode();
			Some(format!(r#""0x{}""#, hex::encode(entry)))
		})
		.collect();
	let row: Value = serde_json::from_str(&slot::testing::slot_row(
		lite_entropy(),
		TEST_NETWORK_SUFFIX.as_bytes(),
		period(),
		&entries,
	))
	.expect("slot row is JSON");
	row[0]["changes"]
		.as_array()
		.expect("a change set")
		.iter()
		.map(|change| (change[0].as_str().expect("a key").to_string(), change[1].clone()))
		.collect()
}

/// A People chain where wallet [`ENTROPY`] is a lite person in ring 0, every
/// slot of the current period starts free, and each submitted registration
/// takes the next slot for the product's allowance account. Its Bulletin
/// side authorizes the product's Bulletin account once a long-term storage
/// claim has landed.
///
/// The generic reads an extrinsic build needs go to a scripted [`Node`]
/// serving the People metadata.
struct PeopleChain {
	node: Node,
	/// The wallet's lite-person ring member key.
	member: [u8; 32],
	/// The view answering how many long-term storage claims a period allows.
	long_term_storage_claims_view: [u8; 32],
	/// The product's slot entries, by `seq`.
	slots: Vec<(String, Value)>,
	/// How many of `slots` the chain holds, each taken by one submission.
	registered: usize,
	/// Entries of another account for every slot, held wherever the product
	/// holds none. Empty on a chain whose slots start free.
	held_by_another: Vec<(String, Value)>,
	/// The chain's `Timestamp.Now`, in milliseconds.
	now_millis: u64,
	/// Long-term storage claims that landed for a product's Bulletin account.
	bulletin_claims: usize,
	/// Whether the Bulletin side answers authorization reads with an error,
	/// as a node that fell behind does.
	bulletin_unreadable: bool,
	/// Every submitted extrinsic, hex encoded, in order.
	submitted: Vec<String>,
}

impl PeopleChain {
	fn new() -> Self {
		let mut node = Node::new(4, 6);
		node.metadata = PEOPLE_METADATA;
		Self {
			node,
			member: proof::member_key_now(lite_entropy()),
			long_term_storage_claims_view: long_term_storage_claims_view_id(),
			slots: slot_entries(allowance_target()),
			registered: 0,
			held_by_another: Vec::new(),
			now_millis: CHAIN_NOW_MILLIS,
			bulletin_claims: 0,
			bulletin_unreadable: false,
			submitted: Vec::new(),
		}
	}

	/// A chain whose every slot of the current period is held by `account`,
	/// each set long enough ago to be past the replacement cooldown.
	fn full_of(account: [u8; 32]) -> Self {
		Self { held_by_another: slot_entries(account), ..Self::new() }
	}

	/// The frames answering one request frame.
	fn respond(&mut self, request: &str) -> Vec<String> {
		let parsed: Value = serde_json::from_str(request).expect("request is JSON");
		let id = parsed["id"].clone();
		let params = &parsed["params"];
		let response =
			|result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
		match parsed["method"].as_str().expect("request names a method") {
			"state_getRuntimeVersion" => {
				vec![response(json!({"specVersion": 1_000_000, "transactionVersion": 1}))]
			},
			// The configured People genesis, which the node's own chain does
			// not start from.
			"chain_getBlockHash" if params[0] == json!(0) => {
				vec![response(hex_value(vec![0; 32]))]
			},
			"state_call" if params[0] == "RuntimeViewFunction_execute_view_function" => {
				let call = hex::decode(params[1].as_str().expect("a call").trim_start_matches("0x"))
					.expect("a hex call");
				let output = if call.starts_with(&self.long_term_storage_claims_view) {
					u8::try_from(SLOTS_PER_PERIOD).expect("a small budget").encode()
				} else {
					SLOTS_PER_PERIOD.encode()
				};
				vec![response(hex_value(Ok::<Vec<u8>, ()>(output).encode()))]
			},
			"state_getStorage" => {
				let key = params[0].as_str().expect("a storage key");
				if self.bulletin_unreadable &&
					key.trim_start_matches("0x").starts_with(bulletin_authorization_prefix())
				{
					return vec![
						json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": "node is syncing"}})
							.to_string(),
					];
				}
				vec![response(self.storage(key))]
			},
			"state_queryStorageAt" => {
				let changes: Vec<Value> = params[0]
					.as_array()
					.expect("keys")
					.iter()
					.map(|key| json!([key, self.storage(key.as_str().expect("a storage key"))]))
					.collect();
				vec![response(json!([{"block": INCLUSION_BLOCK, "changes": changes}]))]
			},
			"author_submitAndWatchExtrinsic" => {
				let extrinsic = params[0].as_str().expect("an extrinsic").to_string();
				if extrinsic.contains(&hex::encode(allowance_target())) {
					self.registered += 1;
				} else if claims_bulletin(&extrinsic) {
					self.bulletin_claims += 1;
				}
				self.submitted.push(extrinsic);
				let subscription = format!("submit-{}", self.submitted.len());
				vec![
					response(json!(subscription)),
					json!({
						"jsonrpc": "2.0",
						"method": "author_extrinsicUpdate",
						"params": {"subscription": subscription, "result": {"inBlock": INCLUSION_BLOCK}}
					})
					.to_string(),
				]
			},
			"author_unwatchExtrinsic" => vec![response(json!(true))],
			_ => self.node.respond(request),
		}
	}

	/// The value under `key`, whatever block it is read at.
	fn storage(&self, key: &str) -> Value {
		if let Some((_, value)) =
			self.slots.iter().take(self.registered).find(|(slot_key, _)| slot_key == key)
		{
			return value.clone();
		}
		if let Some((_, value)) = self.held_by_another.iter().find(|(slot_key, _)| slot_key == key)
		{
			return value.clone();
		}
		let bytes = hex::decode(key.trim_start_matches("0x")).expect("a hex key");
		let prefix = |pallet: &[u8], entry: &[u8]| {
			[twox_128(pallet).as_slice(), twox_128(entry).as_slice()].concat()
		};
		if bytes.starts_with(&prefix(b"Timestamp", b"Now")) {
			return hex_value(self.now_millis.encode());
		}
		if bytes.starts_with(&prefix(b"NetworkSuffix", b"NetworkSuffix")) {
			return hex_value(TEST_NETWORK_SUFFIX.as_bytes().to_vec().encode());
		}
		if bytes.starts_with(&prefix(b"Members", b"Collections")) {
			return json!(LIVE_LITE_COLLECTION);
		}
		// Ring 0's first page holds the lite member; later pages, the ring
		// index, the status and the root are absent, so the ring is that one
		// member at revision 0.
		if bytes.starts_with(&prefix(b"Members", b"RingKeys")) &&
			bytes.ends_with(&0u32.to_le_bytes())
		{
			return hex_value(vec![self.member].encode());
		}
		if self.bulletin_claims > 0 &&
			bytes.starts_with(&prefix(b"TransactionStorage", b"Authorizations"))
		{
			return hex_value(
				BulletinAuthorization {
					transactions: 0,
					transactions_allowance: 1,
					bytes: 0,
					bytes_permanent: 0,
					bytes_allowance: 1024,
					expiration: u32::MAX,
				}
				.encode(),
			);
		}
		Value::Null
	}

	fn responder(chain: &Arc<Mutex<Self>>) -> RpcResponder {
		let chain = chain.clone();
		Arc::new(move |request| chain.lock().expect("chain mutex poisoned").respond(request))
	}
}

/// Whether `extrinsic` registers slot `seq` of the current period for the
/// product's allowance account.
fn registers_slot(extrinsic: &str, seq: u32) -> bool {
	let call_args =
		[period().to_le_bytes().as_slice(), seq.to_le_bytes().as_slice(), &allowance_target()]
			.concat();
	extrinsic.contains(&hex::encode(call_args))
}

fn submitted(chain: &Arc<Mutex<PeopleChain>>) -> Vec<String> {
	chain.lock().expect("chain mutex poisoned").submitted.clone()
}

/// A signing host on `chain` whose person approves every allocation, with
/// the answer to the first submission held until `submit_gate` fires, and
/// its core storage in `storage`.
fn host_with(
	chain: &Arc<Mutex<PeopleChain>>,
	submit_gate: oneshot::Receiver<()>,
	storage: Arc<dyn CoreStorage>,
) -> (Arc<StubPlatform>, Arc<RuntimeServices>, Arc<SigningHost>) {
	host_of(platform_on(chain, submit_gate, storage))
}

/// The platform of a host on `chain`: its person approves every allocation,
/// and the answer to the first submission is held until `submit_gate` fires.
fn platform_on(
	chain: &Arc<Mutex<PeopleChain>>,
	submit_gate: oneshot::Receiver<()>,
	storage: Arc<dyn CoreStorage>,
) -> StubPlatform {
	StubPlatform {
		resource_allocation_confirmed: true,
		rpc_responder: Some(PeopleChain::responder(chain)),
		rpc_method_gates: Arc::new(Mutex::new(vec![("author_submitAndWatchExtrinsic", submit_gate)])),
		core_storage_override: Some(storage),
		// Registration is an authorized extrinsic, which only V5 can carry.
		transaction_extension_versions: crate::platform::ExtensionVersionMap {
			chains: vec![crate::platform::ChainExtensionVersion {
				genesis_hash: [0; 32],
				extension_version: 0,
			}],
		},
		..StubPlatform::default()
	}
}

/// A signing host over `platform` with wallet [`ENTROPY`] active.
fn host_of(platform: StubPlatform) -> (Arc<StubPlatform>, Arc<RuntimeServices>, Arc<SigningHost>) {
	let platform = Arc::new(platform);
	let (services, signing_host) = signing_runtime_with_platform(platform.clone());
	futures::executor::block_on(signing_host.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	(platform, services, signing_host)
}

fn host_on(
	chain: &Arc<Mutex<PeopleChain>>,
	submit_gate: oneshot::Receiver<()>,
) -> (Arc<StubPlatform>, Arc<RuntimeServices>, Arc<SigningHost>) {
	host_with(chain, submit_gate, Arc::new(MemoryCoreStorage::default()))
}

/// A gate that holds nothing back.
fn open_gate() -> oneshot::Receiver<()> {
	let (release, gate) = oneshot::channel();
	release.send(()).expect("the gate is held");
	gate
}

fn allocation_request(resource: v01::AllocatableResource) -> HostRequestResourceAllocationRequest {
	allocation_request_for(vec![resource])
}

fn allocation_request_for(
	resources: Vec<v01::AllocatableResource>,
) -> HostRequestResourceAllocationRequest {
	HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest { resources })
}

/// Wait until `condition` holds.
async fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
	let started = std::time::Instant::now();
	while !condition() {
		assert!(started.elapsed() < SUBMIT_WAIT, "{what} never happened");
		futures_timer::Delay::new(std::time::Duration::from_millis(10)).await;
	}
}

/// Wait until the chain has `count` submissions, then run `then`.
async fn once_submitted(chain: &Arc<Mutex<PeopleChain>>, count: usize, then: impl FnOnce()) {
	wait_until("the registration was submitted", || submitted(chain).len() >= count).await;
	then();
}

/// Wait until the host has sent a `method` request, then run `then`.
async fn once_requested(platform: &StubPlatform, method: &str, then: impl FnOnce()) {
	once_sent(platform, &format!("\"method\":\"{method}\""), then).await;
}

/// Wait until the host has sent a request frame containing `fragment`, then
/// run `then`.
async fn once_sent(platform: &StubPlatform, fragment: &str, then: impl FnOnce()) {
	wait_until(&format!("a request containing {fragment} was sent"), || {
		platform
			.sent_rpc
			.lock()
			.expect("rpc list mutex poisoned")
			.iter()
			.any(|request| request.contains(fragment))
	})
	.await;
	then();
}

/// How many allocations the person has been asked to approve.
fn approvals(platform: &StubPlatform) -> usize {
	platform.resource_allocation_reviews.lock().expect("review list mutex poisoned").len()
}

/// How many slot table scans the host has sent.
fn scans(platform: &StubPlatform) -> usize {
	platform
		.sent_rpc
		.lock()
		.expect("rpc list mutex poisoned")
		.iter()
		.filter(|request| request.contains("\"method\":\"state_queryStorageAt\""))
		.count()
}

/// What the host kept after a request, read without allocating anything.
#[derive(Debug, PartialEq, Eq)]
struct HostRecords {
	/// Products the renewal ledger promises to keep allowed.
	renewal_targets: Vec<StatementRenewalTarget>,
	/// Whether a statement-store allowance key is kept for the product.
	allowance_kept: bool,
	/// Grants registered for a withdrawn request and owed to a product.
	undelivered: Vec<UndeliveredGrant>,
}

fn host_records(signing_host: &SigningHost) -> HostRecords {
	let session = signing_host.wallet.session_state().current().expect("a session is active");
	let revision = signing_host.accounts().grants().lifecycle().revision();
	futures::executor::block_on(async {
		let renewal_targets = signing_host
			.wallet
			.statement_renewal_targets()
			.await
			.expect("the ledger is readable")
			.into_iter()
			.map(|tracked| tracked.target)
			.collect();
		let allowance_kept = signing_host
			.accounts()
			.grants()
			.cached_allowance(
				&session,
				revision,
				&ProductId::for_test(PRODUCT_ID),
				AllowanceResource::StatementStore,
			)
			.await
			.expect("the grant store is readable")
			.is_some();
		let undelivered = signing_host.wallet.undelivered_grants().await;
		HostRecords { renewal_targets, allowance_kept, undelivered }
	})
}

/// The host's records once the registration that outlived its request has
/// finished and recorded what it owes the product.
fn settled_records(signing_host: &SigningHost) -> HostRecords {
	let started = std::time::Instant::now();
	loop {
		let records = host_records(signing_host);
		if !records.undelivered.is_empty() {
			return records;
		}
		assert!(started.elapsed() < SUBMIT_WAIT, "the registration never recorded its grant");
		std::thread::sleep(std::time::Duration::from_millis(10));
	}
}

fn renewal_target() -> StatementRenewalTarget {
	StatementRenewalTarget::ProductStatementAllowance { product_id: ProductId::for_test(PRODUCT_ID) }
}

/// The grant `signing_host`'s wallet owes the product for `kind`.
fn owed(signing_host: &SigningHost, kind: UndeliveredGrantKind) -> UndeliveredGrant {
	UndeliveredGrant::new(
		&signing_host.wallet.current_session().expect("a session is active"),
		ProductId::for_test(PRODUCT_ID),
		kind,
	)
}

fn cancelled(request_id: &str) -> CallError<HostRequestResourceAllocationError> {
	CallError::Domain(HostRequestResourceAllocationError::V1(
		v01::ResourceAllocationError::Unknown {
			reason: format!("Account authority request cancelled for {request_id}"),
		},
	))
}

/// Approve the allocation of `resource`, let its registration reach the
/// chain, withdraw the call while the chain's answer is in flight, and
/// release that answer either within the withdrawn call's unwind grace or
/// after it. Returns once the registration has finished and the host has
/// recorded the product's undelivered grant.
fn withdrawn_registration(
	chain: &Arc<Mutex<PeopleChain>>,
	storage: Arc<dyn CoreStorage>,
	resource: v01::AllocatableResource,
	release_within_grace: bool,
) -> (Arc<SigningHost>, ProductRuntimeHost<WalletAccountHolder>, HostRecords) {
	let (release, submit_gate) = oneshot::channel();
	let (_platform, services, signing_host) = host_with(chain, submit_gate, storage);
	let runtime = product_runtime(services, signing_host.clone());
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("alloc-1".to_string(), cancel.clone());

	let mut release = Some(release);
	let outcome = futures::executor::block_on(async {
		let request =
			ResourceAllocation::request(&runtime, &cx, allocation_request(resource)).fuse();
		let withdraw = once_submitted(chain, 1, || {
			cancel.cancel();
			if release_within_grace {
				release.take().expect("released once").send(()).expect("the chain is answering");
			}
		})
		.fuse();
		futures::pin_mut!(request, withdraw);
		futures::select! {
			outcome = request => panic!("the request settled before the registration was submitted: {outcome:?}"),
			() = withdraw => {},
		}
		request.await
	});
	if let Some(release) = release {
		release.send(()).expect("the chain is answering");
	}

	assert_eq!(outcome, Err(cancelled("alloc-1")));
	assert_eq!(submitted(chain).len(), 1, "exactly one registration reached the chain");
	let records = settled_records(&signing_host);
	(signing_host, runtime, records)
}

fn withdrawn_statement_registration(
	chain: &Arc<Mutex<PeopleChain>>,
	release_within_grace: bool,
) -> (Arc<SigningHost>, ProductRuntimeHost<WalletAccountHolder>, HostRecords) {
	let (signing_host, runtime, records) = withdrawn_registration(
		chain,
		Arc::new(MemoryCoreStorage::default()),
		v01::AllocatableResource::StatementStoreAllowance,
		release_within_grace,
	);
	assert!(registers_slot(&submitted(chain)[0], 0), "the registration names slot 0");
	(signing_host, runtime, records)
}

/// A request from the product that is not withdrawn, answered.
fn answered_request(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
	resource: v01::AllocatableResource,
) -> Vec<v01::AllocationOutcome> {
	answered_request_for(runtime, vec![resource])
}

fn answered_request_for(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
	resources: Vec<v01::AllocatableResource>,
) -> Vec<v01::AllocationOutcome> {
	outcomes_of(
		futures::executor::block_on(ResourceAllocation::request(
			runtime,
			&CallContext::default(),
			allocation_request_for(resources),
		))
		.expect("the request is answered"),
	)
}

fn outcomes_of(response: HostRequestResourceAllocationResponse) -> Vec<v01::AllocationOutcome> {
	let HostRequestResourceAllocationResponse::V1(response) = response;
	response.outcomes
}

/// A `Cancel` that lands after approval, while the registration's inclusion
/// is still being awaited, and whose chain answer arrives after the unwind
/// grace: the registration finishes anyway, the host records the renewal and
/// owes the product its slot, and the product hears `Cancelled`.
#[test]
fn a_withdrawal_during_registration_finishes_it_and_records_the_grant_as_owed() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));

	let (signing_host, _runtime, records) = withdrawn_statement_registration(&chain, false);

	assert_eq!(
		records,
		HostRecords {
			renewal_targets: vec![renewal_target()],
			allowance_kept: false,
			undelivered: vec![owed(&signing_host, UndeliveredGrantKind::StatementStore)],
		},
	);
}

/// The same withdrawal with the chain answering inside the unwind grace: the
/// registration completes, the host records the renewal, keeps the key and
/// owes the product its slot, and the product still hears `Cancelled`.
#[test]
fn a_withdrawal_answered_within_the_unwind_grace_keeps_the_slot_and_records_the_grant_as_owed() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));

	let (signing_host, _runtime, records) = withdrawn_statement_registration(&chain, true);

	assert_eq!(
		records,
		HostRecords {
			renewal_targets: vec![renewal_target()],
			allowance_kept: true,
			undelivered: vec![owed(&signing_host, UndeliveredGrantKind::StatementStore)],
		},
	);
}

/// After the withdrawn registration the product asks again. The request
/// reuses the slot the product is owed instead of spending a second one,
/// and the debt is settled.
#[test]
fn a_repeat_request_after_a_withdrawn_registration_reuses_the_slot() {
	for release_within_grace in [false, true] {
		let chain = Arc::new(Mutex::new(PeopleChain::new()));
		let (signing_host, runtime, _records) =
			withdrawn_statement_registration(&chain, release_within_grace);

		let outcomes =
			answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

		assert_eq!(
			(outcomes, submitted(&chain).len(), host_records(&signing_host)),
			(
				vec![v01::AllocationOutcome::Allocated],
				1,
				HostRecords {
					renewal_targets: vec![renewal_target()],
					allowance_kept: true,
					undelivered: Vec::new(),
				},
			),
			"released within the grace: {release_within_grace}"
		);
	}
}

/// A product that received its allocation and asks again is owed nothing,
/// so the repeat registers one more slot.
#[test]
fn a_repeat_request_after_a_delivered_allocation_spends_a_second_slot() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (_platform, services, signing_host) = host_on(&chain, open_gate());
	let runtime = product_runtime(services, signing_host.clone());

	let first = answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);
	let second = answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

	let submitted = submitted(&chain);
	assert_eq!(
		(first, second, submitted.len(), host_records(&signing_host).undelivered),
		(
			vec![v01::AllocationOutcome::Allocated],
			vec![v01::AllocationOutcome::Allocated],
			2,
			Vec::new()
		),
	);
	assert!(registers_slot(&submitted[0], 0) && registers_slot(&submitted[1], 1), "{submitted:?}");
}

/// Allocate `resource` straight from the wallet, with the answer to `gated`
/// held while the call is withdrawn, so the withdrawal is seen before the
/// step submits. The outcome is the stream's, delivered once the allocation
/// has ended, with an allocated grant mapped to `Ok(())`.
fn withdrawn_before_submit(
	resource: v01::AllocatableResource,
	gated: &'static str,
) -> (Arc<Mutex<PeopleChain>>, Arc<SigningHost>, Result<(), AuthorityError>) {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (platform, _services, signing_host) = host_on(&chain, open_gate());
	let (release, gate) = oneshot::channel();
	platform.rpc_method_gates.lock().expect("gate mutex poisoned").push((gated, gate));
	let connection = connection(&signing_host, PRODUCT_ID);
	let session = signing_host.wallet.current_session().expect("a session is active");
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("alloc-1".to_string(), cancel.clone());

	let outcome = futures::executor::block_on(async {
		let allocation = async {
			let mut grants = signing_host
				.wallet
				.allocate_grants(
					AccountInvocation {
						call: &cx,
						session: &session,
						caller: AccountCaller::Local { product: &connection.product },
					},
					truapi::latest::HostRequestResourceAllocationRequest {
						resources: vec![resource],
					},
					OnExistingAllowancePolicy::Increase,
				)
				.await
				.expect("the allocation starts");
			grants.next().await.expect("one resource is answered").map(|outcome| {
				assert!(matches!(outcome, AccountGrantOutcome::Allocated(_)), "not allocated");
			})
		};
		let withdraw = once_requested(&platform, gated, || {
			cancel.cancel();
			release.send(()).expect("the chain is answering");
		});
		futures::join!(allocation, withdraw).0
	});
	(chain, signing_host, outcome)
}

/// A `Cancel` that lands while the slot table is being scanned: nothing is
/// submitted, recorded or owed.
#[test]
fn a_withdrawal_before_the_registration_submits_spends_nothing() {
	let (chain, signing_host, outcome) = withdrawn_before_submit(
		v01::AllocatableResource::StatementStoreAllowance,
		"state_queryStorageAt",
	);

	assert!(matches!(outcome, Err(AuthorityError::Cancelled(_))), "{outcome:?}");
	assert_eq!(
		(submitted(&chain), host_records(&signing_host)),
		(
			Vec::new(),
			HostRecords { renewal_targets: Vec::new(), allowance_kept: false, undelivered: Vec::new() }
		),
	);
}

/// A `Cancel` that lands while the Bulletin allowance is being read: no
/// long-term storage claim is submitted, and nothing is owed.
#[test]
fn a_withdrawal_before_the_bulletin_claim_submits_spends_nothing() {
	let (chain, signing_host, outcome) =
		withdrawn_before_submit(v01::AllocatableResource::BulletinAllowance, "state_getStorage");

	assert!(matches!(outcome, Err(AuthorityError::Cancelled(_))), "{outcome:?}");
	assert_eq!(
		(submitted(&chain), host_records(&signing_host).undelivered),
		(Vec::new(), Vec::new())
	);
}

/// A `Cancel` that lands while the Bulletin long-term storage claim is in
/// flight: the claim finishes, the product is owed its allowance, and the
/// repeat request answers with the existing one and no second claim.
#[test]
fn a_repeat_request_after_a_withdrawn_bulletin_claim_reuses_the_allowance() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (signing_host, runtime, records) = withdrawn_registration(
		&chain,
		Arc::new(MemoryCoreStorage::default()),
		v01::AllocatableResource::BulletinAllowance,
		false,
	);
	assert_eq!(records.undelivered, vec![owed(&signing_host, UndeliveredGrantKind::Bulletin)]);

	let outcomes = answered_request(&runtime, v01::AllocatableResource::BulletinAllowance);

	assert_eq!(
		(outcomes, submitted(&chain).len(), host_records(&signing_host).undelivered),
		(vec![v01::AllocationOutcome::Allocated], 1, Vec::new()),
	);
}

/// The debt outlives the signing host: a host started over the same storage
/// after the withdrawal reuses the slot the product is owed.
#[test]
fn an_owed_grant_survives_a_new_signing_host_over_the_same_storage() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let storage: Arc<dyn CoreStorage> = Arc::new(MemoryCoreStorage::default());
	let (first_host, first_runtime, _records) = withdrawn_registration(
		&chain,
		storage.clone(),
		v01::AllocatableResource::StatementStoreAllowance,
		false,
	);
	drop((first_host, first_runtime));
	let (_platform, services, signing_host) = host_with(&chain, open_gate(), storage);
	let runtime = product_runtime(services, signing_host.clone());

	let outcomes = answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

	assert_eq!(
		(outcomes, submitted(&chain).len(), host_records(&signing_host).undelivered),
		(vec![v01::AllocationOutcome::Allocated], 1, Vec::new()),
	);
}

fn sso_allocation_request(message_id: &str) -> RemoteMessage {
	RemoteMessage::request(
		message_id.to_string(),
		sso_messages::ResourceAllocationRequest {
			calling_product_id: ProductId::for_test(PRODUCT_ID),
			resources: vec![truapi::latest::AllocatableResource::StatementStoreAllowance],
			on_existing: OnExistingAllowancePolicy::Increase,
		},
	)
}

fn withdrawal(message_id: &str, target: &str) -> RemoteMessage {
	RemoteMessage {
		message_id: message_id.to_string(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Cancel(Withdrawal {
			message_id: target.to_string(),
		})),
	}
}

/// The paired path on the phone: the pairing host's `Cancel` arrives while
/// the registration's inclusion is awaited. The registration runs to the
/// end, the phone records the renewal and owes the product its slot, and the
/// completed allocation is swallowed as withdrawn. The pairing host's next
/// request for the product is answered with the key, with no second
/// registration.
#[test]
fn a_phone_withdrawn_during_registration_answers_the_next_request_from_the_owed_slot() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (release, submit_gate) = oneshot::channel();
	let (_platform, _services, signing_host) = host_on(&chain, submit_gate);
	let service = sso_service(&signing_host);

	let mut release = Some(release);
	let (allocation, withdrawal_dispatch) = futures::executor::block_on(async {
		let allocation = service.answer(sso_allocation_request("alloc-1"));
		let mut withdrawal_dispatch = None;
		let withdraw = once_submitted(&chain, 1, || {
			withdrawal_dispatch = Some(
				service
					.answer(withdrawal("cancel-1", "alloc-1"))
					.now_or_never()
					.expect("a withdrawal is answered at once"),
			);
			release.take().expect("released once").send(()).expect("the chain is answering");
		});
		(futures::join!(allocation, withdraw).0, withdrawal_dispatch)
	});
	let records = settled_records(&signing_host);
	assert_eq!(
		(
			withdrawal_dispatch,
			allocation,
			registers_slot(&submitted(&chain)[0], 0),
			records.renewal_targets,
			records.undelivered,
		),
		(
			Some(Ok(Dispatch::Withdraw("alloc-1".to_string()))),
			Ok(Dispatch::Withdrawn),
			true,
			vec![renewal_target()],
			vec![owed(&signing_host, UndeliveredGrantKind::StatementStore)],
		),
	);

	let Ok(Dispatch::Response(answer)) =
		futures::executor::block_on(service.answer(sso_allocation_request("alloc-2")))
	else {
		panic!("expected an allocation response")
	};
	let RemoteMessageData::V1(v1::RemoteMessage::ResourceAllocationResponse(response)) =
		answer.message.data
	else {
		panic!("expected a resource allocation response")
	};

	assert_eq!(
		(response.payload, submitted(&chain).len(), host_records(&signing_host).undelivered),
		(
			Ok(vec![SsoAllocationOutcome::Allocated(
				SsoAllocatedResource::StatementStoreAllowance {
					slot_account_key: allowance_keypair().secret.to_bytes().to_vec(),
				}
			)]),
			1,
			Vec::new(),
		),
	);
}

/// The product asks again while its withdrawn request's registration is
/// still awaiting inclusion. The second request waits for that registration
/// to be recorded, is served from the slot it left owed, and settles the
/// debt: one extrinsic in all.
#[test]
fn a_request_arriving_during_a_withdrawn_registration_is_served_from_its_slot() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (release, submit_gate) = oneshot::channel();
	let (platform, services, signing_host) = host_on(&chain, submit_gate);
	let runtime = product_runtime(services, signing_host.clone());
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("alloc-1".to_string(), cancel.clone());

	let (first, second) = futures::executor::block_on(async {
		let first = ResourceAllocation::request(
			&runtime,
			&cx,
			allocation_request(v01::AllocatableResource::StatementStoreAllowance),
		);
		let second = async {
			once_submitted(&chain, 1, || cancel.cancel()).await;
			let waiting = CallContext::default();
			let second = ResourceAllocation::request(
				&runtime,
				&waiting,
				allocation_request(v01::AllocatableResource::StatementStoreAllowance),
			)
			.fuse();
			let release = async {
				wait_until("the second request was approved", || approvals(&platform) == 2).await;
				release.send(()).expect("the chain is answering");
			}
			.fuse();
			futures::pin_mut!(second, release);
			futures::select! {
				outcome = second => panic!("the second request settled while the first registration was in flight: {outcome:?}"),
				() = release => {},
			}
			second.await
		};
		futures::join!(first, second)
	});

	assert_eq!(first, Err(cancelled("alloc-1")));
	assert_eq!(
		(
			outcomes_of(second.expect("the second request is answered")),
			submitted(&chain).len(),
			host_records(&signing_host),
		),
		(
			vec![v01::AllocationOutcome::Allocated],
			1,
			HostRecords {
				renewal_targets: vec![renewal_target()],
				allowance_kept: true,
				undelivered: Vec::new(),
			},
		),
	);
}

/// A request for a statement slot and a Bulletin allowance whose statement
/// registration lands and reaches the request while it is still waiting,
/// and whose `Cancel` then arrives while the Bulletin step is before its
/// submit. The request ends `Cancelled`, so the product never hears about
/// the slot: the slot stays owed, and the repeat request is served from it
/// while claiming the Bulletin allowance for the first time.
#[test]
fn a_withdrawal_before_the_bulletin_submit_leaves_the_delivered_statement_slot_owed() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (release_statement, submit_gate) = oneshot::channel();
	let (platform, services, signing_host) = host_on(&chain, submit_gate);
	let (release_bulletin, bulletin_gate) = oneshot::channel();
	platform
		.rpc_method_gates
		.lock()
		.expect("gate mutex poisoned")
		.push((bulletin_authorization_prefix(), bulletin_gate));
	let runtime = product_runtime(services, signing_host.clone());
	let cancel = truapi::CancellationToken::default();
	let cx = CallContext::with_parts("alloc-1".to_string(), cancel.clone());
	let resources = vec![
		v01::AllocatableResource::StatementStoreAllowance,
		v01::AllocatableResource::BulletinAllowance,
	];

	let outcome = futures::executor::block_on(async {
		let request =
			ResourceAllocation::request(&runtime, &cx, allocation_request_for(resources.clone()));
		let withdraw = async {
			once_submitted(&chain, 1, || {
				release_statement.send(()).expect("the chain is answering");
			})
			.await;
			once_sent(&platform, bulletin_authorization_prefix(), || {
				cancel.cancel();
				release_bulletin.send(()).expect("the chain is answering");
			})
			.await;
		};
		futures::join!(request, withdraw).0
	});

	assert_eq!(outcome, Err(cancelled("alloc-1")));
	assert_eq!(
		(submitted(&chain).len(), host_records(&signing_host).undelivered),
		(1, vec![owed(&signing_host, UndeliveredGrantKind::StatementStore)]),
	);

	let outcomes = answered_request_for(&runtime, resources);

	let state = chain.lock().expect("chain mutex poisoned");
	assert_eq!(
		(outcomes, state.registered, state.bulletin_claims, host_records(&signing_host).undelivered),
		(
			vec![v01::AllocationOutcome::Allocated, v01::AllocationOutcome::Allocated],
			1,
			1,
			Vec::new(),
		),
	);
}

/// The person signs out while the registration's inclusion is awaited. The
/// slot is spent, the request cannot be answered under the ended session,
/// and the slot is owed to the product under the wallet that spent it.
#[test]
fn a_session_ending_during_registration_leaves_the_slot_owed() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (release, submit_gate) = oneshot::channel();
	let (_platform, services, signing_host) = host_on(&chain, submit_gate);
	let runtime = product_runtime(services, signing_host.clone());
	let session = signing_host.wallet.current_session().expect("a session is active");

	let waiting = CallContext::default();
	let outcome = futures::executor::block_on(async {
		let request = ResourceAllocation::request(
			&runtime,
			&waiting,
			allocation_request(v01::AllocatableResource::StatementStoreAllowance),
		);
		let end = async {
			once_submitted(&chain, 1, || ()).await;
			signing_host.disconnect().await;
			release.send(()).expect("the chain is answering");
		};
		futures::join!(request, end).0
	});

	assert_eq!(
		(outcome, submitted(&chain).len(), host_records_of_ended(&signing_host)),
		(
			Ok(HostRequestResourceAllocationResponse::V1(v01::HostRequestResourceAllocationResponse {
				outcomes: vec![v01::AllocationOutcome::NotAvailable],
			})),
			1,
			vec![UndeliveredGrant::new(
				&session,
				ProductId::for_test(PRODUCT_ID),
				UndeliveredGrantKind::StatementStore,
			)],
		),
	);
}

/// The grants owed once the session has ended, read from storage alone.
fn host_records_of_ended(signing_host: &SigningHost) -> Vec<UndeliveredGrant> {
	futures::executor::block_on(signing_host.wallet.undelivered_grants())
}

/// The Bulletin node stops answering once the long-term storage claim has
/// landed, so the authorization is never seen. The claim is spent, the
/// request hears `NotAvailable`, and the allowance is owed to the product.
#[test]
fn a_bulletin_authorization_unreadable_after_the_claim_leaves_the_allowance_owed() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (release, submit_gate) = oneshot::channel();
	let (_platform, services, signing_host) = host_on(&chain, submit_gate);
	let runtime = product_runtime(services, signing_host.clone());

	let waiting = CallContext::default();
	let outcome = futures::executor::block_on(async {
		let request = ResourceAllocation::request(
			&runtime,
			&waiting,
			allocation_request(v01::AllocatableResource::BulletinAllowance),
		);
		let lag = once_submitted(&chain, 1, || {
			chain.lock().expect("chain mutex poisoned").bulletin_unreadable = true;
			release.send(()).expect("the chain is answering");
		});
		futures::join!(request, lag).0
	});

	assert_eq!(
		(outcome, submitted(&chain).len(), host_records(&signing_host).undelivered),
		(
			Ok(HostRequestResourceAllocationResponse::V1(v01::HostRequestResourceAllocationResponse {
				outcomes: vec![v01::AllocationOutcome::NotAvailable],
			})),
			1,
			vec![owed(&signing_host, UndeliveredGrantKind::Bulletin)],
		),
	);
}

/// A withdrawn registration left the slot owed. The host's own key path,
/// which asks only for what exists and answers no product, then serves a
/// proof from that slot: the debt stays, so the product's own request is
/// served from the slot and settles it, with no second extrinsic.
#[test]
fn an_internal_key_path_served_from_an_owed_slot_leaves_it_owed() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (signing_host, runtime, _records) = withdrawn_statement_registration(&chain, false);
	let session = signing_host.wallet.current_session().expect("a session is active");

	let key = futures::executor::block_on(signing_host.accounts().statement_store_allowance_key(
		&CallContext::default(),
		&session,
		&ProductContext::new(ProductId::for_test(PRODUCT_ID)),
	))
	.expect("the key is served from the owed slot");

	assert_eq!(
		(
			key.as_secret_bytes().to_vec(),
			submitted(&chain).len(),
			host_records(&signing_host).undelivered,
		),
		(
			allowance_keypair().secret.to_bytes().to_vec(),
			1,
			vec![owed(&signing_host, UndeliveredGrantKind::StatementStore)],
		),
	);

	let outcomes = answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

	assert_eq!(
		(outcomes, submitted(&chain).len(), host_records(&signing_host).undelivered),
		(vec![v01::AllocationOutcome::Allocated], 1, Vec::new()),
	);
}

/// Two requests queue behind a gated registration and the second is
/// withdrawn while it waits: once its turn comes it answers `Cancelled` at
/// once, with no slot scan and no submission of its own.
#[test]
fn a_request_withdrawn_while_queued_scans_and_submits_nothing() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (release, submit_gate) = oneshot::channel();
	let (platform, services, signing_host) = host_on(&chain, submit_gate);
	let runtime = product_runtime(services, signing_host.clone());
	let waiting = CallContext::default();
	let cancel = truapi::CancellationToken::default();
	let queued = CallContext::with_parts("alloc-2".to_string(), cancel.clone());
	let scans_at_withdrawal = std::cell::Cell::new(0);

	let (first, second) = futures::executor::block_on(async {
		let first = ResourceAllocation::request(
			&runtime,
			&waiting,
			allocation_request(v01::AllocatableResource::StatementStoreAllowance),
		);
		let second = async {
			once_submitted(&chain, 1, || ()).await;
			let second = ResourceAllocation::request(
				&runtime,
				&queued,
				allocation_request(v01::AllocatableResource::StatementStoreAllowance),
			)
			.fuse();
			let withdraw = async {
				wait_until("the second request was approved", || approvals(&platform) == 2).await;
				scans_at_withdrawal.set(scans(&platform));
				cancel.cancel();
				release.send(()).expect("the chain is answering");
			}
			.fuse();
			futures::pin_mut!(second, withdraw);
			futures::select! {
				outcome = second => panic!("the second request settled while the first registration was in flight: {outcome:?}"),
				() = withdraw => {},
			}
			second.await
		};
		futures::join!(first, second)
	});

	assert_eq!(
		(
			outcomes_of(first.expect("the first request is answered")),
			second,
			submitted(&chain).len(),
			scans(&platform),
			host_records(&signing_host).undelivered,
		),
		(
			vec![v01::AllocationOutcome::Allocated],
			Err(cancelled("alloc-2")),
			1,
			scans_at_withdrawal.get(),
			Vec::new(),
		),
	);
}

/// An allocation of another grant does not wait on a registration in
/// flight: a Bulletin request from a second product reads its allowance,
/// the first thing past the lock, while the first product's statement
/// registration is still awaiting the chain.
#[test]
fn an_allocation_of_another_grant_does_not_wait_on_an_in_flight_registration() {
	let chain = Arc::new(Mutex::new(PeopleChain::new()));
	let (release, submit_gate) = oneshot::channel();
	let (platform, services, signing_host) = host_on(&chain, submit_gate);
	let runtime = product_runtime(services.clone(), signing_host.clone());
	let other = product_runtime_for(services, signing_host.clone(), OTHER_PRODUCT_ID);
	let (first_cx, second_cx) = (CallContext::default(), CallContext::default());

	let (first, second) = futures::executor::block_on(async {
		let first = ResourceAllocation::request(
			&runtime,
			&first_cx,
			allocation_request(v01::AllocatableResource::StatementStoreAllowance),
		);
		let second = async {
			once_submitted(&chain, 1, || {}).await;
			let second = ResourceAllocation::request(
				&other,
				&second_cx,
				allocation_request(v01::AllocatableResource::BulletinAllowance),
			);
			let release = once_sent(&platform, bulletin_authorization_prefix(), || {
				release.send(()).expect("the statement registration is still held at its submit");
			});
			futures::join!(second, release).0
		};
		futures::join!(first, second)
	});

	let state = chain.lock().expect("chain mutex poisoned");
	assert_eq!(
		(
			outcomes_of(first.expect("the statement request is answered")),
			outcomes_of(second.expect("the Bulletin request is answered")),
			state.registered,
			state.bulletin_claims,
			host_records(&signing_host).undelivered,
		),
		(
			vec![v01::AllocationOutcome::Allocated],
			vec![v01::AllocationOutcome::Allocated],
			1,
			1,
			Vec::new(),
		),
	);
}

/// An account the wallet keeps no record of.
const STRANGER: [u8; 32] = [7; 32];

/// The other product's statement-store allowance account.
fn other_allowance_target() -> [u8; 32] {
	RootEntropy::new(ENTROPY)
		.derive_sr25519_hard_path(&["allowance", "statement-store", OTHER_PRODUCT_ID])
		.expect("allowance derivation succeeds")
		.public
		.to_bytes()
}

/// A host on `chain` whose person answers a slot replacement with `agrees`.
fn host_answering_replacement(
	chain: &Arc<Mutex<PeopleChain>>,
	agrees: bool,
) -> (Arc<StubPlatform>, Arc<SigningHost>, ProductRuntimeHost<WalletAccountHolder>) {
	let (platform, services, signing_host) = host_of(StubPlatform {
		statement_slot_replacement_confirmed: agrees,
		..platform_on(chain, open_gate(), Arc::new(MemoryCoreStorage::default()))
	});
	let runtime = product_runtime(services, signing_host.clone());
	(platform, signing_host, runtime)
}

/// The slot replacements the person has been asked to agree to.
fn replacement_reviews(platform: &StubPlatform) -> Vec<StatementSlotReplacementReview> {
	platform
		.statement_slot_replacement_reviews
		.lock()
		.expect("review list mutex poisoned")
		.clone()
}

fn replacement_of(current_holder: StatementSlotHolder) -> StatementSlotReplacementReview {
	StatementSlotReplacementReview {
		calling_product_id: ProductId::for_test(PRODUCT_ID),
		current_holder,
	}
}

/// With every slot held and replaceable, the person is asked once, and
/// agreeing registers the product in the slot it replaces.
#[test]
fn a_full_period_replaces_a_slot_once_the_person_agrees() {
	let chain = Arc::new(Mutex::new(PeopleChain::full_of(STRANGER)));
	let (platform, signing_host, runtime) = host_answering_replacement(&chain, true);

	let outcomes = answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

	let submitted = submitted(&chain);
	assert_eq!(
		(outcomes, replacement_reviews(&platform), submitted.len()),
		(
			vec![v01::AllocationOutcome::Allocated],
			vec![replacement_of(StatementSlotHolder::Unknown)],
			1,
		),
	);
	assert!(registers_slot(&submitted[0], 0), "{submitted:?}");
	assert_eq!(host_records(&signing_host).renewal_targets, vec![renewal_target()]);
}

/// Refusing the replacement rejects the allocation and submits nothing.
#[test]
fn a_refused_replacement_rejects_the_allocation_and_keeps_the_slot() {
	let chain = Arc::new(Mutex::new(PeopleChain::full_of(STRANGER)));
	let (platform, signing_host, runtime) = host_answering_replacement(&chain, false);

	let outcomes = answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

	assert_eq!(
		(
			outcomes,
			replacement_reviews(&platform).len(),
			submitted(&chain).len(),
			host_records(&signing_host).renewal_targets,
		),
		(vec![v01::AllocationOutcome::Rejected], 1, 0, Vec::new()),
	);
}

/// Slots the runtime does not yet let anyone replace leave nothing to agree
/// to: the person is not asked and the product hears there is no slot.
#[test]
fn a_full_period_within_the_cooldown_asks_nothing() {
	let chain = Arc::new(Mutex::new(PeopleChain {
		now_millis: 5_000,
		..PeopleChain::full_of(STRANGER)
	}));
	let (platform, _signing_host, runtime) = host_answering_replacement(&chain, true);

	let outcomes = answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

	assert_eq!(
		(outcomes, replacement_reviews(&platform), submitted(&chain).len()),
		(vec![v01::AllocationOutcome::NotAvailable], Vec::new(), 0),
	);
}

/// A slot held by another product the wallet renews is named as that product.
#[test]
fn a_replacement_names_the_product_that_loses_its_slot() {
	let chain = Arc::new(Mutex::new(PeopleChain::full_of(other_allowance_target())));
	let (platform, signing_host, runtime) = host_answering_replacement(&chain, false);
	let session = signing_host.wallet.current_session().expect("a session is active");
	futures::executor::block_on(signing_host.wallet.track_statement_renewal_targets_for(
		&session,
		vec![StatementRenewalTarget::ProductStatementAllowance {
			product_id: ProductId::for_test(OTHER_PRODUCT_ID),
		}],
	))
	.expect("the ledger is writable");

	answered_request(&runtime, v01::AllocatableResource::StatementStoreAllowance);

	assert_eq!(
		replacement_reviews(&platform),
		vec![replacement_of(StatementSlotHolder::Product {
			product_id: ProductId::for_test(OTHER_PRODUCT_ID),
		})],
	);
}
