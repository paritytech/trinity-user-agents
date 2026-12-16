use super::*;
use crate::{
	host_internal::sso_messages::{RemoteMessageData, v1},
	host_logic::{
		media_protocol::{ACCOUNT_SIGNING_CONTEXT, UnsignedAdvertisement},
		session::SessionState,
		statement_store::SUBMIT_STATEMENT_METHOD,
	},
	runtime::{
		HostRole, authority, pairing_host::PairingHost,
		statement_allowance::statement_allowance_key, tests::withdrawn_requests,
	},
	test_support::{
		StubPlatform, new_statements_frame, runtime_config, sso_session_info,
		submitted_remote_message, subscribe_ack_frame, wait_until,
	},
	Spawner,
};
use schnorrkel::{ExpansionMode, Keypair, MiniSecretKey};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const NETWORK: [u8; 32] = [7; 32];

fn account(seed: u8) -> Keypair {
	MiniSecretKey::from_bytes(&[seed; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519)
}

fn endpoint(seed: u8, now: u64) -> (RuntimeSecrets, VerifiedAdvertisement) {
	endpoint_of(&account(seed), NETWORK, now)
}

fn endpoint_of(
	account: &Keypair,
	network: [u8; 32],
	now: u64,
) -> (RuntimeSecrets, VerifiedAdvertisement) {
	let identity = MediaIdentity {
		network,
		product_id: "vox.dot".into(),
		account: account.public.to_bytes(),
	};
	let secrets = RuntimeSecrets::generate(identity, REPLAY_CAPACITY).unwrap();
	let unsigned = secrets.unsigned_advertisement(now, now + 600).unwrap();
	let signature = account
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input())
		.to_bytes();
	(secrets, unsigned.authenticate(signature, now).unwrap())
}

fn page(statements: &[Vec<u8>]) -> Value {
	let statements: Vec<_> = statements
		.iter()
		.map(|statement| format!("0x{}", hex::encode(statement)))
		.collect();
	serde_json::json!({ "event": "newStatements", "data": { "statements": statements } })
}

fn drain(inner: &Inner) -> usize {
	let mut state = inner.state.lock().unwrap();
	state
		.events
		.drain(..)
		.filter(|event| matches!(event, MediaSignalingEvent::Message(_)))
		.count()
}

