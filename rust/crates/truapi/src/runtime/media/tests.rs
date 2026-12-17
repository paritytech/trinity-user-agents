mod privacy;
mod storage_reconcile;
use super::*;
use crate::{
	Spawner,
	host_core::ConnectionAdapters,
	host_logic::media_protocol::{
		ACCOUNT_SIGNING_CONTEXT, AuthenticatedMediaMessage, UnsignedAdvertisement,
		VerifiedAdvertisement,
	},
	platform::{
		MediaBackendCapabilities, MediaBackendEvent, MediaBackendPeerState, MediaDescription,
		MediaDescriptionKind, MediaIceCandidate,
	},
	runtime::{
		HostRole, PairingHost, RemoteAccountHolder,
		media_signaling::tests::{Endpoint, Wallet},
	},
	test_support::{StubPlatform, runtime_config, session_info, stub_platform, wait_until},
	unix_time::current_unix_secs,
};
use group::GroupAction;
use hpke::{Kem, Serializable, kem::X25519HkdfSha256};
use schnorrkel::{ExpansionMode, MiniSecretKey};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const NETWORK: [u8; 32] = [7; 32];
const PRODUCT: &str = "vox.dot";
type Item = std::result::Result<
	wire::HostMediaSessionSubscribeItem,
	CallError<wire::HostMediaSessionSubscribeError>,
>;

/// A burst of candidates from eight interfaces, as one call gathers.
pub fn multi_interface_candidates(generation: u16) -> impl Iterator<Item = MediaIceCandidate> {
	(0..8u16).flat_map(move |network| (0..8u16).map(move |route| {
        let address = if network < 3 { format!("192.0.2.{}", network + 1) }
            else { format!("2001:db8::{network}") };
        let (protocol, kind, extension) = match route {
            0 => ("udp", "host", ""),
            1 => ("tcp", "host", " tcptype passive"),
            2..=3 => ("udp", "srflx", " raddr 0.0.0.0 rport 0"),
            _ => ("udp", "relay", " raddr 0.0.0.0 rport 0"),
        };
        MediaIceCandidate {
            candidate: format!("candidate:{network}{route} 1 {protocol} 2122260223 {address} {} typ {kind}{extension} generation {generation}",
                49152 + generation * 64 + network * 8 + route),
            mid: Some("0".into()), mline_index: Some(0),
        }
    }))
}

struct Backend;
#[async_trait::async_trait]
impl MediaPlatform for Backend {
	async fn media_backend_capabilities(
		&self,
		_: &ProductContext,
	) -> std::result::Result<MediaBackendCapabilities, v::GenericError> {
		Ok(MediaBackendCapabilities {
			supported: true,
			max_sessions: 4,
			max_remote_participants: 8,
			max_surfaces_per_session: 18,
		})
	}
	fn media_backend_events(
		&self,
		_: &ProductContext,
		_: u64,
	) -> BoxStream<'static, std::result::Result<MediaBackendEvent, v::GenericError>> {
		futures::stream::pending().boxed()
	}
	async fn media_backend_command(
		&self,
		_: &ProductContext,
		_: u64,
		command: MediaBackendCommand,
	) -> std::result::Result<MediaBackendResponse, v::GenericError> {
		Ok(match command {
			MediaBackendCommand::RequestConsent { .. } => {
				MediaBackendResponse::Consent { granted: true }
			},
			MediaBackendCommand::CommitOperation { .. } => {
				MediaBackendResponse::LocalState { state: state::off_local() }
			},
			_ => MediaBackendResponse::Done,
		})
	}
}

/// [`Backend`], except that no capture starts.
struct FailsToCommit;
#[async_trait::async_trait]
impl MediaPlatform for FailsToCommit {
	async fn media_backend_capabilities(
		&self,
		product: &ProductContext,
	) -> std::result::Result<MediaBackendCapabilities, v::GenericError> {
		Backend.media_backend_capabilities(product).await
	}
	fn media_backend_events(
		&self,
		product: &ProductContext,
		runtime_id: u64,
	) -> BoxStream<'static, std::result::Result<MediaBackendEvent, v::GenericError>> {
		Backend.media_backend_events(product, runtime_id)
	}
	async fn media_backend_command(
		&self,
		product: &ProductContext,
		runtime_id: u64,
		command: MediaBackendCommand,
	) -> std::result::Result<MediaBackendResponse, v::GenericError> {
		if matches!(command, MediaBackendCommand::CommitOperation { .. }) {
			return Err(v::GenericError { reason: "no capture".into() });
		}
		Backend.media_backend_command(product, runtime_id, command).await
	}
}

/// A paired `product` whose calls run on `backend`, with its pairing host.
fn host_on(
	platform: Arc<StubPlatform>,
	backend: Arc<dyn MediaPlatform>,
	product: &str,
) -> (ProductRuntimeHost<RemoteAccountHolder>, Arc<PairingHost>) {
	let (config, _) = runtime_config(product);
	let services = RuntimeServices::new(
		platform,
		config.host.host_info.clone(),
		config.stack.clone(),
		Spawner::for_test(),
	);
	host_on_services(services, backend, product)
}

fn host_on_services(
	services: Arc<RuntimeServices>,
	backend: Arc<dyn MediaPlatform>,
	product: &str,
) -> (ProductRuntimeHost<RemoteAccountHolder>, Arc<PairingHost>) {
	let (config, _) = runtime_config(product);
	assert!(services.install_media_platform(backend));
	let pairing = PairingHost::new(services.clone(), config);
	let host = ProductRuntimeHost::from_services(
		services.clone(),
		ConnectionAdapters::from_services(&services),
		pairing.accounts().clone(),
		pairing.session().clone(),
		ProductContext::new(crate::ProductId::for_test(product)),
	);
	host.test_session_state().set_session(session_info());
	(host, pairing)
}

