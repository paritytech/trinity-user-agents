use super::*;

#[test]
fn unexpected_resource_reasons_include_only_safe_discriminants() {
	let resource = SsoAllocatedResource::AutoSigning {
		product_root_private_key: [0xA5; 64],
		ring_vrf_domain_entropy: [0x5A; 32],
	};

	let AuthorityError::Unknown { reason } =
		unexpected_resource("statement-store allowance", &resource)
	else {
		panic!("expected an unknown authority error");
	};

	assert_eq!(reason, "Unexpected statement-store allowance response resource: auto-signing");
	assert!(!reason.contains("165, 165"));
}

mod renewal_lists {
	use super::*;
	use crate::{
		host_internal::sso_messages::{RemoteMessage, RemoteMessageData, Response, v1},
		runtime::{ProductRuntimeHost, tests::install_pairing_session},
		test_support::{StubPlatform, sso_session_info, sso_success_response_script, wait_until},
	};
	use truapi::{
		api::Preimage,
		versioned::preimage::{RemotePreimageListRequest, RemotePreimageListResponse},
	};

	fn item(key: u8) -> latest::AutoRenewItem {
		latest::AutoRenewItem { key: vec![key; 32], size: 6 }
	}

	/// A paired host whose phone answers each request the host sends with the
	/// renewal list `items`.
	fn paired_host(
		items: Vec<latest::AutoRenewItem>,
	) -> (ProductRuntimeHost<RemoteAccountHolder>, Arc<StubPlatform>, SessionInfo) {
		let session = sso_session_info();
		let answer = RemoteMessage {
			message_id: "wallet-list".to_string(),
			data: RemoteMessageData::V1(v1::RemoteMessage::RenewalListResponse(Response {
				responding_to: "request".to_string(),
				payload: Ok(items),
			})),
		};
		let platform = Arc::new(StubPlatform {
			sso_response_script: Some(sso_success_response_script(&session, answer)),
			..Default::default()
		});
		let host = ProductRuntimeHost::new_compat(platform.clone(), Spawner::for_test());
		install_pairing_session(&host, session.clone());
		(host, platform, session)
	}

	/// What the product's `list` call returns.
	fn list(host: &ProductRuntimeHost<RemoteAccountHolder>) -> Vec<latest::AutoRenewItem> {
		let RemotePreimageListResponse::V1(response) = futures::executor::block_on(
			Preimage::list(host, &CallContext::default(), RemotePreimageListRequest::V1),
		)
		.expect("the list is answered");
		response.items
	}

	/// The host's copy of the product's list, read from `platform`'s storage.
	fn copy(
		platform: &Arc<StubPlatform>,
		host: &ProductRuntimeHost<RemoteAccountHolder>,
		session: &SessionInfo,
	) -> Option<Vec<latest::AutoRenewItem>> {
		let copies = RenewalListCopies::new(platform.clone());
		futures::executor::block_on(copies.list(session.public_key, host.connection.product_id()))
			.expect("the stub reads")
	}

	#[test]
	fn a_paired_host_without_a_copy_waits_for_the_phone_and_stores_its_answer() {
		let (host, platform, session) = paired_host(vec![item(1)]);

		let answered = list(&host);

		assert_eq!(
			(answered, copy(&platform, &host, &session)),
			(vec![item(1)], Some(vec![item(1)]))
		);
	}

	#[test]
	fn a_paired_host_answers_from_its_copy_and_reads_the_list_again() {
		// The phone may not answer at all, so the product gets the copy and
		// not the phone's list, which names more. The next call has to see
		// what the phone answered.
		let (host, platform, session) = paired_host(vec![item(1), item(2)]);
		let copies = RenewalListCopies::new(platform.clone());
		let read = copies.begin_read(session.public_key, host.connection.product_id());
		futures::executor::block_on(copies.store(&read, vec![item(1)])).expect("the stub stores");

		let answered = list(&host);
		wait_until(
			|| copy(&platform, &host, &session) == Some(vec![item(1), item(2)]),
			"the phone's list replaces the copy",
		);

		assert_eq!(answered, vec![item(1)]);
	}
}
