use super::*;

#[test]
fn resource_allocation_summary_reflects_per_resource_outcomes() {
	let result = resource_allocation_outcome(&Ok(vec![SsoAllocationOutcome::Allocated(
		SsoAllocatedResource::SmartContractAllowance,
	)]));
	assert_eq!((result.outcome, result.reason), ("ok", None));

	let result = resource_allocation_outcome(&Ok(vec![SsoAllocationOutcome::Rejected]));
	assert_eq!(
		(result.outcome, result.reason.as_deref()),
		("rejected", Some("Requested resource was rejected"))
	);

	let result = resource_allocation_outcome(&Ok(vec![
		SsoAllocationOutcome::Allocated(SsoAllocatedResource::BulletinAllowance {
			slot_account_key: vec![1; 64],
		}),
		SsoAllocationOutcome::Rejected,
		SsoAllocationOutcome::NotAvailable,
	]));
	assert_eq!(
		(result.outcome, result.reason.as_deref()),
		("partial", Some("1 of 3 requested resources allocated; 1 rejected; 1 unavailable"))
	);

	let result = resource_allocation_outcome(&Ok(vec![SsoAllocationOutcome::NotAvailable]));
	assert_eq!(
		(result.outcome, result.reason.as_deref()),
		("not_available", Some("Requested resource is not available"))
	);
}

#[test]
fn mixed_unallocated_resources_report_rejection() {
	let result = resource_allocation_outcome(&Ok(vec![
		SsoAllocationOutcome::Rejected,
		SsoAllocationOutcome::NotAvailable,
	]));

	assert_eq!(
		(result.outcome, result.reason.as_deref()),
		("rejected", Some("No resources allocated; 1 rejected; 1 unavailable"))
	);
}

#[test]
fn allocation_transcript_includes_single_line_item_failures() {
	let answer = allocation_reply(
		Ok(vec![SsoAllocationOutcome::NotAvailable]),
		vec!["rpc\nfailed".to_string(), "provider\rdown".to_string()],
	)
	.finish(
		"allocation-1",
		crate::host_internal::sso_messages::v1::RemoteMessage::ResourceAllocationResponse,
	);

	assert_eq!(answer.outcome.outcome, "not_available");
	assert_eq!(
		answer.outcome.reason.as_deref(),
		Some("Requested resource is not available: rpc failed; provider down")
	);
}

mod honour {
	use truapi::latest::{HonourAction, HonourDirection, HonourSubject};

	use super::*;
	use crate::{
		host_internal::sso_messages::{HonourError, RemoteMessageData, v1},
		host_logic::root_entropy::RootEntropy,
		platform::{HonourNotice, HonourSheet},
		runtime::{
			LocalActivation, SigningHost,
			membership::MembersChain,
			sso_service::Dispatch,
			tests::{ENTROPY, services_on_asset_hub},
		},
		test_support::{PEOPLE_METADATA, StubPlatform, UNSERVED_GENESIS, people_chain},
	};

	/// The phone casts a paired host's vote, so the user must see the sheet
	/// for the product on that host, and the host gets the reason only after
	/// the user saw it.
	#[test]
	fn paired_product_vote_notice() {
		let platform = Arc::new(StubPlatform {
			rpc_method_responses: people_chain(PEOPLE_METADATA),
			..Default::default()
		});
		// No People ring holds the user's key.
		let services = services_on_asset_hub(platform.clone(), UNSERVED_GENESIS);
		let authority = SigningHost::with_services_and_membership(
			services.clone(),
			MembersChain::empty().prover(),
		);
		let (_dir, db) = crate::store::open_temporary_core_db();
		let engine = crate::durable::engine_on(db, crate::durable::DurableRegistry::new());
		assert!(services.install_durable_engine(engine));
		futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
			.unwrap();
		let entropy = RootEntropy::new(ENTROPY);
		let statement = entropy.derive_identity_keypair(services.stack().tld()).unwrap();
		let (_, encryption) = entropy.derive_x25519_keypair(b"sso");
		let service = authority
			.sso_responder()
			.open_service(statement.public.to_bytes(), encryption)
			.unwrap();
		let request = RemoteMessage::request(
			"honour".to_string(),
			ProductRequest {
				calling_product_id: ProductId::for_test("myapp.dot"),
				payload: HonourOperation {
					subject: HonourSubject::DotNs(ProductId::for_test("chess.dot")),
					action: HonourAction::Vote(HonourDirection::Up),
				},
			},
		);

		let Ok(Dispatch::Response(answer)) = futures::executor::block_on(service.answer(request))
		else {
			panic!("expected an Honour response")
		};

		let RemoteMessageData::V1(v1::RemoteMessage::HonourResponse(response)) =
			answer.message.data
		else {
			panic!("expected an Honour response")
		};
		assert_eq!(response.payload, Err(HonourError::NotEligible));
		let sheets = platform
			.honour_reviews
			.lock()
			.unwrap()
			.iter()
			.map(|review| (review.calling_product_id.clone(), review.sheet.clone()))
			.collect::<Vec<_>>();
		assert_eq!(
			sheets,
			[(
				ProductId::for_test("myapp.dot"),
				HonourSheet::Notice { reason: HonourNotice::NotEligible },
			)]
		);
	}
}