/// Starts the host's calls with `connect` in place of real signaling.
fn start_with_signaling(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	connect: Connect,
	backoff: Backoff,
) {
	let connection = &host.connection;
	let backend = connection.media_platform.clone().unwrap();
	let service = MediaService::with_signaling(connection, backend, connect, backoff);
	assert!(connection.media.set(service).is_ok());
}

fn host(connect: Connect, backoff: Backoff) -> ProductRuntimeHost<RemoteAccountHolder> {
	let (host, _) = host_on(stub_platform(), Arc::new(Backend), PRODUCT);
	start_with_signaling(&host, connect, backoff);
	host
}

/// Signaling that is up from the first attempt.
fn signaling_ready() -> Connect {
	released(
		Arc::new(AtomicBool::new(true)),
		Arc::new(AtomicUsize::new(0)),
		advertisement(1, 11),
		Arc::new(Mutex::new(None)),
	)
}

fn subscribe(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
) -> Subscription<
	wire::HostMediaSessionSubscribeItem,
	CallError<wire::HostMediaSessionSubscribeError>,
> {
	futures::executor::block_on(
		host.session_subscribe(&CallContext::default(), wire::HostMediaSessionSubscribeRequest::V1),
	)
}

fn next_within(
	subscription: &mut Subscription<
		wire::HostMediaSessionSubscribeItem,
		CallError<wire::HostMediaSessionSubscribeError>,
	>,
	timeout: Duration,
) -> Option<Option<Item>> {
	futures::executor::block_on(async {
		let item = subscription.next().fuse();
		let deadline = futures_timer::Delay::new(timeout).fuse();
		pin_mut!(item, deadline);
		select_biased! { item = item => Some(item), _ = deadline => None }
	})
}

fn event(item: Option<Option<Item>>) -> v::MediaEvent {
	match item {
		Some(Some(Ok(wire::HostMediaSessionSubscribeItem::V1(event)))) => event,
		Some(Some(Err(error))) => panic!("subscription interrupted: {error:?}"),
		Some(None) => panic!("subscription ended"),
		None => panic!("no Media event in time"),
	}
}