#[test]
fn statement_priority_does_not_change_authenticated_media_expiry() {
	use crate::host_logic::statement_store::{StatementField, sign_statement_fields};

	let signer = MiniSecretKey::from_bytes(&[42; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519);
	let now = 1_800_000_000;
	let topic = [7; 32];
	for priority in [0, 1, u32::MAX] {
		let fields = vec![
			StatementField::Expiry(((now + 60) << 32) | u64::from(priority)),
			StatementField::Topic1(topic),
			StatementField::Data(vec![1, 2, 3]),
		];
		let statement =
			sign_statement_fields(signer.secret.to_bytes(), signer.public.to_bytes(), fields)
				.unwrap()
				.encode();
		assert_eq!(
			verified_payload(&statement, &topic, MAX_PACKET_BYTES, now),
			Some((vec![1, 2, 3], now + 60)),
		);
		assert!(verified_payload(&statement, &topic, MAX_PACKET_BYTES, now + 61).is_none());
	}
}

#[test]
fn a_full_page_never_overflows_the_endpoint() {
	let (config, _) = runtime_config("vox.dot");
	let services = RuntimeServices::new(
		Arc::new(StubPlatform::default()),
		config.host.host_info.clone(),
		config.stack.clone(),
		Spawner::for_test(),
	);
	let authority = PairingHost::new(services.clone(), config);
	futures::executor::block_on(
		authority.session().set_connected_session_for_tests(sso_session_info()),
	);
	let session = authority.accounts().current_session().unwrap();
	let now = current_unix_secs();
	let (local_secrets, local) = endpoint(1, now);
	let (sender_secrets, sender) = endpoint(2, now);
	let fields = &local.advertisement().fields;
	let identity = MediaIdentity {
		network: NETWORK,
		product_id: fields.product_id.clone(),
		account: fields.account,
	};
	let topic = inbox_topic(&identity, &fields.endpoint_id).unwrap();
	let inner =
		Inner::new(
			services,
			authority.accounts().clone(),
			ProductContext::new(identity.product_id.parse().unwrap()),
			session.clone(),
			identity,
			local_secrets,
		);
	inner.state.lock().unwrap().live.as_mut().unwrap().advertisement = Some(local.clone());
	let seal = |count: usize| -> Vec<Vec<u8>> {
		(0..count)
			.map(|index| {
				let packet = seal_packet(
					&sender_secrets,
					&sender,
					&local,
					&index.to_le_bytes(),
					now,
					now + 60,
				)
				.unwrap();
				authority.accounts().sign_statement(&session, packet, vec![topic], now + 60).unwrap()
			})
			.collect()
	};

	inner.receive(page(&seal(PAGE_CAPACITY))).unwrap();
	assert!(inner.ensure_current().is_ok());
	assert_eq!(drain(&inner), PAGE_CAPACITY);

	// A consumer that has not drained leaves room for only part of the next
	// page: the rest stays unadmitted and the endpoint stays up.
	inner.receive(page(&seal(PAGE_CAPACITY - 8))).unwrap();
	let extra = seal(16);
	inner.receive(page(&extra)).unwrap();
	inner.emit(MediaSignalingEvent::Reconnecting).unwrap();
	inner.emit(MediaSignalingEvent::Ready).unwrap();
	assert!(inner.ensure_current().is_ok());
	assert_eq!(drain(&inner), PAGE_CAPACITY);
	// Unadmitted packets were not replay-recorded; admitted ones were.
	inner.receive(page(&extra)).unwrap();
	assert_eq!(drain(&inner), 8);
	assert!(inner.ensure_current().is_ok());
}

#[test]
fn a_gossip_only_host_can_route_just_the_advertisement_snapshot() {
	let (config, _) = runtime_config("vox.dot");
	let now = current_unix_secs();
	let (_, local) = endpoint(1, now);
	let (_, remote) = endpoint(2, now);
	let peer = remote.identity();
	let topic = advertisement_topic(&peer).unwrap();
	let signer_services = RuntimeServices::new(
		Arc::new(StubPlatform::default()),
		config.host.host_info.clone(),
		config.stack.clone(),
		Spawner::for_test(),
	);
	let signer = PairingHost::new(signer_services, config.clone());
	futures::executor::block_on(
		signer.session().set_connected_session_for_tests(sso_session_info()),
	);
	let statement = signer
		.accounts()
		.sign_statement(
			&signer.accounts().current_session().unwrap(),
			remote.advertisement().encode(),
			vec![topic],
			remote.advertisement().fields.expires_at,
		)
		.unwrap();

	let lookup_topic = hex::encode(topic);
	let platform = StubPlatform {
		rpc_responder: Some(Arc::new(move |request: &str| {
			if !request.contains(&lookup_topic) {
				return Vec::new();
			}
			let request: Value = serde_json::from_str(request).unwrap();
			let id = request["id"].as_str().unwrap();
			let snapshot = if id.starts_with("truapi:media-advertisement-lookup:") {
				vec![statement.clone()]
			} else {
				Vec::new()
			};
			vec![subscribe_ack_frame(id, "lookup"), new_statements_frame("lookup", snapshot)]
		})),
		..StubPlatform::default()
	};
	let sent = platform.sent_rpc.clone();
	let services = RuntimeServices::new(
		Arc::new(platform),
		config.host.host_info.clone(),
		config.stack.clone(),
		Spawner::for_test(),
	);
	let authority = PairingHost::new(services.clone(), config);
	futures::executor::block_on(
		authority.session().set_connected_session_for_tests(sso_session_info()),
	);
	let session = authority.accounts().current_session().unwrap();
	let identity = MediaIdentity {
		network: NETWORK,
		product_id: "vox.dot".into(),
		account: local.advertisement().fields.account,
	};
	let (signaling, _events) =
		MediaSignaling::connected_for_test(services, authority.accounts().clone(), ProductContext::new("vox.dot".parse().unwrap()), session, identity, local);

	let found =
		futures::executor::block_on(signaling.lookup(&peer, &CallContext::default())).unwrap();

	assert_eq!(found.len(), 1);
	assert!(found[0].same_endpoint(&remote));
	// The session's own statement traffic shares this fixture's request log.
	let topic = hex::encode(topic);
	let lookups: Vec<(String, String)> = sent
		.lock()
		.expect("rpc list mutex poisoned")
		.iter()
		.filter_map(|request| {
			let request = serde_json::from_str::<Value>(request).unwrap();
			let method = request["method"].as_str()?;
			(request["params"].to_string().contains(&topic) ||
				method == "statement_unsubscribeStatement")
				.then(|| (method.to_owned(), request["id"].as_str().unwrap().to_owned()))
		})
		.collect();
	assert_eq!(
		lookups,
		[
			("statement_subscribeStatement".to_owned(), "truapi:media-advertisement-lookup:1".to_owned()),
			("statement_unsubscribeStatement".to_owned(), "truapi:media-advertisement-lookup:2".to_owned()),
		]
	);
}

fn allowance_key(seed: u8) -> StatementStoreAllowanceKey {
	let secret = MiniSecretKey::from_bytes(&[seed; 32]).unwrap().expand(ExpansionMode::Ed25519);
	StatementStoreAllowanceKey::from_secret_bytes(secret.to_bytes().to_vec()).unwrap()
}

/// How the wallet answers when a call needs more of the allowance.
pub enum Wallet {
	/// The account holder signs packets itself, with no product allowance.
	SignsPackets,
	Grants,
	/// Each registration takes this long, counted against the caller's
	/// timeout rather than waited for.
	GrantsSlowly(Duration),
	Declines,
	/// Declines once this many are registered, until the flag is set.
	DeclinesAfter(u32, Arc<AtomicBool>),
	NeverAnswers,
	/// Grants, but answers the first increase with a slot it already registered.
	ServesOwedSlotFirst(AtomicBool),
}

struct WalletAccounts {
	session: Arc<SessionState>,
	identity_key: StatementStoreAllowanceKey,
	product_key: StatementStoreAllowanceKey,
	wallet: Wallet,
	registrations: Arc<Mutex<u32>>,
	kept_key: AtomicBool,
	withdrawn: Arc<AtomicBool>,
	certifier: Certifier,
}

/// The wallet's answers to certification requests.
#[derive(Clone)]
struct Certifier {
	account: Keypair,
	silent: Arc<AtomicBool>,
	asked: Arc<AtomicU32>,
}

/// Notes that a wallet request was dropped after its caller cancelled it.
struct NotesWithdrawal<'a>(&'a CallContext, &'a AtomicBool);

impl Drop for NotesWithdrawal<'_> {
	fn drop(&mut self) {
		let cancelled = self.0.cancel().reason() == Some(CancellationReason::Cancelled);
		self.1.store(cancelled, Ordering::SeqCst);
	}
}

