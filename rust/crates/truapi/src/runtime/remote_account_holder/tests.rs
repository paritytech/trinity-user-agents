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
		let RemotePreimageListResponse::V1(response) = futures::executor::block_on(Preimage::list(
			host,
			&CallContext::default(),
			RemotePreimageListRequest::V1,
		))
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

mod honour {
	use core::time::Duration;

	use futures::StreamExt;
	use truapi::{
		CallError, CancellationToken,
		api::Honour,
		latest::{
			HonourAction, HonourDirection, HonourFailure, HonourSubject,
			HostHonourStatusSubscribeItem,
		},
		v01,
		versioned::honour::{
			HostHonourClearError, HostHonourClearRequest, HostHonourStatusSubscribeItem as Status,
			HostHonourStatusSubscribeRequest, HostHonourVoteError, HostHonourVoteRequest,
		},
	};

	use super::*;
	use crate::{
		host_internal::sso_messages::{
			HonourResponse, RemoteMessage, RemoteMessageData, Response, v1,
		},
		host_logic::statement_store::SUBMIT_STATEMENT_METHOD,
		runtime::{
			ProductRuntimeHost,
			tests::{install_pairing_session, withdrawn_requests},
		},
		test_support::{
			StubPlatform, runtime_config, sso_response_sequence_script, sso_session_info,
			submitted_remote_message, wait_until,
		},
	};

	fn subject() -> HonourSubject {
		HonourSubject::DotNs(ProductId::for_test("chess.dot"))
	}

	/// A paired `myapp.dot` host whose phone answers its requests with
	/// `answers` in order, and the stub that records what the host sent.
	fn build_paired_host(
		answers: impl IntoIterator<Item = v1::RemoteMessage>,
	) -> (Arc<StubPlatform>, ProductRuntimeHost<RemoteAccountHolder>, SessionInfo) {
		let session = sso_session_info();
		let phone_messages = answers.into_iter().enumerate().map(|(index, answer)| RemoteMessage {
			message_id: format!("phone-{index}"),
			data: RemoteMessageData::V1(answer),
		});
		let platform = Arc::new(StubPlatform {
			sso_response_script: Some(sso_response_sequence_script(&session, phone_messages)),
			..Default::default()
		});
		let host = ProductRuntimeHost::new(
			platform.clone(),
			runtime_config("myapp.dot"),
			Spawner::for_test(),
		);
		install_pairing_session(&host, session.clone());
		(platform, host, session)
	}

	fn honour_answer(answer: HonourResponse) -> v1::RemoteMessage {
		v1::RemoteMessage::HonourResponse(Response {
			responding_to: "honour".to_string(),
			payload: answer,
		})
	}

	fn vote_on_paired_host(
		answer: HonourResponse,
	) -> (Result<(), CallError<HostHonourVoteError>>, RemoteMessage) {
		let (platform, host, session) = build_paired_host([honour_answer(answer)]);
		let cx = CallContext::with_request_id("honour".to_string());
		let vote_result =
			futures::executor::block_on(Honour::vote(&host, &cx, vote_request())).map(drop);
		(vote_result, submitted_remote_message(&platform, &session))
	}

	/// The phone casts the vote with the personhood key this host lacks, so
	/// the vote goes to the phone for the product that called it.
	#[test]
	fn vote_forwarding_for_calling_product() {
		let (vote_result, message) = vote_on_paired_host(Ok(()));

		assert_eq!(vote_result, Ok(()));
		assert_eq!(
			message.data,
			RemoteMessageData::V1(v1::RemoteMessage::HonourRequest(ProductRequest {
				calling_product_id: ProductId::for_test("myapp.dot"),
				payload: HonourOperation {
					subject: subject(),
					action: HonourAction::Vote(HonourDirection::Up),
				},
			}))
		);
	}

