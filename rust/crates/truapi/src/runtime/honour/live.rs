//! A Honour vote cast on a People node whose ring includes the key behind
//! `TRUAPI_LIVE_HONOUR_ENTROPY` (32 bytes, hex), such as a previewnet-engine
//! fork after `DummyDim.recognize_personhood`. `TRUAPI_LIVE_PEOPLE_WS` and
//! `TRUAPI_LIVE_PEOPLE_GENESIS` pick the node. Run with
//! `cargo test -p truapi --lib honour::live -- --ignored --nocapture`.

use std::{sync::Arc, time::Duration};

use futures::StreamExt;
use subxt::utils::H256;
use truapi::latest::{HonourAction, HonourDirection, HonourSubject, HostHonourStatusSubscribeItem};

use super::{
	BestowCallArgs, HonourAuthExtension, HonourChain, HonourLedger, HonourRecord, PointInfo,
	Subject, UserPoints, VotePlan, point_context, subject_context, with_honour,
};
use crate::{
	ProductId,
	chain::{ExtrinsicService, FixedExtensionVersions, live_chain},
	durable::{DurableRegistry, live_engine},
	runtime::statement_allowance::{
		self as alloc, CollectionCandidate, FixedPersonhoodSigner, PersonhoodSigner,
		collection::PersonhoodCollection, ring, rpc::RpcClient,
	},
	store::open_temporary_core_db,
};

const PEOPLE: PersonhoodCollection = PersonhoodCollection::People;

/// The call's five minutes of validity, and two more for finality.
const FINAL_STATUS_WAIT: Duration = Duration::from_secs(420);

fn env_bytes(name: &str) -> [u8; 32] {
	let value = std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
	hex::decode(value.trim_start_matches("0x")).unwrap().try_into().unwrap()
}

/// The core registers a vote the runtime accepts, the durable engine follows
/// it to `Done`, the user's point then holds it, and another vote on the
/// subject plans `AlreadyVoted`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a People node whose ring includes the test key"]
async fn live_vote_is_followed_to_finality_and_recorded_on_the_users_point() {
	let url = std::env::var("TRUAPI_LIVE_PEOPLE_WS").unwrap();
	let genesis = H256(env_bytes("TRUAPI_LIVE_PEOPLE_GENESIS"));
	let candidates = [CollectionCandidate {
		collection: PEOPLE,
		entropy: env_bytes("TRUAPI_LIVE_HONOUR_ENTROPY"),
	}];
	let people = live_chain(&url, genesis);
	let rpc = people.rpc_client("Honour live test", &genesis.0).await.unwrap();
	let rpc = RpcClient::new(subxt_rpcs::RpcClient::new(rpc));
	let metadata = alloc::fetch_metadata(&rpc).await.unwrap();
	let chain = HonourChain::new(&rpc, &metadata).unwrap();
	let (_dir, db) = open_temporary_core_db();
	let ledger =
		HonourLedger::new(live_engine(&people, db, with_honour(DurableRegistry::new(), genesis)));
	let signer = FixedPersonhoodSigner::new(&candidates).await.unwrap();
	let rings = alloc::find_including_rings(&rpc, &metadata, &signer, &[PEOPLE], u32::MAX)
		.await
		.unwrap();
	let Some(ring) = rings.into_iter().next() else {
		panic!("no People ring includes member 0x{}", hex::encode(signer.member(PEOPLE).unwrap()));
	};

	let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
	let name = format!("honour-live-{}.dot", now.as_secs());
	let subject = Subject::try_new(&HonourSubject::Product(name.clone())).unwrap();
	let subject_id = subject.id();
	let subject_alias = signer.alias(PEOPLE, &subject_context(&subject_id)).unwrap();
	let point_aliases = (0..=u8::MAX)
		.map(|point| signer.alias(PEOPLE, &point_context(point)).unwrap())
		.collect::<Vec<_>>();
	let read_points = || async {
		let stored = chain.points(&point_aliases).await.unwrap();
		point_aliases.iter().copied().zip(stored).collect::<Vec<_>>()
	};
	let plan = |points: &[([u8; 32], Option<PointInfo>)], in_progress, now| {
		let user = UserPoints { points, in_progress, now, freeze: chain.point_freeze };
		user.plan_vote(&subject_alias, HonourDirection::Up, chain.runtime)
	};

	let points = read_points().await;
	let in_progress = ledger.in_progress().await.unwrap();
	let planned = plan(&points, &in_progress, chain.now().await.unwrap());
	let VotePlan::Cast { point, removed } = planned else { panic!("{planned:?}") };
	println!("{name}: point {point}, removing {removed:?}, runtime {:?}", chain.runtime);

	let revision =
		ring::read_ring_revision(&rpc, &metadata, PEOPLE, ring.ring_index, &ring.block_hash)
			.await
			.unwrap();
	let call_valid_from = chain.now().await.unwrap();
	let versions = Arc::new(FixedExtensionVersions::one_chain(genesis, 1));
	let extrinsics = ExtrinsicService::over_chain(people.clone(), versions);
	let (pallet, call) = BestowCallArgs::CALL;
	let contexts = [subject_context(&subject_id), point_context(point)];
	let extrinsic = extrinsics
		.build_mortal_extrinsic(genesis)
		.with_call_args(
			pallet,
			call,
			BestowCallArgs::new(subject_id, point, HonourDirection::Up, call_valid_from),
		)
		.with_extension(HonourAuthExtension {
			signer: &signer,
			ring: &ring,
			revision,
			contexts: &contexts,
		})
		.build()
		.await
		.unwrap();
	let product = ProductId::for_test("honour-live.dot");
	let action = HonourAction::Vote(HonourDirection::Up);
	let record =
		HonourRecord { action, point_alias: point_aliases[usize::from(point)], subject_alias };
	ledger.register(&product, record, extrinsic).await.unwrap();

	let mut statuses = ledger.observe(&product, &subject_alias);
	let done = tokio::time::timeout(FINAL_STATUS_WAIT, async {
		while let Some(status) = statuses.next().await {
			let status = status.unwrap();
			println!("status {status:?}");
			if matches!(
				status,
				HostHonourStatusSubscribeItem::Done { .. } |
					HostHonourStatusSubscribeItem::Failed { .. }
			) {
				return status;
			}
		}
		panic!("the ledger stopped");
	})
	.await
	.expect("the vote reaches a final status");
	assert_eq!(done, HostHonourStatusSubscribeItem::Done { action });

	let points = read_points().await;
	assert!(matches!(
		points[usize::from(point)].1,
		Some(PointInfo::Vote { subject, subject_alias: held, direction: HonourDirection::Up, .. })
			if subject == subject_id && held == subject_alias
	));
	assert_eq!(ledger.in_progress().await.unwrap(), []);
	assert_eq!(plan(&points, &[], chain.now().await.unwrap()), VotePlan::AlreadyVoted);
}