impl WalletAccounts {
	fn register(&self, cx: &CallContext) -> Result<(), AuthorityError> {
		let mut registrations = self.registrations.lock().unwrap();
		if let Wallet::GrantsSlowly(delay) = &self.wallet &&
			cx.timeout().is_some_and(|budget| *delay * (*registrations + 1) >= budget)
		{
			return Err(AuthorityError::Unavailable { reason: "settled too late".into() });
		}
		*registrations += 1;
		Ok(())
	}
}

#[async_trait::async_trait]
impl MediaAccounts for WalletAccounts {
	fn current_session(&self) -> Option<AuthoritySession> {
		self.session.current().as_ref().map(authority::authority_session)
	}

	async fn resolve_identity(
		&self,
		_: &CallContext,
		_: &ProductContext,
	) -> Result<(AuthoritySession, MediaIdentity), AuthorityError> {
		unreachable!("the endpoint starts with its identity")
	}

	async fn certify_endpoint(
		&self,
		_: &CallContext,
		_: &AuthoritySession,
		_: &ProductContext,
		advertisement: UnsignedAdvertisement,
	) -> Result<[u8; 64], AuthorityError> {
		let Certifier { account, silent, asked } = &self.certifier;
		asked.fetch_add(1, Ordering::SeqCst);
		if silent.load(Ordering::SeqCst) {
			return Err(AuthorityError::Unavailable { reason: "the phone is locked".into() });
		}
		let input = advertisement.account_signing_input();
		Ok(account.sign_simple(ACCOUNT_SIGNING_CONTEXT, &input).to_bytes())
	}

	fn sign_statement(
		&self,
		_: &AuthoritySession,
		payload: Vec<u8>,
		topics: Vec<[u8; 32]>,
		expires_at: u64,
	) -> Result<Vec<u8>, AuthorityError> {
		let fields = media_statement_fields(payload, topics, expires_at)?;
		let key = &self.identity_key;
		Ok(sign_statement_fields(*key.as_secret_bytes(), key.public_key, fields).unwrap().encode())
	}

	fn signs_packets(&self) -> bool {
		matches!(self.wallet, Wallet::SignsPackets)
	}

	async fn statement_allowance(
		&self,
		cx: &CallContext,
		_: &AuthoritySession,
		product: &ProductContext,
		policy: OnExistingAllowancePolicy,
	) -> Result<StatementStoreAllowanceKey, AuthorityError> {
		assert_eq!(product.product_id.as_str(), "vox.dot");
		let registered = *self.registrations.lock().unwrap();
		match (policy, &self.wallet) {
			(_, Wallet::SignsPackets) => panic!("this account holder needs no product allowance"),
			(OnExistingAllowancePolicy::Ignore, _) if registered > 0 => {},
			(OnExistingAllowancePolicy::Ignore, _) => self.register(cx)?,
			(OnExistingAllowancePolicy::Increase, Wallet::NeverAnswers) => {
				let _request = NotesWithdrawal(cx, &self.withdrawn);
				return futures::future::pending().await;
			},
			(OnExistingAllowancePolicy::Increase, Wallet::Declines) => {
				return Err(AuthorityError::Rejected);
			},
			(OnExistingAllowancePolicy::Increase, Wallet::DeclinesAfter(count, resumed))
				if registered >= *count && !resumed.load(Ordering::SeqCst) =>
			{
				return Err(AuthorityError::Rejected);
			},
			(OnExistingAllowancePolicy::Increase, Wallet::ServesOwedSlotFirst(served))
				if !served.swap(true, Ordering::SeqCst) => {},
			(OnExistingAllowancePolicy::Increase, _) => self.register(cx)?,
		}
		self.kept_key.store(true, Ordering::SeqCst);
		Ok(self.product_key.clone())
	}

