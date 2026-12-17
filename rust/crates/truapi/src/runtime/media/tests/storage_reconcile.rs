use super::*;
use crate::host_logic::session::encode_persisted_session;

#[test]
fn unchanged_storage_notification_preserves_authority_and_live_media() {
	let platform = Arc::new(StubPlatform {
		session_blob: Some(encode_persisted_session(&session_info())),
		..Default::default()
	});
	let (host, pairing) = host_on(platform, Arc::new(Backend), PRODUCT);
	start_with_signaling(&host, signaling_ready(), SIGNALING_BACKOFF);
	let service = pairing.session();
	let mut connection_events = host.test_session_state().subscribe();
	futures::executor::block_on(connection_events.next()).unwrap();
	let mut subscription = subscribe(&host);
	assert!(matches!(
		event(next_within(&mut subscription, Duration::from_secs(1))),
		v::MediaEvent::Snapshot { .. }
	));
	let created = futures::executor::block_on(host.create_session(
		&CallContext::default(),
		wire::HostMediaCreateSessionRequest::V1(v::HostMediaCreateSessionRequest {
			operation_id: v::MediaOperationId([9; 32]),
			tracks: state::off_tracks(),
		}),
	));
	assert!(created.is_ok(), "{created:?}");
	let accounts = pairing.accounts();
	let snapshot = accounts.current_session().unwrap();
	let media = host.connection.media.get().unwrap();
	let session_id = *media.lock().sessions.keys().next().unwrap();
	// Register the storage listener before sending the notification; the
	// normal thread spawner may not have polled its task yet.
	let background = Spawner::for_test();
	let primed = Spawner::with_test_scheduler(move |mut task| {
		futures::executor::block_on(futures::future::poll_fn(|cx| {
			assert!(task.as_mut().poll(cx).is_pending());
			std::task::Poll::Ready(())
		}));
		background.spawn(task);
	});
	service.clone().start_session_store_sync(primed);
	let ticks = service.session_store_change_ticks_for_tests();
	service.notify_session_store_changed();
	wait_until(
		|| service.session_store_change_ticks_for_tests() > ticks,
		"storage reconciliation did not finish",
	);
	assert_eq!(accounts.current_session().unwrap().validation_id, snapshot.validation_id);
	assert!(
		connection_events.next().now_or_never().is_none(),
		"unchanged storage must not emit a connection transition"
	);
	assert!(media.lock().sessions.contains_key(&session_id));
	assert!(media.lock().signaling.is_some());
	host.connection.close_media();
}
