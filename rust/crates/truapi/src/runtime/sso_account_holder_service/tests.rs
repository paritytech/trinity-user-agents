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
	use parity_scale_codec::Encode;
	use truapi::latest::{HonourAction, HonourDirection, HonourSubject};

	use super::*;
	use crate::{
		host_internal::sso_messages::{HonourError, RemoteMessageData, v1},
		host_logic::root_entropy::RootEntropy,
		platform::{HonourNotice, HonourSheet},
		runtime::{
			LocalActivation,
			sso_service::Dispatch,
			tests::{ENTROPY, signing_runtime_on_asset_hub},
		},
		test_support::{StubPlatform, UNSERVED_GENESIS},
	};

	/// People metadata with the `Honour` pallet from before
	/// individuality-community PR 257.
	const PEOPLE_METADATA: &[u8] =
		include_bytes!("../../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

	/// A People chain with `Honour` whose only People ring has no keys, so the
	/// signed-in user is not a full person.
	fn people_chain_with_empty_ring() -> Vec<(&'static str, String)> {
		vec![
			(
				"state_getRuntimeVersion",
				r#"{"specVersion":1000000,"transactionVersion":1}"#.to_string(),
			),
			("chain_getBlockHash", format!(r#""0x{}""#, hex::encode([0u8; 32]))),
			(
				"Metadata_metadata_at_version",
				format!(r#""0x{}""#, hex::encode(Some(PEOPLE_METADATA.to_vec()).encode())),
			),
			("chain_getFinalizedHead", format!(r#""0x{}""#, hex::encode([1u8; 32]))),
			// A real `Members.Collections` value from the live People chain.
			("state_getStorage", r#""0x000001043e000900""#.to_string()),
			// `CurrentRingIndex` is 0, and ring 0 has no keys and no status.
			("state_getStorage", r#""0x00000000""#.to_string()),
			("state_getStorage", "null".to_string()),
			("state_getStorage", "null".to_string()),
		]
	}

	/// The phone casts a paired host's vote, so the user must see the sheet
	/// for the product on that host, and the host gets the reason only after
	/// the user saw it.
	#[test]
	fn paired_product_vote_notice() {
		let platform = Arc::new(StubPlatform {
			rpc_method_responses: people_chain_with_empty_ring(),
			..Default::default()
		});
		let (services, authority) =
			signing_runtime_on_asset_hub(platform.clone(), UNSERVED_GENESIS);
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
					subject: HonourSubject::Product(ProductId::for_test("chess.dot")),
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