	async fn kept_statement_allowance(
		&self,
		_: &AuthoritySession,
		_: &ProductContext,
	) -> Result<Option<StatementStoreAllowanceKey>, AuthorityError> {
		if *self.registrations.lock().unwrap() > 0 {
			self.kept_key.store(true, Ordering::SeqCst);
		}
		Ok(self.kept_key.load(Ordering::SeqCst).then(|| self.product_key.clone()))
	}
}

type Store = Arc<Mutex<Vec<Vec<u8>>>>;

/// One endpoint of `vox.dot` on a Statement Store that holds two statements
/// for each registration, and refuses an account that is full.
pub struct Endpoint {
	pub signaling: Arc<MediaSignaling>,
	pub services: Arc<RuntimeServices>,
	pub registrations: Arc<Mutex<u32>>,
	withdrawn: Arc<AtomicBool>,
	certifier: Certifier,
	identity_key: [u8; 32],
	product_key: [u8; 32],
}

impl Endpoint {
	pub async fn published(seed: u8, wallet: Wallet, store: &Store) -> Self {
		Self::published_by(&account(seed), NETWORK, seed, wallet, store).await
	}

	/// Like [`Self::published`], for calls of `account` on `network`.
	pub async fn published_by(
		account: &Keypair,
		network: [u8; 32],
		seed: u8,
		wallet: Wallet,
		store: &Store,
	) -> Self {
		let (config, _) = runtime_config("vox.dot");
		let registrations = Arc::new(Mutex::new(0));
		let withdrawn = Arc::new(AtomicBool::new(false));
		let (identity_key, product_key) = (allowance_key(seed + 50), allowance_key(seed + 100));
		let identity_slots = if matches!(wallet, Wallet::SignsPackets) { 50 } else { 2 };
		let platform = StubPlatform {
			rpc_responder: Some(Arc::new(answer_rpc(
				store.clone(),
				registrations.clone(),
				(identity_key.public_key, identity_slots),
				product_key.public_key,
			))),
			..StubPlatform::default()
		};
		let services = RuntimeServices::new(
			Arc::new(platform),
			config.host.host_info.clone(),
			config.stack.clone(),
			Spawner::for_test(),
		);
		let session = SessionState::new();
		session.set_session(sso_session_info());
		let certifier = Certifier {
			account: account.clone(),
			silent: Arc::default(),
			asked: Arc::default(),
		};
		let accounts = Arc::new(WalletAccounts {
			session,
			identity_key: identity_key.clone(),
			product_key: product_key.clone(),
			wallet,
			registrations: registrations.clone(),
			kept_key: AtomicBool::new(false),
			withdrawn: withdrawn.clone(),
			certifier: certifier.clone(),
		});
		let (secrets, advertisement) = endpoint_of(account, network, current_unix_secs());
		let inner = Inner::new(
			services.clone(),
			accounts.clone(),
			ProductContext::new("vox.dot".parse().unwrap()),
			accounts.current_session().unwrap(),
			advertisement.identity(),
			secrets,
		);
		let connection = inner.connect().await.unwrap();
		let statement = inner.sign_advertisement(&advertisement).unwrap();
		inner.submit(&connection, &statement, None).await.unwrap();
		inner.install(&connection, advertisement, statement).unwrap();
		Self {
			signaling: Arc::new(MediaSignaling { inner }),
			services,
			registrations,
			withdrawn,
			certifier,
			identity_key: identity_key.public_key,
			product_key: product_key.public_key,
		}
	}

	pub fn identity(&self) -> MediaIdentity {
		self.signaling.inner.identity.clone()
	}