fn advertisement(account_seed: u8, endpoint_seed: u8) -> VerifiedAdvertisement {
	let now = current_unix_secs();
	let account = MiniSecretKey::from_bytes(&[account_seed; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519);
	let signing = MiniSecretKey::from_bytes(&[endpoint_seed; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519);
	let (_, encryption) = X25519HkdfSha256::derive_keypair(&[endpoint_seed; 32]);
	let fields = UnsignedAdvertisement {
		version: 1,
		network: NETWORK,
		product_id: PRODUCT.into(),
		account: account.public.to_bytes(),
		endpoint_id: [endpoint_seed; 32],
		encryption_key: encryption.to_bytes().into(),
		signing_key: signing.public.to_bytes(),
		issued_at: now,
		expires_at: now + 600,
	};
	let signature = account
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &fields.account_signing_input())
		.to_bytes();
	fields.authenticate(signature, now).unwrap()
}

fn failing(attempts: Arc<Mutex<Vec<Instant>>>) -> Connect {
	Arc::new(move |_: &MediaService| {
		attempts.lock().unwrap().push(Instant::now());
		async { Err(domain(v::HostMediaError::NotConnected)) }.boxed()
	})
}

/// Fails until `release`, then binds a transport-free endpoint for `local`.
fn released(
	release: Arc<AtomicBool>,
	attempts: Arc<AtomicUsize>,
	local: VerifiedAdvertisement,
	bound: Arc<Mutex<Option<Arc<MediaSignaling>>>>,
) -> Connect {
	Arc::new(move |service: &MediaService| {
		attempts.fetch_add(1, Ordering::SeqCst);
		if !release.load(Ordering::SeqCst) {
			return async { Err(domain(v::HostMediaError::NotConnected)) }.boxed();
		}
		let session = service.authority.current_session().expect("test session");
		let identity = MediaIdentity {
			network: NETWORK,
			product_id: PRODUCT.into(),
			account: local.advertisement().fields.account,
		};
		let (signaling, events) = MediaSignaling::connected_for_test(
			service.services.clone(),
			service.authority.clone(),
			service.product.clone(),
			session.clone(),
			identity.clone(),
			local.clone(),
		);
		*bound.lock().unwrap() = Some(signaling.clone());
		async move { Ok(SignalingLink { session, identity, signaling, events }) }.boxed()
	})
}

/// Products size their screens and timers on these, so a change here is a
/// change to what a product is promised.
#[test]
fn capabilities_advertise_the_limits_the_runtime_enforces() {
	let host = host(signaling_ready(), SIGNALING_BACKOFF);

	let wire::HostMediaGetCapabilitiesResponse::V1(capabilities) = futures::executor::block_on(
		host.get_capabilities(&CallContext::default(), wire::HostMediaGetCapabilitiesRequest::V1),
	)
	.unwrap();

	assert_eq!(
		capabilities,
		v::MediaCapabilities {
			contract_versions: vec![1],
			network: v::MediaNetwork {
				genesis_hash: host.connection.services.stack().chains().people,
			},
			max_remote_participants: 8,
			max_sessions: 4,
			max_surfaces_per_session: 18,
			incoming_lifetime_ms: 60_000,
			operation_timeout_ms: 5_000,
			consent_timeout_ms: 60_000,
			reconnect_timeout_ms: 30_000,
			limits: v::MediaRuntimeLimits {
				max_issued_sessions: 256,
				max_issued_participants: 2048,
				max_remembered_incoming: 4096,
				max_operations: 8192,
				max_pending_incoming: 32,
				max_subscriptions: 8,
				event_queue_capacity: 128,
			},
		}
	);
	host.connection.close_media();
}

#[test]
fn every_signaling_failure_reaches_the_product_as_one_it_can_act_on() {
	let not_connected = domain(v::HostMediaError::NotConnected);
	for (failure, expected) in [
		(MediaSignalingError::NotConnected, not_connected.clone()),
		(MediaSignalingError::Closed, not_connected.clone()),
		(MediaSignalingError::InvalidPeer, domain(v::HostMediaError::InvalidPeer)),
		(MediaSignalingError::TimedOut, domain(v::HostMediaError::TimedOut)),
		(MediaSignalingError::Overflow, domain(v::HostMediaError::EventOverflow)),
		(MediaSignalingError::Unavailable, not_connected.clone()),
		(MediaSignalingError::CertificateExpired, not_connected),
		(MediaSignalingError::PermissionRequired, CallError::Denied),
		(
			MediaSignalingError::InsufficientIncomingCapacity,
			domain(v::HostMediaError::ResourceExhausted { resource: v::MediaResource::Incoming }),
		),
	] {
		assert_eq!(signaling_error(failure), expected, "{failure:?}");
	}
}

#[test]
fn snapshot_arrives_while_signaling_is_not_ready() {
	let connect: Connect = Arc::new(|_: &MediaService| futures::future::pending().boxed());
	let host = host(connect, SIGNALING_BACKOFF);
	let started = Instant::now();
	let mut subscription = subscribe(&host);
	assert!(matches!(event(next_within(&mut subscription, Duration::from_secs(1))),
            v::MediaEvent::Snapshot { sessions, incoming, .. } if sessions.is_empty() && incoming.is_empty()));
	assert!(started.elapsed() < Duration::from_secs(1));
	assert!(host.connection.media.get().unwrap().lock().signaling.is_none());
	// Pending signaling neither terminates nor fills the stream.
	assert!(next_within(&mut subscription, Duration::from_millis(300)).is_none());
	host.connection.close_media();
	assert!(matches!(next_within(&mut subscription, Duration::from_secs(1)), Some(None)));
}

#[test]
fn signaling_that_comes_up_later_delivers_an_incoming_offer() {
	let (release, attempts, bound) = (
		Arc::new(AtomicBool::new(false)),
		Arc::new(AtomicUsize::new(0)),
		Arc::new(Mutex::new(None)),
	);
	let local = advertisement(1, 11);
	let host = host(
		released(release.clone(), attempts.clone(), local.clone(), bound.clone()),
		Backoff::new(Duration::from_millis(10), Duration::from_millis(40)),
	);
	let mut subscription = subscribe(&host);
	assert!(matches!(
		event(next_within(&mut subscription, Duration::from_secs(1))),
		v::MediaEvent::Snapshot { .. }
	));
	wait_until(|| attempts.load(Ordering::SeqCst) >= 3, "signaling start is retried");
	assert!(host.connection.media.get().unwrap().lock().signaling.is_none());
	release.store(true, Ordering::SeqCst);
	wait_until(
		|| host.connection.media.get().unwrap().lock().signaling.is_some(),
		"signaling binds after recovery",
	);

	let remote = advertisement(2, 21);
	let now = current_unix_secs();
	let mut caller = group::GroupEngine::new(remote.clone());
	caller.create_session(v::MediaSessionId([10; 32])).unwrap();
	let callee = v::MediaPeer {
		network: v::MediaNetwork { genesis_hash: NETWORK },
		product_id: PRODUCT.into(),
		account: v::MediaAccount::Sr25519(local.advertisement().fields.account),
	};
	let invitation = caller
		.invite(
			v::MediaSessionId([10; 32]),
			v::MediaParticipantId([11; 32]),
			callee,
			vec![local],
			&state::off_tracks(),
			now,
		)
		.unwrap();
	let signaling = bound.lock().unwrap().clone().unwrap();
	for action in invitation {
		if let GroupAction::Send { payload, .. } = action {
			signaling
				.deliver_for_test(AuthenticatedMediaMessage {
					sender: remote.clone(),
					expires_at: now + 60,
					plaintext: payload,
				})
				.unwrap();
		}
	}
	let offer = loop {
		match event(next_within(&mut subscription, Duration::from_secs(2))) {
			v::MediaEvent::IncomingOffered { offer, .. } => break offer,
			_ => continue,
		}
	};
	assert_eq!(offer.peer.account, v::MediaAccount::Sr25519(remote.advertisement().fields.account));
	host.connection.close_media();
}

#[test]
fn failed_starts_back_off_within_bounds_and_stop_on_runtime_close() {
	let attempts = Arc::new(Mutex::new(Vec::new()));
	let (first, longest) = (Duration::from_millis(20), Duration::from_millis(80));
	let host = host(failing(attempts.clone()), Backoff::new(first, longest));
	let mut subscription = subscribe(&host);
	assert!(matches!(
		event(next_within(&mut subscription, Duration::from_secs(1))),
		v::MediaEvent::Snapshot { .. }
	));
	wait_until(|| attempts.lock().unwrap().len() >= 6, "failed signaling starts are retried");
	let gaps: Vec<_> = attempts
		.lock()
		.unwrap()
		.windows(2)
		.map(|pair| pair[1] - pair[0])
		.take(5)
		.collect();
	assert!(gaps[0] >= first, "first retry waits: {gaps:?}");
	assert!(gaps[2] >= Duration::from_millis(70), "retries back off: {gaps:?}");
	assert!(
		gaps.iter().all(|gap| *gap < longest + Duration::from_millis(200)),
		"backoff is bounded: {gaps:?}"
	);
	// The stream stays open while signaling is retried.
	assert!(next_within(&mut subscription, Duration::from_millis(50)).is_none());

	host.connection.close_media();
	std::thread::sleep(longest * 2);
	let after_close = attempts.lock().unwrap().len();
	std::thread::sleep(longest * 3);
	assert_eq!(
		attempts.lock().unwrap().len(),
		after_close,
		"no signaling start after runtime close"
	);
	assert!(matches!(next_within(&mut subscription, Duration::from_secs(1)), Some(None)));
}

#[test]
fn an_operation_waits_for_signaling_instead_of_failing_at_once() {
	let (release, attempts, bound) = (
		Arc::new(AtomicBool::new(false)),
		Arc::new(AtomicUsize::new(0)),
		Arc::new(Mutex::new(None)),
	);
	let host = Arc::new(host(
		released(release.clone(), attempts.clone(), advertisement(1, 11), bound),
		Backoff::new(Duration::from_millis(10), Duration::from_millis(40)),
	));
	let mut subscription = subscribe(&host);
	assert!(matches!(
		event(next_within(&mut subscription, Duration::from_secs(1))),
		v::MediaEvent::Snapshot { .. }
	));
	let creating = host.clone();
	let started = Instant::now();
	let create = std::thread::spawn(move || {
		futures::executor::block_on(creating.create_session(
			&CallContext::default(),
			wire::HostMediaCreateSessionRequest::V1(v::HostMediaCreateSessionRequest {
				operation_id: v::MediaOperationId([9; 32]),
				tracks: state::off_tracks(),
			}),
		))
	});
	std::thread::sleep(Duration::from_millis(300));
	assert!(!create.is_finished(), "creation waits for signaling");
	release.store(true, Ordering::SeqCst);
	let result = create.join().unwrap();
	assert!(started.elapsed() < OPERATION_TIMEOUT, "creation proceeds once signaling binds");
	assert!(matches!(result, Ok(wire::HostMediaCreateSessionResponse::V1(_))), "{result:?}");
	host.connection.close_media();
}

#[test]
fn a_waiter_parked_during_an_attempt_skips_the_next_backoff() {
	let (gate, attempts) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
	let bind = signaling_ready();
	let connect: Connect = {
		let (gate, attempts) = (gate.clone(), attempts.clone());
		Arc::new(move |service: &MediaService| {
			if attempts.fetch_add(1, Ordering::SeqCst) > 0 {
				return bind(service);
			}
			// The first attempt stays in flight until released, then fails.
			let gate = gate.clone();
			async move {
				while !gate.load(Ordering::SeqCst) {
					futures_timer::Delay::new(Duration::from_millis(5)).await;
				}
				Err(domain(v::HostMediaError::NotConnected))
			}
			.boxed()
		})
	};
	let host =
		Arc::new(host(connect, Backoff::new(Duration::from_secs(4), Duration::from_secs(4))));
	let mut subscription = subscribe(&host);
	assert!(matches!(
		event(next_within(&mut subscription, Duration::from_secs(1))),
		v::MediaEvent::Snapshot { .. }
	));
	wait_until(|| attempts.load(Ordering::SeqCst) == 1, "the first signaling attempt is in flight");
	let creating = host.clone();
	let create = std::thread::spawn(move || {
		futures::executor::block_on(creating.create_session(
			&CallContext::default(),
			wire::HostMediaCreateSessionRequest::V1(v::HostMediaCreateSessionRequest {
				operation_id: v::MediaOperationId([9; 32]),
				tracks: state::off_tracks(),
			}),
		))
	});
	// The operation parks while the attempt is in flight, not during a backoff.
	std::thread::sleep(Duration::from_millis(200));
	assert!(!create.is_finished(), "creation waits for signaling");
	let failed_at = Instant::now();
	gate.store(true, Ordering::SeqCst);
	let result = create.join().unwrap();
	assert!(matches!(result, Ok(wire::HostMediaCreateSessionResponse::V1(_))), "{result:?}");
	assert!(
		failed_at.elapsed() < Duration::from_secs(1),
		"the retry request outlives the attempt: {:?}",
		failed_at.elapsed()
	);
	assert_eq!(attempts.load(Ordering::SeqCst), 2);
	host.connection.close_media();
}

#[test]
fn surfaces_accept_admitted_participants_before_their_peer_starts() {
	let host =
		host(signaling_ready(), Backoff::new(Duration::from_millis(10), Duration::from_millis(40)));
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
	let admitted = v::MediaParticipantId([12; 32]);
	let session_id = {
		let mut state = host.connection.media.get().unwrap().lock();
		state.viewport = Some(v::MediaViewport {
			revision: 1,
			width: 800,
			height: 600,
			device_scale_numerator: 1,
			device_scale_denominator: 1,
		});
		let session_id = *state.sessions.keys().next().unwrap();
		let peer = v::MediaPeer {
			network: v::MediaNetwork { genesis_hash: NETWORK },
			product_id: PRODUCT.into(),
			account: v::MediaAccount::Sr25519(advertisement(2, 21).advertisement().fields.account),
		};
		// Visible to the product while the call handshake has not yet
		// asked the backend to create this participant's peer.
		let mut participant = state::Participant::new(admitted, peer);
		participant.visible = true;
		state
			.sessions
			.get_mut(&session_id)
			.unwrap()
			.participants
			.insert(admitted, participant);
		session_id
	};
	let place = |layout_revision, participant_id| {
		futures::executor::block_on(host.set_surfaces(
			&CallContext::default(),
			wire::HostMediaSetSurfacesRequest::V1(v::HostMediaSetSurfacesRequest {
				session_id,
				viewport_revision: 1,
				layout_revision,
				surfaces: vec![v::MediaSurface {
					surface_id: 0,
					source: v::MediaPictureSource::Remote {
						participant_id,
						picture: v::MediaPictureKind::Camera,
					},
					rect: v::MediaRect { x: 0, y: 0, width: 320, height: 200 },
					clip: v::MediaRect { x: 0, y: 0, width: 800, height: 600 },
					corner_radius: 0,
					placement: v::MediaPlacement::AboveProduct,
					depth: 0,
					fit: v::MediaFit::Contain,
					mirrored: false,
					visible: true,
				}],
			}),
		))
	};
	let accepted = place(1, admitted);
	assert!(
		matches!(
			accepted,
			Ok(wire::HostMediaSetSurfacesResponse::V1(v::HostMediaSetSurfacesResponse {
				layout_revision: 1
			}))
		),
		"{accepted:?}"
	);
	let unknown = place(2, v::MediaParticipantId([13; 32]));
	assert!(
		matches!(
			unknown,
			Err(CallError::Domain(wire::HostMediaSetSurfacesError::V1(
				v::HostMediaError::InvalidHandle
			)))
		),
		"{unknown:?}"
	);
	host.connection.close_media();
}

/// A paired host whose calls run over `endpoint`, with calling granted.
fn host_over(
	endpoint: &Endpoint,
) -> (ProductRuntimeHost<RemoteAccountHolder>, PermissionAuthorizationRequest) {
	host_over_on(endpoint, Arc::new(Backend))
}

/// Like [`host_over`], with calls that run on `backend`.
fn host_over_on(
	endpoint: &Endpoint,
	backend: Arc<dyn MediaPlatform>,
) -> (ProductRuntimeHost<RemoteAccountHolder>, PermissionAuthorizationRequest) {
	let (host, _) = host_on_services(endpoint.services.clone(), backend, PRODUCT);
	let identity = endpoint.identity();
	let request = PermissionAuthorizationRequest::Calling {
		network: identity.network,
		account: identity.account,
	};
	let link = (endpoint.signaling.clone(), Mutex::new(Some(endpoint.events())));
	let connect: Connect = Arc::new(move |service: &MediaService| {
		let link = SignalingLink {
			session: service.authority.current_session().unwrap(),
			identity: identity.clone(),
			signaling: link.0.clone(),
			events: link.1.lock().unwrap().take().unwrap(),
		};
		async { Ok(link) }.boxed()
	});
	start_with_signaling(&host, connect, SIGNALING_BACKOFF);
	futures::executor::block_on(host.connection.set_permission_authorization_status(
		request.clone(),
		PermissionAuthorizationStatus::Authorized,
	))
	.unwrap();
	(host, request)
}

#[test]
fn only_an_explicit_request_asks_the_wallet_for_capacity() {
	let endpoint =
		futures::executor::block_on(Endpoint::published(1, Wallet::Grants, &Default::default()));
	let (host, request) = host_over(&endpoint);
	let registered = || *endpoint.registrations.lock().unwrap();

	futures::executor::block_on(host.connection.refresh_permission_authorization(request.clone()))
		.unwrap();
	let after_refresh = registered();
	let session = host.accounts.current_session().unwrap();
	let prepared = futures::executor::block_on(host.prepare_granted_calling(
		&CallContext::default(),
		&session,
		&request,
	));

	assert!(prepared.is_ok(), "{prepared:?}");
	assert_eq!((after_refresh, registered()), (0, 6));
	host.connection.close_media();
}

/// The offer of a call that another account places to `endpoint`, whose calls
/// `host` runs.
fn hear_ringing(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	endpoint: &Endpoint,
	subscription: &mut Subscription<
		wire::HostMediaSessionSubscribeItem,
		CallError<wire::HostMediaSessionSubscribeError>,
	>,
) -> v::MediaIncomingId {
	let local = endpoint.signaling.advertisement().unwrap();
	let remote = advertisement(2, 21);
	let now = current_unix_secs();
	let mut caller = group::GroupEngine::new(remote.clone());
	caller.create_session(v::MediaSessionId([10; 32])).unwrap();
	let callee = v::MediaPeer {
		network: v::MediaNetwork { genesis_hash: NETWORK },
		product_id: PRODUCT.into(),
		account: v::MediaAccount::Sr25519(local.advertisement().fields.account),
	};
	wait_until(
		|| host.connection.media.get().unwrap().lock().signaling.is_some(),
		"signaling binds",
	);
	for action in caller
		.invite(
			v::MediaSessionId([10; 32]),
			v::MediaParticipantId([11; 32]),
			callee,
			vec![local],
			&state::off_tracks(),
			now,
		)
		.unwrap()
	{
		if let GroupAction::Send { payload, .. } = action {
			endpoint
				.signaling
				.deliver_for_test(AuthenticatedMediaMessage {
					sender: remote.clone(),
					expires_at: now + 60,
					plaintext: payload,
				})
				.unwrap();
		}
	}
	loop {
		if let v::MediaEvent::IncomingOffered { offer, .. } =
			event(next_within(subscription, Duration::from_secs(2)))
		{
			break offer.incoming_id;
		}
	}
}

/// Answers `incoming_id` in a new session that captures nothing.
fn answer(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	incoming_id: v::MediaIncomingId,
) -> std::result::Result<
	wire::HostMediaRespondIncomingResponse,
	CallError<wire::HostMediaRespondIncomingError>,
> {
	futures::executor::block_on(host.respond_incoming(
		&CallContext::default(),
		wire::HostMediaRespondIncomingRequest::V1(v::HostMediaRespondIncomingRequest {
			incoming_id,
			decision: v::MediaIncomingDecision::AcceptNew {
				operation_id: v::MediaOperationId([99; 32]),
				tracks: state::off_tracks(),
			},
		}),
	))
}

/// An invitation lapses long before a wallet could answer.
#[test]
fn answering_without_capacity_fails_at_once_and_asks_for_none() {
	let endpoint = futures::executor::block_on(Endpoint::published(
		1,
		Wallet::NeverAnswers,
		&Default::default(),
	));
	let (host, _) = host_over(&endpoint);
	let mut subscription = subscribe(&host);
	let incoming_id = hear_ringing(&host, &endpoint, &mut subscription);

	let started = Instant::now();
	let answered = answer(&host, incoming_id);

	assert!(
		matches!(
			answered,
			Err(CallError::Domain(wire::HostMediaRespondIncomingError::V1(
				v::HostMediaError::ResourceExhausted { resource: v::MediaResource::Incoming }
			)))
		),
		"{answered:?}"
	);
	assert!(started.elapsed() < Duration::from_secs(2));
	assert_eq!(*endpoint.registrations.lock().unwrap(), 0);
	host.connection.close_media();
}

/// Eight workers are all a runtime has, so one kept by each failed answer
/// would leave the product unable to call.
#[test]
fn an_answer_that_fails_to_commit_frees_its_signal_worker() {
	let endpoint = futures::executor::block_on(Endpoint::published(
		1,
		Wallet::SignsPackets,
		&Default::default(),
	));
	let (host, _) = host_over_on(&endpoint, Arc::new(FailsToCommit));
	let mut subscription = subscribe(&host);
	let incoming_id = hear_ringing(&host, &endpoint, &mut subscription);

	let answered = answer(&host, incoming_id);

	assert!(
		matches!(
			&answered,
			Ok(wire::HostMediaRespondIncomingResponse::V1(v::MediaIncomingResponse::Accepted {
				session,
				..
			})) if session.outcome == Some(v::MediaCallOutcome::HostFailed)
		),
		"{answered:?}"
	);
	let service = host.connection.media.get().unwrap();
	wait_until(|| service.lock().signal_workers == 0, "the signal worker is free again");
	host.connection.close_media();
}

#[test]
fn placing_a_call_gets_its_capacity_first() {
	let endpoint =
		futures::executor::block_on(Endpoint::published(1, Wallet::Grants, &Default::default()));
	let (host, _) = host_over(&endpoint);
	let _subscription = subscribe(&host);

	let created = futures::executor::block_on(host.create_session(
		&CallContext::default(),
		wire::HostMediaCreateSessionRequest::V1(v::HostMediaCreateSessionRequest {
			operation_id: v::MediaOperationId([9; 32]),
			tracks: state::off_tracks(),
		}),
	));

	assert!(created.is_ok(), "{created:?}");
	assert_eq!(*endpoint.registrations.lock().unwrap(), 6);
	host.connection.close_media();
}

#[test]
fn a_refused_wallet_review_places_no_call() {
	let endpoint =
		futures::executor::block_on(Endpoint::published(1, Wallet::Declines, &Default::default()));
	let (host, _) = host_over(&endpoint);
	let _subscription = subscribe(&host);

	let created = futures::executor::block_on(host.create_session(
		&CallContext::default(),
		wire::HostMediaCreateSessionRequest::V1(v::HostMediaCreateSessionRequest {
			operation_id: v::MediaOperationId([9; 32]),
			tracks: state::off_tracks(),
		}),
	));

	assert!(matches!(created, Err(CallError::Denied)), "{created:?}");
	assert!(
		host.connection
			.media
			.get()
			.unwrap()
			.lock()
			.sessions
			.values()
			.all(|session| !session.live())
	);
	host.connection.close_media();
}

#[test]
fn requesting_the_calling_permission_gets_a_paired_product_its_capacity() {
	use crate::{
		api::permissions::Permissions,
		host_logic::{product_account::index_bytes, root_entropy::RootEntropy},
		versioned::permissions::{RemotePermissionRequest, RemotePermissionResponse},
	};
	let (config, _) = runtime_config(PRODUCT);
	let account = RootEntropy::new([0xAB; 16])
		.derive_product_keypair(&crate::ProductId::for_test(PRODUCT), index_bytes(0))
		.unwrap();
	let endpoint = futures::executor::block_on(Endpoint::published_by(
		&account,
		config.stack.chains().people,
		1,
		Wallet::Grants,
		&Default::default(),
	));
	let (host, _) = host_over(&endpoint);
	crate::runtime::tests::cache_test_product_subtree(&host, &session_info(), PRODUCT);

	let RemotePermissionResponse::V1(response) =
		futures::executor::block_on(host.request_remote_permission(
			&CallContext::default(),
			RemotePermissionRequest::V1(v::RemotePermissionRequest {
				permission: v::RemotePermission::Calling,
			}),
		))
		.unwrap();

	assert!(response.granted);
	assert_eq!(*endpoint.registrations.lock().unwrap(), 6);
	host.connection.close_media();
}

/// A call `caller` places to `callee`, over one Statement Store.
struct PlacedCall {
	host: ProductRuntimeHost<RemoteAccountHolder>,
	request: PermissionAuthorizationRequest,
	caller: Endpoint,
	callee: Endpoint,
	callee_group: group::GroupEngine,
	store: Arc<Mutex<Vec<Vec<u8>>>>,
	incoming_id: v::MediaIncomingId,
	_subscription: Subscription<
		wire::HostMediaSessionSubscribeItem,
		CallError<wire::HostMediaSessionSubscribeError>,
	>,
}

impl PlacedCall {
	fn ringing() -> Self {
		let store = Arc::default();
		let (config, _) = runtime_config(PRODUCT);
		let endpoint = |seed: u8| {
			let account = MiniSecretKey::from_bytes(&[seed; 32])
				.unwrap()
				.expand_to_keypair(ExpansionMode::Ed25519);
			let people = config.stack.chains().people;
			futures::executor::block_on(Endpoint::published_by(
				&account,
				people,
				seed,
				Wallet::SignsPackets,
				&store,
			))
		};
		let (caller, callee) = (endpoint(1), endpoint(2));
		let (host, request) = host_over(&caller);
		let subscription = subscribe(&host);
		let cx = CallContext::default();
		let wire::HostMediaCreateSessionResponse::V1(created) =
			futures::executor::block_on(host.create_session(
				&cx,
				wire::HostMediaCreateSessionRequest::V1(v::HostMediaCreateSessionRequest {
					operation_id: v::MediaOperationId([9; 32]),
					tracks: state::off_tracks(),
				}),
			))
			.unwrap();
		let identity = callee.identity();
		futures::executor::block_on(host.add_participant(
			&cx,
			wire::HostMediaAddParticipantRequest::V1(v::HostMediaAddParticipantRequest {
				operation_id: v::MediaOperationId([8; 32]),
				session_id: created.session.session_id,
				peer: v::MediaPeer {
					network: v::MediaNetwork { genesis_hash: identity.network },
					product_id: identity.product_id,
					account: v::MediaAccount::Sr25519(identity.account),
				},
			}),
		))
		.unwrap();
		let callee_group = group::GroupEngine::new(callee.signaling.advertisement().unwrap());
		let mut call = Self {
			host,
			request,
			caller,
			callee,
			callee_group,
			store,
			incoming_id: v::MediaIncomingId([0; 32]),
			_subscription: subscription,
		};
		call.incoming_id = call.callee_hears(|action| match action {
			GroupAction::Incoming(offer) => Some(offer.incoming_id),
			_ => None,
		});
		call
	}

	/// What `wanted` picks from the actions the callee takes on its messages.
	fn callee_hears<T>(&mut self, wanted: impl Fn(&GroupAction) -> Option<T>) -> T {
		let mut heard = None;
		wait_until(
			|| {
				for message in self.callee.receive(&self.store) {
					let actions = self.callee_group.receive(message, current_unix_secs());
					heard = heard.take().or_else(|| actions.iter().find_map(&wanted));
				}
				heard.is_some()
			},
			"the callee hears from the caller",
		);
		heard.unwrap()
	}

	/// The next `count` descriptions and candidates the callee hears, each
	/// candidate as `None`. Gives up after the time of several resends.
	fn media_heard(&mut self, count: usize) -> Vec<Option<MediaDescriptionKind>> {
		let mut heard = Vec::new();
		let several_pauses = Instant::now() + Duration::from_secs(10);
		while heard.len() < count && Instant::now() < several_pauses {
			for message in self.callee.receive(&self.store) {
				for action in self.callee_group.receive(message, current_unix_secs()) {
					match action {
						GroupAction::Description { description, .. } => {
							heard.push(Some(description.kind));
						},
						GroupAction::IceCandidate { .. } => heard.push(None),
						_ => {},
					}
				}
			}
			std::thread::sleep(Duration::from_millis(5));
		}
		heard
	}

	fn answer(&mut self) {
		let now = current_unix_secs();
		let accepted = self
			.callee_group
			.accept(
				self.incoming_id,
				v::MediaSessionId([20; 32]),
				v::MediaParticipantId([21; 32]),
				&state::off_tracks(),
				now,
			)
			.unwrap();
		for action in accepted {
			if let GroupAction::Send { payload, .. } = action {
				self.caller
					.signaling
					.deliver_for_test(AuthenticatedMediaMessage {
						sender: self.callee.signaling.advertisement().unwrap(),
						expires_at: now + 60,
						plaintext: payload,
					})
					.unwrap();
			}
		}
		self.callee_hears(|action| matches!(action, GroupAction::StartPeer { .. }).then_some(()));
	}

	/// Answers the call and lets its media flow.
	fn connect(&mut self) {
		self.answer();
		let (session_id, participant_id) = self.ids();
		let service = self.host.connection.media.get().unwrap();
		service.backend_event(MediaBackendEvent::PeerStateChanged {
			session_id,
			participant_id,
			state: MediaBackendPeerState::Connected,
		});
	}

	/// The host has a new offer for the peer, as for a camera turned on.
	fn renegotiate(&self) {
		self.describe(MediaDescriptionKind::Offer);
	}

	/// The host has a description for the peer.
	fn describe(&self, kind: MediaDescriptionKind) {
		let (session_id, participant_id) = self.ids();
		let description = MediaDescription { kind, sdp: "v=0".into() };
		let service = self.host.connection.media.get().unwrap();
		service.backend_event(MediaBackendEvent::Description {
			session_id,
			participant_id,
			description,
		});
	}

	/// Has the store refuse what the caller sends, by using up its slots with
	/// copies of its advertisement, the first statement there.
	fn fill_store(&self) {
		let mut store = self.store.lock().unwrap();
		let advertisement = store[0].clone();
		store.extend(std::iter::repeat_n(advertisement, 50));
	}

	fn ids(&self) -> (v::MediaSessionId, v::MediaParticipantId) {
		let session = self.session();
		(session.session_id, session.participants[0].participant_id)
	}

	fn session(&self) -> v::MediaSessionSnapshot {
		self.host
			.connection
			.media
			.get()
			.unwrap()
			.lock()
			.sessions
			.values()
			.next()
			.unwrap()
			.current()
	}
}

#[test]
fn closing_the_product_stops_the_callee_ringing() {
	let mut call = PlacedCall::ringing();

	call.host.connection.close_media();

	let resolution = call.callee_hears(|action| match action {
		GroupAction::Resolved { resolution, .. } => Some(*resolution),
		_ => None,
	});
	assert_eq!(resolution, v::MediaIncomingResolution::Cancelled);
	wait_until(|| call.caller.signaling.now().is_err(), "the endpoint closes after its calls");
}

/// Renegotiation, as for a camera turned on, cannot reach the peer until the
/// wallet renews the certificate. The media already flowing does not need it.
#[test]
fn a_running_call_outlives_an_expired_certificate() {
	let mut call = PlacedCall::ringing();
	call.connect();
	let service = call.host.connection.media.get().unwrap().clone();

	call.caller.age(600);
	call.renegotiate();
	wait_until(|| service.lock().signal_workers == 0, "the description is not sent");

	assert_eq!(call.session().state, v::MediaSessionState::Connected);
	call.host.connection.close_media();
}

/// Media does not flow through the Statement Store.
#[test]
fn a_running_call_outlives_the_statement_store() {
	let mut call = PlacedCall::ringing();
	call.connect();
	let service = call.host.connection.media.get().unwrap().clone();
	futures::executor::block_on(call.caller.run());

	call.caller.lose_transport();
	call.renegotiate();
	wait_until(|| service.lock().signal_workers == 0, "the description is not sent");

	assert_eq!(call.session().state, v::MediaSessionState::Connected);
	call.host.connection.close_media();
}

/// The side that made the first offer takes no offer of its peer until it has
/// the lost answer.
#[test]
fn a_new_track_gets_through_after_a_running_call_lost_an_answer_and_an_offer() {
	let mut call = PlacedCall::ringing();
	call.connect();
	let service = call.host.connection.media.get().unwrap().clone();
	futures::executor::block_on(call.caller.run());
	let kept = call.store.lock().unwrap().clone();

	call.fill_store();
	call.describe(MediaDescriptionKind::Answer);
	wait_until(|| service.lock().signal_workers == 0, "the store refuses the answer");
	call.describe(MediaDescriptionKind::Offer);
	wait_until(|| service.lock().signal_workers == 0, "the offer is not sent either");
	*call.store.lock().unwrap() = kept;

	assert_eq!(
		call.media_heard(2),
		[Some(MediaDescriptionKind::Answer), Some(MediaDescriptionKind::Offer)]
	);
	call.host.connection.close_media();
}

/// A burst of messages may fill the queue while the media flows.
#[test]
fn a_running_call_outlives_a_full_send_queue_and_sends_its_offer_later() {
	let mut call = PlacedCall::ringing();
	call.connect();
	let service = call.host.connection.media.get().unwrap().clone();
	let (session_id, participant_id) = call.ids();

	service.lock().pending_signal_bytes += state::MAX_BYTES;
	service.backend_event(MediaBackendEvent::IceCandidate {
		session_id,
		participant_id,
		candidate: multi_interface_candidates(0).next().unwrap(),
	});
	call.renegotiate();
	let full = call.session().state;
	service.lock().pending_signal_bytes -= state::MAX_BYTES;

	assert_eq!(full, v::MediaSessionState::Connected);
	assert_eq!(
		call.media_heard(1),
		[Some(MediaDescriptionKind::Offer)],
		"the candidate is lost, the offer is not"
	);
	call.host.connection.close_media();
}

#[test]
fn a_call_that_never_connected_ends_at_its_deadline_when_its_offer_is_lost() {
	let mut call = PlacedCall::ringing();
	call.answer();
	let service = call.host.connection.media.get().unwrap().clone();
	futures::executor::block_on(call.caller.run());

	call.fill_store();
	call.renegotiate();
	wait_until(|| service.lock().signal_workers == 0, "the store refuses the offer");
	let waiting = call.session();
	for session in service.lock().sessions.values_mut() {
		for participant in session.participants.values_mut() {
			assert!(participant.deadline.is_some());
			participant.deadline = Some(Instant::now());
		}
	}
	service.maintenance();

	let states = |session: &v::MediaSessionSnapshot| {
		(session.participants[0].state, session.participants[0].outcome)
	};
	assert_eq!(
		(states(&waiting), states(&call.session())),
		(
			(v::MediaParticipantState::Connecting, None),
			(v::MediaParticipantState::Left, Some(v::MediaCallOutcome::ConnectivityLost)),
		)
	);
	call.host.connection.close_media();
}

#[test]
fn denying_the_calling_permission_ends_the_running_call() {
	let call = PlacedCall::ringing();

	futures::executor::block_on(call.host.connection.set_permission_authorization_status(
		call.request.clone(),
		PermissionAuthorizationStatus::Denied,
	))
	.unwrap();

	assert_eq!(call.session().outcome, Some(v::MediaCallOutcome::PermissionRevoked));
	call.host.connection.close_media();
}

#[test]
fn a_host_without_a_media_backend_answers_unsupported() {
	let (config, _) = runtime_config(PRODUCT);
	let services = RuntimeServices::new(
		stub_platform(),
		config.host.host_info.clone(),
		config.stack.clone(),
		Spawner::for_test(),
	);
	let pairing = PairingHost::new(services.clone(), config);
	let host = ProductRuntimeHost::from_services(
		services.clone(),
		ConnectionAdapters::from_services(&services),
		pairing.accounts().clone(),
		pairing.session().clone(),
		ProductContext::new(crate::ProductId::for_test(PRODUCT)),
	);

	let capabilities = futures::executor::block_on(
		host.get_capabilities(&CallContext::default(), wire::HostMediaGetCapabilitiesRequest::V1),
	);

	assert!(matches!(capabilities, Err(CallError::Unsupported)), "{capabilities:?}");
}