	/// A product on a paired host must see the phone's reason the way it sees
	/// a local one, and a phone without Honour must read as an unsupported
	/// call rather than a failed vote.
	#[test]
	fn phone_vote_error_mapping() {
		let (vote_result, _) = vote_on_paired_host(Err(HonourError::NotEligible));
		assert_eq!(
			vote_result,
			Err(CallError::Domain(HostHonourVoteError::V1(v01::HostHonourVoteError::NotEligible)))
		);

		let (vote_result, _) = vote_on_paired_host(Err(HonourError::Unsupported));
		assert_eq!(vote_result, Err(CallError::Unsupported));
	}

	/// A clear withdraws the vote on the phone, so it goes to the phone as a
	/// clear, and the phone's reason comes back as the clear's error.
	#[test]
	fn clear_forwarding_for_calling_product() {
		let (platform, host, session) =
			build_paired_host([honour_answer(Err(HonourError::NotVoted))]);
		let request =
			HostHonourClearRequest::V1(v01::HostHonourClearRequest { subject: subject() });
		let cx = CallContext::with_request_id("honour".to_string());

		let clear_result =
			futures::executor::block_on(Honour::clear(&host, &cx, request)).map(drop);

		assert_eq!(
			clear_result,
			Err(CallError::Domain(HostHonourClearError::V1(v01::HostHonourClearError::NotVoted)))
		);
		assert_eq!(
			submitted_remote_message(&platform, &session).data,
			RemoteMessageData::V1(v1::RemoteMessage::HonourRequest(ProductRequest {
				calling_product_id: ProductId::for_test("myapp.dot"),
				payload: HonourOperation { subject: subject(), action: HonourAction::Clear },
			}))
		);
	}

	/// The phone stores the ledger of votes, so a paired host learns a vote's
	/// status only from the phone, and a final status ends the subscription.
	#[test]
	fn status_subscription_from_phone() {
		let done =
			HostHonourStatusSubscribeItem::Done { action: HonourAction::Vote(HonourDirection::Up) };
		let (platform, host, session) =
			build_paired_host([v1::RemoteMessage::HonourStatusResponse(Response {
				responding_to: "honour".to_string(),
				payload: Ok(done.clone()),
			})]);
		let request = HostHonourStatusSubscribeRequest::V1(v01::HostHonourStatusSubscribeRequest {
			subject: subject(),
		});
		let cx = CallContext::with_request_id("honour".to_string());

		let statuses = futures::executor::block_on(async {
			Honour::status_subscribe(&host, &cx, request).await.collect::<Vec<_>>().await
		});

		assert_eq!(statuses, [Ok(Status::V1(done))]);
		assert_eq!(
			submitted_remote_message(&platform, &session).data,
			RemoteMessageData::V1(v1::RemoteMessage::HonourStatusRequest(ProductRequest {
				calling_product_id: ProductId::for_test("myapp.dot"),
				payload: HonourStatusQuery { subject: subject() },
			}))
		);
	}

	/// A paired host polls the phone while the vote has no final status,
	/// reports each change once, including the block that includes it, and
	/// stops polling after the final status.
	#[test]
	fn status_subscription_from_pending_to_failed() {
		let action = HonourAction::Vote(HonourDirection::Up);
		let pending = HostHonourStatusSubscribeItem::Pending { action };
		let in_block = HostHonourStatusSubscribeItem::InBlock {
			action,
			block_hash: [7; 32],
			block_number: 125,
		};
		let failed =
			HostHonourStatusSubscribeItem::Failed { action, reason: HonourFailure::Expired };
		let done = HostHonourStatusSubscribeItem::Done { action };
		let answers = [&pending, &pending, &in_block, &in_block, &failed, &done].map(|status| {
			v1::RemoteMessage::HonourStatusResponse(Response {
				responding_to: "honour".to_string(),
				payload: Ok(status.clone()),
			})
		});
		let (_platform, host, _session) = build_paired_host(answers);
		let request = HostHonourStatusSubscribeRequest::V1(v01::HostHonourStatusSubscribeRequest {
			subject: subject(),
		});
		let cx = CallContext::with_request_id("honour".to_string());

		let statuses = futures::executor::block_on(async {
			Honour::status_subscribe(&host, &cx, request).await.collect::<Vec<_>>().await
		});

		assert_eq!(
			statuses,
			[Ok(Status::V1(pending)), Ok(Status::V1(in_block)), Ok(Status::V1(failed))]
		);
	}