	pub fn events(&self) -> BoxStream<'static, Result<MediaSignalingEvent>> {
		Box::pin(EventStream { inner: self.signaling.inner.clone(), ended: false })
	}

	/// Makes this endpoint's certificate `seconds` old.
	pub fn age(&self, seconds: u64) {
		self.signaling
			.inner
			.with_live(|live, now| {
				let issued_at = now - seconds;
				let fields = live
					.secrets
					.unsigned_advertisement(issued_at, issued_at + MAX_ADVERTISEMENT_LIFETIME)
					.unwrap();
				let input = fields.account_signing_input();
				let signature =
					self.certifier.account.sign_simple(ACCOUNT_SIGNING_CONTEXT, &input).to_bytes();
				live.advertisement = Some(fields.authenticate(signature, issued_at).unwrap());
				Ok(())
			})
			.unwrap();
	}

	/// Moves this endpoint's clock forward, and no other's.
	fn advance(&self, seconds: u64) {
		let inner = &self.signaling.inner;
		inner
			.with_live(|live, now| {
				live.clock = EffectiveClock::new(now + seconds, inner.origin.elapsed());
				Ok(())
			})
			.unwrap();
	}

	/// The messages for this endpoint in `store` that it has not read yet.
	pub fn receive(&self, store: &Store) -> Vec<AuthenticatedMediaMessage> {
		let inner = &self.signaling.inner;
		inner.receive(page(&store.lock().unwrap())).unwrap();
		let events = std::mem::take(&mut inner.state.lock().unwrap().events);
		events
			.into_iter()
			.filter_map(|event| match event {
				MediaSignalingEvent::Message(message) => Some(*message),
				_ => None,
			})
			.collect()
	}

	/// Keeps the endpoint connected and renewed, as a started one is.
	async fn run(&self) {
		let inner = self.signaling.inner.clone();
		let (connection, subscription) = inner.reconnect().await.unwrap();
		Spawner::for_test().spawn(async move {
			let _ = inner.drive(connection, subscription).await;
		});
	}

	fn certifications(&self) -> u32 {
		self.certifier.asked.load(Ordering::SeqCst)
	}

	fn registered(&self) -> u32 {
		*self.registrations.lock().unwrap()
	}

	async fn find(&self, peer: &Endpoint) -> VerifiedAdvertisement {
		let found =
			self.signaling.lookup(&peer.identity(), &CallContext::default()).await.unwrap();
		found.into_iter().next().unwrap()
	}

	/// Occupy the other slot that discovery shares with the paired SSO catalog.
	async fn publish_catalog(&self) {
		let inner = &self.signaling.inner;
		let expires_at = self.signaling.now().unwrap() + MAX_PACKET_LIFETIME;
		let statement = inner.sign(None, vec![1], [42; 32], expires_at).unwrap();
		let connection =
			inner.with_live(|live, _| Ok(live.connection.clone().unwrap())).unwrap();
		inner.submit(&connection, &statement, None).await.unwrap();
	}

	async fn send_all(&self, recipient: &VerifiedAdvertisement, count: u8) {
		for packet in 0..count {
			self.signaling.send(recipient, &[packet], &CallContext::default()).await.unwrap();
		}
	}
}

fn answer_rpc(
	store: Store,
	registrations: Arc<Mutex<u32>>,
	(identity_key, identity_slots): ([u8; 32], usize),
	product_key: [u8; 32],
) -> impl Fn(&str) -> Vec<String> + Send + Sync {
	move |request| {
		let request: Value = serde_json::from_str(request).unwrap();
		let id = request["id"].as_str().unwrap();
		let answer = |result: Value| {
			serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
		};
		let hex_param = |value: &Value| hex::decode(&value.as_str().unwrap()[2..]).unwrap();
		match request["method"].as_str().unwrap() {
			"chain_getBlockHash" => vec![answer("0x00".into())],
			"state_getStorage" => {
				assert_eq!(
					hex_param(&request["params"][0]),
					statement_allowance_key(&product_key)
				);
				let registered = *registrations.lock().unwrap();
				let capacity = (2 * registered, 51_200 * registered).encode();
				vec![answer(format!("0x{}", hex::encode(capacity)).into())]
			},
			"statement_submit" => {
				let statement = hex_param(&request["params"][0]);
				let signer = decode_verified_statement_data(&statement, None).unwrap().signer;
				let slots = if signer == identity_key {
					identity_slots
				} else {
					assert_eq!(signer, product_key);
					2 * *registrations.lock().unwrap() as usize
				};
				if slots == 0 {
					return vec![answer(
						serde_json::json!({ "status": "rejected", "reason": "noAllowance" }),
					)];
				}
				let mut store = store.lock().unwrap();
				if store.contains(&statement) {
					return vec![answer(serde_json::json!({ "status": "known" }))];
				}
				let used = store.iter().filter(|kept| signed_by(kept, signer)).count();
				if used >= slots {
					return vec![answer(
						serde_json::json!({ "status": "rejected", "reason": { "accountFull": {} } }),
					)];
				}
				store.push(statement);
				vec![answer(serde_json::json!({ "status": "new" }))]
			},
			"statement_subscribeStatement" => {
				let topic = hex_param(&request["params"][0]["matchAll"][0]);
				let matching = store
					.lock()
					.unwrap()
					.iter()
					.filter(|statement| {
						let topics = decode_signed_statement(statement).unwrap().topics;
						topics.iter().any(|kept| kept[..] == topic[..])
					})
					.cloned()
					.collect();
				vec![subscribe_ack_frame(id, "snapshot"), new_statements_frame("snapshot", matching)]
			},
			_ => Vec::new(),
		}
	}
}

fn signed_by(statement: &[u8], signer: [u8; 32]) -> bool {
	decode_verified_statement_data(statement, Some(signer)).is_ok()
}

#[test]
fn a_paired_call_keeps_every_packet_of_both_sides() {
	futures::executor::block_on(async {
		let store = Store::default();
		let caller = Endpoint::published(1, Wallet::Grants, &store).await;
		let callee = Endpoint::published(2, Wallet::Grants, &store).await;
		let (to_callee, to_caller) = (caller.find(&callee).await, callee.find(&caller).await);
		let cx = CallContext::default();
		caller.signaling.prepare_calling(&cx, 0).await.unwrap();
		callee.signaling.prepare_calling(&cx, 0).await.unwrap();
		callee.signaling.require_calling(&cx, 0).await.unwrap();

		caller.send_all(&to_callee, 10).await;
		callee.send_all(&to_caller, 9).await;

		let kept = store.lock().unwrap().clone();
		let count = |signer| kept.iter().filter(|statement| signed_by(statement, signer)).count();
		assert_eq!(
			[
				count(caller.identity_key),
				count(callee.identity_key),
				count(caller.product_key),
				count(callee.product_key)
			],
			[1, 1, 10, 9]
		);
		callee.signaling.inner.receive(page(&kept[2..12])).unwrap();
		caller.signaling.inner.receive(page(&kept[12..])).unwrap();
		assert_eq!((drain(&caller.signaling.inner), drain(&callee.signaling.inner)), (9, 10));
	});
}

/// A paired key already carries the endpoint and the SSO catalog. Starting
/// without a product grant must neither spend its quota nor break discovery.
#[test]
fn a_cold_paired_caller_never_submits_packets_with_the_bootstrap_key() {
	futures::executor::block_on(async {
		let store = Store::default();
		let caller = Endpoint::published(1, Wallet::Grants, &store).await;
		let callee = Endpoint::published(2, Wallet::Grants, &store).await;
		caller.publish_catalog().await;
		let recipient = caller.find(&callee).await;
		let cx = CallContext::default();

		let cold = caller.signaling.send(&recipient, &[1], &cx).await;

		assert_eq!(cold, Err(MediaSignalingError::PermissionRequired));
		assert_eq!(caller.registered(), 0);
		assert_eq!(callee.receive(&store).len(), 0);
		caller.signaling.prepare_calling(&cx, 0).await.unwrap();
		caller.send_all(&recipient, 10).await;
		assert_eq!(callee.receive(&store).len(), 10);
	});
}

/// When a packet definitively loses its allowance, discovery stays online and
/// answering must recheck capacity instead of trusting the previous result.
#[test]
fn a_lost_packet_allowance_is_rechecked_without_requesting_approval() {
	futures::executor::block_on(async {
		let store = Store::default();
		let caller = Endpoint::published(1, Wallet::Grants, &store).await;
		let callee = Endpoint::published(2, Wallet::NeverAnswers, &store).await;
		let recipient = callee.find(&caller).await;
		let cx = CallContext::default();
		*callee.registrations.lock().unwrap() = 6;
		// Answer directly from the kept grant, without ever placing a call.
		callee.signaling.require_calling(&cx, 0).await.unwrap();
		*callee.registrations.lock().unwrap() = 0;

		assert_eq!(
			callee.signaling.send(&recipient, &[1], &cx).await,
			Err(MediaSignalingError::Unavailable),
		);
		assert_eq!(
			callee.signaling.require_calling(&cx, 0).await,
			Err(MediaSignalingError::InsufficientIncomingCapacity),
		);
		assert_eq!(callee.registered(), 0);
		caller.find(&callee).await;

		// External renewal of the kept grant restores the same connection; the
		// receiving device still has not started any allocation.
		*callee.registrations.lock().unwrap() = 6;
		callee.signaling.require_calling(&cx, 0).await.unwrap();
		callee.send_all(&recipient, 1).await;
		assert_eq!(caller.receive(&store).len(), 1);
		assert_eq!(callee.registered(), 6);
	});
}

#[test]
fn a_reconnect_submits_the_published_advertisement_again() {
	futures::executor::block_on(async {
		let store = Store::default();
		let endpoint = Endpoint::published(1, Wallet::Grants, &store).await;
		endpoint.publish_catalog().await;
		let published = store.lock().unwrap().clone();

		let reconnected = endpoint.signaling.inner.reconnect().await;

		assert!(reconnected.is_ok());
		assert_eq!(*store.lock().unwrap(), published);
	});
}

#[test]
fn an_account_holder_that_signs_packets_asks_for_no_allowance() {
	futures::executor::block_on(async {
		let store = Store::default();
		let caller = Endpoint::published(1, Wallet::SignsPackets, &store).await;
		let callee = Endpoint::published(2, Wallet::SignsPackets, &store).await;
		let to_callee = caller.find(&callee).await;

		caller.signaling.prepare_calling(&CallContext::default(), 0).await.unwrap();
		caller.send_all(&to_callee, 4).await;

		let kept = store.lock().unwrap();
		assert!(kept[2..].iter().all(|statement| signed_by(statement, caller.identity_key)));
		assert_eq!((kept.len(), caller.registered()), (6, 0));
	});
}