	/// A paired `myapp.dot` host whose phone receives up to two requests and
	/// answers neither.
	fn build_silent_paired_host()
	-> (Arc<StubPlatform>, Arc<ProductRuntimeHost<RemoteAccountHolder>>, SessionInfo) {
		let session = sso_session_info();
		let answers = |method: &'static str, result: &str| {
			std::iter::repeat_n((method, result.to_string()), 4)
		};
		let platform = Arc::new(StubPlatform {
			rpc_method_responses: answers("statement_subscribeStatement", r#""sub""#)
				.chain(answers(SUBMIT_STATEMENT_METHOD, r#"{"status":"new"}"#))
				.chain(answers("statement_unsubscribeStatement", "true"))
				.collect(),
			..Default::default()
		});
		let host = ProductRuntimeHost::new(
			platform.clone(),
			runtime_config("myapp.dot"),
			Spawner::for_test(),
		);
		install_pairing_session(&host, session.clone());
		(platform, Arc::new(host), session)
	}

	fn vote_request() -> HostHonourVoteRequest {
		HostHonourVoteRequest::V1(v01::HostHonourVoteRequest {
			subject: subject(),
			direction: HonourDirection::Up,
		})
	}

	/// The product hears that a vote which timed out failed, so the host
	/// withdraws it from the phone, whose sheet could still cast it.
	#[test]
	fn timed_out_vote_withdrawn_from_phone() {
		let (platform, host, session) = build_silent_paired_host();
		let mut cx = CallContext::with_request_id("honour".to_string());
		cx.set_timeout(Duration::from_millis(500));

		let vote_result =
			futures::executor::block_on(Honour::vote(&*host, &cx, vote_request())).map(drop);

		let published = submitted_remote_message(&platform, &session).message_id;
		let withdrawn = || withdrawn_requests(&platform, &session);
		wait_until(|| !withdrawn().is_empty(), "no request was withdrawn");
		let timeout = CallError::HostFailure {
			reason: "Account authority request timed out after 500ms for honour".to_string(),
		};
		assert_eq!((vote_result, withdrawn()), (Err(timeout), vec![published]));
	}

	/// The phone holds only the newest request, so a status read published
	/// while a vote waits there would stop a cancelled vote from closing its
	/// sheet.
	#[test]
	fn cancelled_vote_withdrawn_during_status_subscription() {
		let (platform, host, session) = build_silent_paired_host();
		let cancel = CancellationToken::default();
		let vote = std::thread::spawn({
			let host = host.clone();
			let cx = CallContext::with_parts("honour-vote".to_string(), cancel.clone());
			move || futures::executor::block_on(Honour::vote(&*host, &cx, vote_request())).is_err()
		});
		let published = submitted_remote_message(&platform, &session).message_id;
		std::thread::spawn(move || {
			let cx = CallContext::with_request_id("honour-status".to_string());
			let request =
				HostHonourStatusSubscribeRequest::V1(v01::HostHonourStatusSubscribeRequest {
					subject: subject(),
				});
			futures::executor::block_on(async {
				Honour::status_subscribe(&*host, &cx, request).await.next().await
			})
		});
		// Long enough for a status read that does not wait for the vote to be
		// published.
		std::thread::sleep(Duration::from_millis(200));

		cancel.cancel();
		let vote_failed = vote.join().expect("vote thread panicked");

		let withdrawn = || withdrawn_requests(&platform, &session);
		wait_until(|| !withdrawn().is_empty(), "no request was withdrawn");
		assert_eq!((vote_failed, withdrawn()), (true, vec![published]));
	}
}