#[test]
fn a_refused_increase_resumes_from_what_was_registered() {
	futures::executor::block_on(async {
		let resumed = Arc::new(AtomicBool::new(false));
		let endpoint =
			Endpoint::published(1, Wallet::DeclinesAfter(3, resumed.clone()), &Store::default())
				.await;
		let cx = CallContext::default();

		let refused = endpoint.signaling.prepare_calling(&cx, 0).await;
		let answering = endpoint.signaling.require_calling(&cx, 0).await;

		assert_eq!(
			(refused, answering, endpoint.registered()),
			(
				Err(MediaSignalingError::PermissionRequired),
				Err(MediaSignalingError::InsufficientIncomingCapacity),
				3
			)
		);
		resumed.store(true, Ordering::SeqCst);
		endpoint.signaling.prepare_calling(&cx, 0).await.unwrap();
		endpoint.signaling.require_calling(&cx, 0).await.unwrap();
		assert_eq!(endpoint.registered(), 6);
	});
}

#[test]
fn an_increase_served_from_an_owed_slot_is_not_taken_for_a_refusal() {
	futures::executor::block_on(async {
		let wallet = Wallet::ServesOwedSlotFirst(AtomicBool::new(false));
		let endpoint = Endpoint::published(1, wallet, &Store::default()).await;

		let prepared = endpoint.signaling.prepare_calling(&CallContext::default(), 0).await;

		assert_eq!((prepared, endpoint.registered()), (Ok(()), 6));
	});
}

#[test]
fn cancelling_a_setup_withdraws_the_review_from_the_wallet() {
	futures::executor::block_on(async {
		let endpoint = Endpoint::published(1, Wallet::NeverAnswers, &Store::default()).await;
		let cx = CallContext::default();

		let (prepared, ()) =
			futures::join!(endpoint.signaling.prepare_calling(&cx, 0), async {
				futures_timer::Delay::new(Duration::from_millis(100)).await;
				cx.cancel().cancel();
			});

		assert_eq!(prepared, Err(MediaSignalingError::Closed));
		assert!(endpoint.withdrawn.load(Ordering::SeqCst));
	});
}

/// The account of a paired host is full with its advertisement, so a refusal
/// it signed would never reach the caller.
#[test]
fn a_refusal_before_any_setup_is_signed_with_the_kept_allowance() {
	futures::executor::block_on(async {
		let store = Store::default();
		let caller = Endpoint::published(1, Wallet::Grants, &store).await;
		let callee = Endpoint::published(2, Wallet::Grants, &store).await;
		let to_caller = callee.find(&caller).await;
		*callee.registrations.lock().unwrap() = 1;

		callee.send_all(&to_caller, 1).await;

		assert!(signed_by(store.lock().unwrap().last().unwrap(), callee.product_key));
		assert_eq!(callee.registered(), 1);
	});
}

#[test]
fn six_slow_registrations_fit_one_setup() {
	futures::executor::block_on(async {
		let wallet = Wallet::GrantsSlowly(Duration::from_secs(40));
		let endpoint = Endpoint::published(1, wallet, &Store::default()).await;

		let prepared = endpoint.signaling.prepare_calling(&CallContext::default(), 0).await;

		assert_eq!((prepared, endpoint.registered()), (Ok(()), 6));
	});
}

#[test]
fn an_unanswered_wallet_leaves_the_endpoint_reachable() {
	futures::executor::block_on(async {
		for wallet in [Wallet::Declines, Wallet::NeverAnswers] {
			let silent = matches!(wallet, Wallet::NeverAnswers);
			let store = Store::default();
			let endpoint = Endpoint::published(1, wallet, &store).await;
			let mut cx = CallContext::default();
			cx.set_timeout(Duration::from_millis(200));

			let prepared = endpoint.signaling.prepare_calling(&cx, 0).await;

			assert_eq!(prepared, Err(MediaSignalingError::PermissionRequired));
			assert_eq!(endpoint.withdrawn.load(Ordering::SeqCst), silent);
			assert!(endpoint.signaling.inner.reconnect().await.is_ok());
			assert_eq!(store.lock().unwrap().len(), 1);
		}
	});
}

/// A cold paired device asks the phone through the ordinary reviewed request.
/// The same pending approval must neither delay answering nor survive a timeout.
#[test]
fn a_cold_paired_setup_is_reviewed_and_withdrawn_without_delaying_answer() {
	let (config, product) = runtime_config("vox.dot");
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
	let services = RuntimeServices::new(
		platform.clone(),
		config.host.host_info.clone(),
		config.stack.clone(),
		Spawner::for_test(),
	);
	let pairing = PairingHost::new(services.clone(), config);
	let paired = sso_session_info();
	futures::executor::block_on(
		pairing.session().set_connected_session_for_tests(paired.clone()),
	);
	let authority = pairing.accounts().clone();
	let session = authority.current_session().unwrap();
	let (secrets, advertisement) = endpoint(1, current_unix_secs());
	let signaling = MediaSignaling {
		inner: Inner::new(services, authority, product, session, advertisement.identity(), secrets),
	};
	let timeout = Duration::from_secs(2);
	let mut cx = CallContext::default();
	cx.set_timeout(timeout);
	let (prepared, answer, submitted) = std::thread::scope(|threads| {
		let prepare = threads.spawn(|| {
			futures::executor::block_on(signaling.prepare_calling(&cx, 0))
		});
		let submitted = submitted_remote_message(&platform, &paired);
		let answer = signaling.require_calling(&CallContext::default(), 0).now_or_never();
		cx.cancel().cancel_with_reason(CancellationReason::TimedOut { timeout });
		(prepare.join().unwrap(), answer, submitted)
	});

	assert_eq!(prepared, Err(MediaSignalingError::PermissionRequired));
	assert_eq!(answer, Some(Err(MediaSignalingError::InsufficientIncomingCapacity)));
	let RemoteMessageData::V1(v1::RemoteMessage::ResourceAllocationRequest(request)) =
		submitted.data
	else {
		panic!("expected the phone's reviewed resource allocation request");
	};
	assert_eq!(request.calling_product_id, "vox.dot");
	assert_eq!(
		request.resources,
		[truapi::latest::AllocatableResource::StatementStoreAllowance],
	);
	assert_eq!(request.on_existing, OnExistingAllowancePolicy::Ignore);
	let withdrawn = || withdrawn_requests(&platform, &paired);
	wait_until(|| !withdrawn().is_empty(), "wallet review was not withdrawn");
	assert_eq!(withdrawn(), [submitted.message_id]);
}

#[test]
fn a_permission_changed_since_it_was_read_prepares_nothing() {
	futures::executor::block_on(async {
		let endpoint = Endpoint::published(1, Wallet::Grants, &Store::default()).await;
		let identity = endpoint.identity();
		endpoint.services.advance_permission_revision(
			&"vox.dot".parse().unwrap(),
			&PermissionAuthorizationRequest::Calling {
				network: identity.network,
				account: identity.account,
			},
		);

		let prepared = endpoint.signaling.prepare_calling(&CallContext::default(), 0).await;

		assert_eq!(
			(prepared, endpoint.registered()),
			(Err(MediaSignalingError::PermissionRequired), 0)
		);
	});
}

/// A locked phone answers nothing, which is no reason to drop a connection
/// that works.
#[test]
fn a_wallet_that_does_not_renew_is_asked_again_later_over_the_same_connection() {
	futures::executor::block_on(async {
		let store = Store::default();
		let endpoint = Endpoint::published(1, Wallet::Grants, &store).await;
		let published = store.lock().unwrap().clone();
		endpoint.certifier.silent.store(true, Ordering::SeqCst);
		endpoint.run().await;

		endpoint.age(RENEW_AFTER);
		wait_until(|| endpoint.certifications() == 1, "the certificate is renewed");
		futures_timer::Delay::new(RETRY_DELAY * 3).await;
		assert_eq!(endpoint.certifications(), 1, "one tick is too soon to ask again");
		endpoint.advance(RENEWAL_RETRY);
		wait_until(|| endpoint.certifications() == 2, "the wallet is asked again");

		let state = endpoint.signaling.inner.state.lock().unwrap();
		assert_eq!((state.events.len(), state.terminal), (0, None));
		assert_eq!(*store.lock().unwrap(), published);
	});
}

#[test]
fn an_expired_endpoint_stays_connected_and_is_found_again_once_the_wallet_answers() {
	futures::executor::block_on(async {
		let store = Store::default();
		let endpoint = Endpoint::published(1, Wallet::SignsPackets, &store).await;
		let published = store.lock().unwrap().clone();
		endpoint.certifier.silent.store(true, Ordering::SeqCst);
		endpoint.age(MAX_ADVERTISEMENT_LIFETIME);
		let (_, recipient) = endpoint_of(&account(2), NETWORK, endpoint.signaling.now().unwrap());

		endpoint.run().await;
		wait_until(|| endpoint.certifications() == 1, "the certificate is renewed");
		let unsent = endpoint.signaling.send(&recipient, &[1], &CallContext::default()).await;
		assert_eq!(unsent, Err(MediaSignalingError::CertificateExpired));
		assert_eq!(*store.lock().unwrap(), published);

		endpoint.certifier.silent.store(false, Ordering::SeqCst);
		endpoint.advance(RENEWAL_RETRY);
		wait_until(|| endpoint.signaling.advertisement().is_ok(), "the endpoint is reachable");
		endpoint.signaling.send(&recipient, &[1], &CallContext::default()).await.unwrap();
	});
}
