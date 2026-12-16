use super::*;
use futures::lock::Mutex;
use std::{
	collections::HashMap,
	sync::{
		LazyLock,
		atomic::{AtomicUsize, Ordering},
	},
};
use strum::VariantArray;
use truapi::{latest::RemotePermission, v01, v01::GenericError};

/// Resolves a device capability as the media and camera APIs do, saving the
/// answer through the snapshot the question was asked on.
async fn check_or_prompt_device<S: CoreStorage + ?Sized, P: Permissions + ?Sized>(
	service: &PermissionsService<'_, S, P>,
	permission: HostDevicePermissionRequest,
) -> Result<PermissionAuthorizationStatus, GenericError> {
	service
		.check_or_prompt_device_fenced(permission, |snapshot, decision| async move {
			service
				.record_permission_decision_if_unchanged(&snapshot, decision, false)
				.await
		})
		.await
}

static PRODUCT: LazyLock<ProductContext> =
	LazyLock::new(|| ProductContext::new(ProductId::for_test("product.dot")));

static OTHER_PRODUCT: LazyLock<ProductContext> =
	LazyLock::new(|| ProductContext::new(ProductId::for_test("other.dot")));

static PEOPL_APP: LazyLock<ProductContext> =
	LazyLock::new(|| ProductContext::new(ProductId::for_test("app.peopl.dot")));

/// The stack every service here runs on: `dot`, the TLD of their products.
static STACK: LazyLock<Stack> = LazyLock::new(crate::test_support::dot_test_stack);

static PEOPL: LazyLock<ProductContext> =
	LazyLock::new(|| ProductContext::new(ProductId::for_test("peopl.dot")));

#[derive(Default)]
struct MemStorage {
	changes: std::sync::Mutex<Vec<CoreStorageKey>>,
	inner: Mutex<HashMap<String, Vec<u8>>>,
}

#[async_trait::async_trait]
impl CoreStorage for MemStorage {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, v01::GenericError> {
		Ok(self.inner.lock().await.get(&test_key(key)).cloned())
	}
	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), v01::GenericError> {
		self.inner.lock().await.insert(test_key(key), value);
		Ok(())
	}
	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), v01::GenericError> {
		self.inner.lock().await.remove(&test_key(key));
		Ok(())
	}
	async fn compare_exchange_core_storage(
		&self,
		key: CoreStorageKey,
		expected: Option<Vec<u8>>,
		replacement: Vec<u8>,
		notify_on_success: bool,
	) -> Result<bool, GenericError> {
		let encoded = test_key(key.clone());
		let mut storage = self.inner.lock().await;
		if storage.get(&encoded) != expected.as_ref() {
			return Ok(false);
		}
		storage.insert(encoded, replacement);

		drop(storage);
		if notify_on_success {
			self.core_storage_changed(key);
		}
		Ok(true)
	}

	fn core_storage_changed(&self, key: CoreStorageKey) {
		self.changes.lock().expect("changes mutex poisoned").push(key);
	}
}

fn test_key(key: CoreStorageKey) -> String {
	hex::encode(key.encode())
}

#[test]
fn concurrent_remote_operations_recheck_the_first_decision() {
	futures::executor::block_on(async {
		for request in [
			remote_domains(&["cdn.example.com"]),
			RemotePermissionRequest { permission: RemotePermission::WebRtc },
		] {
			for (decision, first_status, second_status, calls) in [
				(
					PermissionDecision::AllowAlways,
					PermissionAuthorizationStatus::Authorized,
					PermissionAuthorizationStatus::Authorized,
					1,
				),
				(
					PermissionDecision::Deny,
					PermissionAuthorizationStatus::Denied,
					PermissionAuthorizationStatus::Denied,
					1,
				),
				(
					PermissionDecision::AllowOnce,
					PermissionAuthorizationStatus::Authorized,
					PermissionAuthorizationStatus::Denied,
					2,
				),
			] {
				let storage = MemStorage::default();
				let prompt =
					ScriptedPrompt::decisions(vec![], vec![PermissionDecision::Deny, decision]);
				let grants = Arc::default();
				let sdk = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
					.with_temporary_permissions(Arc::clone(&grants));
				let native = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
					.with_temporary_permissions(grants);
				let pending_answer = prompt.remote_answers.lock().await;
				let mut first = Box::pin(sdk.authorize_remote(request.clone()));
				let mut second = Box::pin(native.authorize_remote(request.clone()));

				assert!(futures::poll!(&mut first).is_pending());
				assert!(futures::poll!(&mut second).is_pending());
				drop(pending_answer);

				assert_eq!(
					(
						first.await.unwrap(),
						second.await.unwrap(),
						prompt.remote_calls.load(Ordering::SeqCst),
					),
					(first_status, second_status, calls),
				);
			}
		}
	});
}

#[test]
fn concurrent_device_operations_reuse_a_persisted_decision() {
	futures::executor::block_on(async {
		for (decision, expected) in [
			(PermissionDecision::AllowAlways, PermissionAuthorizationStatus::Authorized),
			(PermissionDecision::Deny, PermissionAuthorizationStatus::Denied),
		] {
			let storage = MemStorage::default();
			let prompt =
				ScriptedPrompt::decisions(vec![PermissionDecision::Deny, decision], vec![]);
			let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
			let pending_answer = prompt.device_answers.lock().await;
			let mut first = Box::pin(service.authorize_device(HostDevicePermissionRequest::Camera));
			let mut second =
				Box::pin(service.authorize_device(HostDevicePermissionRequest::Camera));

			assert!(futures::poll!(&mut first).is_pending());
			assert!(futures::poll!(&mut second).is_pending());
			drop(pending_answer);

			assert_eq!(
				(
					first.await.unwrap(),
					second.await.unwrap(),
					prompt.device_calls.load(Ordering::SeqCst),
				),
				(expected, expected, 1),
			);
		}
	});
}

#[test]
fn cancelling_a_prompt_releases_waiting_operations_without_blocking_other_products() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowAlways]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let request = remote_domains(&["cdn.example.com"]);
		let pending_answer = prompt.remote_answers.lock().await;
		let mut cancelled = Box::pin(service.authorize_remote(request.clone()));
		let mut waiting = Box::pin(service.authorize_remote(request.clone()));
		assert!(futures::poll!(&mut cancelled).is_pending());
		assert!(futures::poll!(&mut waiting).is_pending());

		let other_prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowAlways]);
		let other = PermissionsService::new(&storage, &other_prompt, &OTHER_PRODUCT, &STACK);
		let mut independent = Box::pin(other.authorize_remote(request));
		assert_eq!(
			futures::poll!(&mut independent),
			std::task::Poll::Ready(Ok(PermissionAuthorizationStatus::Authorized)),
		);

		drop(cancelled);
		drop(pending_answer);
		assert_eq!(
			(waiting.await.unwrap(), prompt.remote_calls.load(Ordering::SeqCst)),
			(PermissionAuthorizationStatus::Authorized, 2),
		);
	});
}

#[test]
fn an_upfront_one_use_grant_is_shared_with_one_operation_but_never_persisted() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(
			vec![],
			vec![PermissionDecision::Deny, PermissionDecision::AllowOnce],
		);
		let grants = Arc::default();
		let sdk = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
			.with_temporary_permissions(Arc::clone(&grants));
		let operation = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
			.with_temporary_permissions(Arc::clone(&grants));
		let other_product = PermissionsService::new(&storage, &prompt, &OTHER_PRODUCT, &STACK)
			.with_temporary_permissions(grants);
		let other_execution = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let request = remote_domains(&["api.example.com"]);
		let requested = sdk.check_or_prompt_remote(request.clone()).await.unwrap();
		assert_eq!(
			(
				requested,
				sdk.peek_remote(&request).await.unwrap(),
				other_product.peek_remote(&request).await.unwrap(),
				other_execution.peek_remote(&request).await.unwrap(),
				storage.inner.lock().await.len(),
			),
			(
				PermissionAuthorizationStatus::Authorized,
				PermissionAuthorizationStatus::Authorized,
				PermissionAuthorizationStatus::NotDetermined,
				PermissionAuthorizationStatus::NotDetermined,
				0,
			),
		);
		let first = operation.authorize_remote(request.clone()).await.unwrap();
		let second = operation.authorize_remote(request).await.unwrap();
		assert_eq!(
			(first, second, prompt.remote_calls.load(Ordering::SeqCst)),
			(PermissionAuthorizationStatus::Authorized, PermissionAuthorizationStatus::Denied, 2,),
		);
	});
}

#[test]
fn a_denied_bundle_preserves_one_use_grants_for_a_later_operation() {
	futures::executor::block_on(async {
		for prompt_denial in [false, true] {
			let storage = MemStorage::default();
			let prompt = ScriptedPrompt::decisions(
				vec![],
				vec![PermissionDecision::Deny, PermissionDecision::AllowOnce],
			);
			let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
			let granted = remote_domains(&["api.example.com"]);
			service.check_or_prompt_remote(granted.clone()).await.unwrap();
			if !prompt_denial {
				service
					.set_authorization_status(
						&PermissionAuthorizationRequest::Remote(remote_domains(&["blocked.com"])),
						PermissionAuthorizationStatus::Denied,
					)
					.await
					.unwrap();
			}
			let denied = service
				.authorize_remote(remote_domains(&["api.example.com", "blocked.com"]))
				.await
				.unwrap();
			let next = service
				.authorize_remote(remote_domains(&["api.example.com", "API.EXAMPLE.COM."]))
				.await
				.unwrap();
			assert_eq!(
				(denied, next, service.peek_remote(&granted).await.unwrap()),
				(
					PermissionAuthorizationStatus::Denied,
					PermissionAuthorizationStatus::Authorized,
					PermissionAuthorizationStatus::NotDetermined,
				),
			);
		}
	});
}

#[test]
fn concurrent_operations_cannot_share_a_one_use_wildcard_grant() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(
			vec![],
			vec![PermissionDecision::Deny, PermissionDecision::AllowOnce],
		);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		service
			.check_or_prompt_remote(remote_domains(&["*.example.com"]))
			.await
			.unwrap();
		let (first, second) = futures::join!(
			service.authorize_remote(remote_domains(&["deep.a.example.com"])),
			service.authorize_remote(remote_domains(&["deeper.deep.b.example.com"])),
		);
		assert_eq!(
			(first.unwrap(), second.unwrap(), prompt.remote_calls.load(Ordering::SeqCst)),
			(PermissionAuthorizationStatus::Authorized, PermissionAuthorizationStatus::Denied, 2,),
		);
	});
}

#[test]
fn a_one_use_answer_to_an_operation_is_consumed_by_that_operation() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(
			vec![PermissionDecision::AllowOnce],
			vec![PermissionDecision::AllowOnce],
		);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let remote = remote_domains(&["api.example.com"]);
		let device = HostDevicePermissionRequest::Camera;
		assert_eq!(
			(
				service.authorize_remote(remote.clone()).await.unwrap(),
				service.peek_remote(&remote).await.unwrap(),
				service.authorize_device(device).await.unwrap(),
				service.peek_device(&device).await.unwrap(),
				storage.inner.lock().await.len(),
			),
			(
				PermissionAuthorizationStatus::Authorized,
				PermissionAuthorizationStatus::NotDetermined,
				PermissionAuthorizationStatus::Authorized,
				PermissionAuthorizationStatus::NotDetermined,
				// A generation tombstone is persisted, never the one-use grant.
				1,
			),
		);
	});
}

#[test]
fn blessed_domains_need_no_prompt_but_explicit_denials_still_apply() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		for domain in BLESSED_REMOTE_DOMAINS {
			let request = remote_domains(&[domain]);
			let granted = service.authorize_remote(request.clone()).await.unwrap();
			service
				.set_authorization_status(
					&PermissionAuthorizationRequest::Remote(request.clone()),
					PermissionAuthorizationStatus::Denied,
				)
				.await
				.unwrap();
			assert_eq!(
				(granted, service.authorize_remote(request).await.unwrap()),
				(PermissionAuthorizationStatus::Authorized, PermissionAuthorizationStatus::Denied,),
			);
		}
		assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
	});
}

#[test]
fn blessed_domains_do_not_consume_a_one_use_grant_for_other_hosts() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowOnce]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let wildcard = remote_domains(&["*"]);
		service.check_or_prompt_remote(wildcard.clone()).await.unwrap();
		let blessed = service
			.authorize_remote(remote_domains(&[BLESSED_REMOTE_DOMAINS[0]]))
			.await
			.unwrap();
		let still_available = service.peek_remote(&wildcard).await.unwrap();
		let other = service.authorize_remote(remote_domains(&["other.com"])).await.unwrap();
		assert_eq!(
			(blessed, still_available, other, service.peek_remote(&wildcard).await.unwrap()),
			(
				PermissionAuthorizationStatus::Authorized,
				PermissionAuthorizationStatus::Authorized,
				PermissionAuthorizationStatus::Authorized,
				PermissionAuthorizationStatus::NotDetermined,
			),
		);
	});
}

#[test]
fn a_one_use_exception_to_a_denial_is_consumed_even_for_a_blessed_domain() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowOnce]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		service
			.check_or_prompt_remote(remote_domains(&["*.googleapis.com"]))
			.await
			.unwrap();
		service
			.set_authorization_status(
				&PermissionAuthorizationRequest::Remote(remote_domains(&["*"])),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();
		let request = remote_domains(&["fonts.googleapis.com"]);
		assert_eq!(
			(
				service.authorize_remote(request.clone()).await.unwrap(),
				service.authorize_remote(request).await.unwrap(),
				prompt.remote_calls.load(Ordering::SeqCst),
			),
			(PermissionAuthorizationStatus::Authorized, PermissionAuthorizationStatus::Denied, 1,),
		);
	});
}

#[test]
fn resetting_a_permission_removes_its_temporary_grant() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowOnce]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let request = remote_domains(&["api.example.com"]);
		service.check_or_prompt_remote(request.clone()).await.unwrap();
		service
			.set_authorization_status(
				&PermissionAuthorizationRequest::Remote(request.clone()),
				PermissionAuthorizationStatus::NotDetermined,
			)
			.await
			.unwrap();
		assert_eq!(
			service.peek_remote(&request).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
	});
}

struct ScriptedPrompt {
	device_answers: Mutex<Vec<PermissionDecision>>,
	remote_answers: Mutex<Vec<PermissionDecision>>,
	device_calls: AtomicUsize,
	remote_calls: AtomicUsize,
	/// Domain bundles the remote callback was actually asked about, in call
	/// order, so a test can assert which subset reached the user.
	remote_domains_asked: Mutex<Vec<Vec<String>>>,
	calling_answers: Mutex<Vec<Result<bool, GenericError>>>,
	calling_reviews: Mutex<Vec<CallingReview>>,
}

impl ScriptedPrompt {
	fn new(device_answers: Vec<bool>, remote_answers: Vec<bool>) -> Self {
		let decision = |granted| {
			if granted { PermissionDecision::AllowAlways } else { PermissionDecision::Deny }
		};
		Self::decisions(
			device_answers.into_iter().map(decision).collect(),
			remote_answers.into_iter().map(decision).collect(),
		)
	}

	fn decisions(
		device_answers: Vec<PermissionDecision>,
		remote_answers: Vec<PermissionDecision>,
	) -> Self {
		Self {
			device_answers: Mutex::new(device_answers),
			remote_answers: Mutex::new(remote_answers),
			device_calls: AtomicUsize::new(0),
			remote_calls: AtomicUsize::new(0),
			remote_domains_asked: Mutex::new(Vec::new()),
			calling_answers: Mutex::new(Vec::new()),
			calling_reviews: Mutex::new(Vec::new()),
		}
	}

	fn with_calling_answers(mut self, answers: Vec<Result<bool, GenericError>>) -> Self {
		self.calling_answers = Mutex::new(answers);
		self
	}

	fn domains_asked(&self) -> Vec<Vec<String>> {
		futures::executor::block_on(self.remote_domains_asked.lock()).clone()
	}
}

#[async_trait::async_trait]
impl Permissions for ScriptedPrompt {
	async fn device_permission(
		&self,
		_product: &ProductContext,
		_request: HostDevicePermissionRequest,
	) -> Result<PermissionDecision, GenericError> {
		self.device_calls.fetch_add(1, Ordering::SeqCst);
		let decision = self
			.device_answers
			.lock()
			.await
			.pop()
			.expect("ScriptedPrompt ran out of device answers");
		Ok(decision)
	}

	async fn remote_permission(
		&self,
		_product: &ProductContext,
		request: RemotePermissionRequest,
	) -> Result<PermissionDecision, GenericError> {
		self.remote_calls.fetch_add(1, Ordering::SeqCst);
		if let RemotePermission::Remote { domains } = &request.permission {
			self.remote_domains_asked.lock().await.push(domains.clone());
		}
		let decision = self
			.remote_answers
			.lock()
			.await
			.pop()
			.expect("ScriptedPrompt ran out of remote answers");
		Ok(decision)
	}
}

#[async_trait::async_trait]
impl UserConfirmation for ScriptedPrompt {
	async fn confirm_permission(
		&self,
		_review: UserConfirmationReview,
	) -> Result<PermissionDecision, GenericError> {
		Ok(self.remote_answers.lock().await.remove(0))
	}

	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, GenericError> {
		let UserConfirmationReview::Calling(review) = review else {
			panic!("unexpected confirmation review");
		};
		self.calling_reviews.lock().await.push(review);
		self.calling_answers
			.lock()
			.await
			.pop()
			.expect("ScriptedPrompt ran out of calling answers")
	}
}

/// OS status source, scripted per capability so a test can deny one
/// capability while another stays granted.
struct ScriptedStatus {
	answers: Vec<(HostDevicePermissionRequest, DevicePermissionStatus)>,
	/// Answer for any capability `answers` does not name. `None` fails the
	/// query instead, standing in for a busy host or a dropped IPC.
	fallback: Option<DevicePermissionStatus>,
	asked: Mutex<Vec<HostDevicePermissionRequest>>,
}

impl ScriptedStatus {
	fn always(status: DevicePermissionStatus) -> Self {
		Self { answers: Vec::new(), fallback: Some(status), asked: Mutex::new(Vec::new()) }
	}

	fn per_capability(
		answers: Vec<(HostDevicePermissionRequest, DevicePermissionStatus)>,
		fallback: DevicePermissionStatus,
	) -> Self {
		Self { answers, fallback: Some(fallback), asked: Mutex::new(Vec::new()) }
	}

	fn failing() -> Self {
		Self { answers: Vec::new(), fallback: None, asked: Mutex::new(Vec::new()) }
	}

	fn asked(&self) -> Vec<HostDevicePermissionRequest> {
		futures::executor::block_on(self.asked.lock()).clone()
	}
}

#[async_trait::async_trait]
impl PermissionStatusHost for ScriptedStatus {
	async fn device_permission_status(
		&self,
		request: HostDevicePermissionRequest,
	) -> Result<DevicePermissionStatus, GenericError> {
		self.asked.lock().await.push(request);
		if let Some((_, status)) =
			self.answers.iter().find(|(capability, _)| *capability == request)
		{
			return Ok(*status);
		}
		self.fallback
			.ok_or_else(|| v01::GenericError { reason: "status channel unavailable".to_string() })
	}
}

/// Persist a product-scoped grant for `capability` the way a first
/// successful request does, with no OS status source involved.
fn grant_stored(storage: &MemStorage, capability: HostDevicePermissionRequest) {
	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let service = PermissionsService::new(storage, &prompt, &PRODUCT, &STACK);
	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(&service, capability)).unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
}

fn remote_domains(domains: &[&str]) -> RemotePermissionRequest {
	RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: domains.iter().map(|domain| domain.to_string()).collect(),
		},
	}
}

#[test]
fn check_or_prompt_device_caches_grant() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let first = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();
	let second = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();

	assert_eq!(first, PermissionAuthorizationStatus::Authorized);
	assert_eq!(second, PermissionAuthorizationStatus::Authorized);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn check_or_prompt_remote_caches_denial() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![false]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let request = RemotePermissionRequest { permission: RemotePermission::ChainSubmit };
	let first =
		futures::executor::block_on(service.check_or_prompt_remote(request.clone())).unwrap();
	let second = futures::executor::block_on(service.check_or_prompt_remote(request)).unwrap();

	assert_eq!(first, PermissionAuthorizationStatus::Denied);
	assert_eq!(second, PermissionAuthorizationStatus::Denied);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 1);
}

/// The defect this storage model exists to fix: a product grants a bundle,
/// then enforcement asks about one host in it. Keying the bundle as a set
/// made that lookup miss and re-prompt, so a granted domain read as
/// undecided forever.
#[test]
fn a_bundle_grant_is_visible_to_a_single_domain_lookup() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let granted = futures::executor::block_on(
		service.check_or_prompt_remote(remote_domains(&["a.example.com", "b.example.com"])),
	)
	.unwrap();
	assert_eq!(granted, PermissionAuthorizationStatus::Authorized);

	for domain in ["a.example.com", "b.example.com"] {
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&[domain]))).unwrap(),
			PermissionAuthorizationStatus::Authorized,
			"{domain} was granted as part of the bundle"
		);
		assert_eq!(
			futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&[domain])))
				.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
	}
	assert_eq!(
		prompt.remote_calls.load(Ordering::SeqCst),
		1,
		"a domain already covered by the bundle must not re-prompt"
	);
}

#[test]
fn a_wildcard_grant_covers_descendants_but_not_its_root() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&["*.example.com"])))
		.unwrap();

	for covered in ["api.example.com", "deep.api.example.com", "deeper.deep.api.example.com"] {
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&[covered]))).unwrap(),
			PermissionAuthorizationStatus::Authorized,
			"{covered} is a descendant of example.com"
		);
	}
	for uncovered in ["example.com", "notexample.com", "example.com.other"] {
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&[uncovered])))
				.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
			"{uncovered} is not a descendant of example.com"
		);
	}
}

#[test]
fn the_most_specific_stored_decision_wins() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	// Deny the whole wildcard, then allow one host under it explicitly.
	futures::executor::block_on(service.set_authorization_status(
		&PermissionAuthorizationRequest::Remote(remote_domains(&["*.example.com"])),
		PermissionAuthorizationStatus::Denied,
	))
	.unwrap();
	futures::executor::block_on(service.set_authorization_status(
		&PermissionAuthorizationRequest::Remote(remote_domains(&["api.example.com"])),
		PermissionAuthorizationStatus::Authorized,
	))
	.unwrap();

	assert_eq!(
		futures::executor::block_on(service.peek_remote(&remote_domains(&["api.example.com"])))
			.unwrap(),
		PermissionAuthorizationStatus::Authorized,
		"an explicit host grant outranks a denied parent wildcard"
	);
	assert_eq!(
		futures::executor::block_on(service.peek_remote(&remote_domains(&["other.example.com"])))
			.unwrap(),
		PermissionAuthorizationStatus::Denied,
		"a host with no decision of its own inherits the wildcard denial"
	);

	futures::executor::block_on(service.set_authorization_status(
		&PermissionAuthorizationRequest::Remote(remote_domains(&["*.example.com"])),
		PermissionAuthorizationStatus::Authorized,
	))
	.unwrap();
	futures::executor::block_on(service.set_authorization_status(
		&PermissionAuthorizationRequest::Remote(remote_domains(&["*.api.example.com"])),
		PermissionAuthorizationStatus::Denied,
	))
	.unwrap();
	for denied in ["deep.api.example.com", "deeper.deep.api.example.com"] {
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&[denied]))).unwrap(),
			PermissionAuthorizationStatus::Denied,
			"the narrower wildcard denial overrides the ancestor's grant"
		);
	}
}

#[test]
fn a_prompt_covers_only_undetermined_domains_and_never_revokes_a_grant() {
	let storage = MemStorage::default();
	// Answers pop from the end: grant first, then deny.
	let prompt = ScriptedPrompt::new(vec![], vec![false, true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&["a.com"])))
		.unwrap();
	let second = futures::executor::block_on(
		service.check_or_prompt_remote(remote_domains(&["a.com", "b.com"])),
	)
	.unwrap();

	assert_eq!(
		prompt.domains_asked(),
		vec![vec!["a.com".to_string()], vec!["b.com".to_string()]],
		"the second prompt must ask only about the undecided domain"
	);
	assert_eq!(
		second,
		PermissionAuthorizationStatus::Denied,
		"the bundle needs every domain, so one denial denies it"
	);
	assert_eq!(
		futures::executor::block_on(service.peek_remote(&remote_domains(&["a.com"]))).unwrap(),
		PermissionAuthorizationStatus::Authorized,
		"denying b.com must not revoke the existing a.com grant"
	);
}

#[test]
fn a_multi_domain_denial_leaves_the_narrower_question_askable() {
	let storage = MemStorage::default();
	// Answers pop from the end: deny the pair, then grant the single domain.
	let prompt = ScriptedPrompt::new(vec![], vec![true, false]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let pair = remote_domains(&["api.coingecko.com", "analytics.vendor.com"]);
	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_remote(pair.clone())).unwrap(),
		PermissionAuthorizationStatus::Denied
	);
	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_remote(pair.clone())).unwrap(),
		PermissionAuthorizationStatus::Denied,
	);
	assert_eq!(
		prompt.remote_calls.load(Ordering::SeqCst),
		1,
		"the refused set is answered and must not be re-asked"
	);

	// Refusing the pair is not refusing either domain on its own: that is a
	// question the user was never put, so it stays open.
	for domain in ["api.coingecko.com", "analytics.vendor.com"] {
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&[domain]))).unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
			"{domain} was never refused by itself"
		);
	}
	assert_eq!(
		futures::executor::block_on(
			service.check_or_prompt_remote(remote_domains(&["api.coingecko.com"]))
		)
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
	assert_eq!(
		prompt.domains_asked(),
		vec![
			vec!["api.coingecko.com".to_string(), "analytics.vendor.com".to_string(),],
			vec!["api.coingecko.com".to_string()],
		],
	);
}

#[test]
fn unsupported_wildcards_are_rejected_without_prompting_or_storing() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	for domain in ["*.com", "*.dot", "*.127.0.0.1", "*.[::1]"] {
		assert_eq!(
			futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&[domain])))
				.unwrap(),
			PermissionAuthorizationStatus::Denied,
		);
	}
	assert_eq!(
		(
			prompt.remote_calls.load(Ordering::SeqCst),
			futures::executor::block_on(storage.inner.lock()).len()
		),
		(0, 0),
	);
}

#[test]
fn a_grant_covers_every_spelling_of_the_granted_host() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	futures::executor::block_on(
		service.check_or_prompt_remote(remote_domains(&["Bücher.example"])),
	)
	.unwrap();

	// Enforcement normalizes a live URL host the same way the grant was
	// keyed, so no spelling of the same site opens a second prompt.
	for spelling in ["bücher.example", "xn--bcher-kva.example", "XN--BCHER-KVA.example."] {
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&[spelling]))).unwrap(),
			PermissionAuthorizationStatus::Authorized,
			"{spelling} is the granted host"
		);
	}
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_denied_domain_short_circuits_the_bundle_without_prompting() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![false]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&["a.com"])))
		.unwrap();
	let second = futures::executor::block_on(
		service.check_or_prompt_remote(remote_domains(&["a.com", "b.com"])),
	)
	.unwrap();

	assert_eq!(second, PermissionAuthorizationStatus::Denied);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 1, "a stored denial is not re-asked");
}

#[test]
fn an_empty_domain_bundle_is_denied_without_prompting() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&[]))).unwrap(),
		PermissionAuthorizationStatus::Denied
	);
	assert_eq!(
		futures::executor::block_on(service.peek_remote(&remote_domains(&[]))).unwrap(),
		PermissionAuthorizationStatus::Denied
	);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn clearing_a_bundle_clears_each_domain_it_names() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	futures::executor::block_on(
		service.check_or_prompt_remote(remote_domains(&["a.com", "b.com"])),
	)
	.unwrap();
	futures::executor::block_on(service.set_authorization_status(
		&PermissionAuthorizationRequest::Remote(remote_domains(&["a.com", "b.com"])),
		PermissionAuthorizationStatus::NotDetermined,
	))
	.unwrap();

	for domain in ["a.com", "b.com"] {
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&[domain]))).unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
			"{domain} must be revocable through the bundle it was granted in"
		);
	}
}

#[test]
fn resetting_a_bundle_clears_a_recorded_denial() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![false]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	let pair = remote_domains(&["a.com", "b.com"]);

	futures::executor::block_on(service.check_or_prompt_remote(pair.clone())).unwrap();
	futures::executor::block_on(service.set_authorization_status(
		&PermissionAuthorizationRequest::Remote(pair.clone()),
		PermissionAuthorizationStatus::NotDetermined,
	))
	.unwrap();

	assert_eq!(
		futures::executor::block_on(service.peek_remote(&pair)).unwrap(),
		PermissionAuthorizationStatus::NotDetermined,
		"the host's reset must also reach the slot a set denial lives in"
	);
}

#[test]
fn remote_domain_grants_are_scoped_to_one_product() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&["a.com"])))
		.unwrap();

	let other = PermissionsService::new(&storage, &prompt, &OTHER_PRODUCT, &STACK);
	assert_eq!(
		futures::executor::block_on(other.peek_remote(&remote_domains(&["a.com"]))).unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
}

/// A trusted product, so `ScriptedPrompt` is built with no scripted answers:
/// reaching either callback panics rather than silently answering.
fn trusted_service<'a>(
	storage: &'a MemStorage,
	prompt: &'a ScriptedPrompt,
) -> PermissionsService<'a, MemStorage, ScriptedPrompt> {
	PermissionsService::new(storage, prompt, &PEOPL, &STACK)
}

fn remote(permission: RemotePermission) -> RemotePermissionRequest {
	RemotePermissionRequest { permission }
}

fn every_implicitly_trusted_remote_permission() -> Vec<RemotePermission> {
	vec![
		RemotePermission::Remote { domains: vec!["example.com".to_string()] },
		RemotePermission::WebRtc,
		RemotePermission::ChainSubmit,
		RemotePermission::PreimageSubmit,
		RemotePermission::StatementSubmit,
		RemotePermission::BalanceAccess,
		RemotePermission::NftPurseRead { owner: v01::NftPurseOwner::Root },
	]
}

#[test]
fn a_trusted_product_holds_implicitly_trusted_remote_permissions_without_prompting() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);

	for permission in every_implicitly_trusted_remote_permission() {
		assert_eq!(
			futures::executor::block_on(service.check_or_prompt_remote(remote(permission.clone())))
				.unwrap(),
			PermissionAuthorizationStatus::Authorized,
			"{permission:?} must be granted to a trusted product without a prompt"
		);
	}
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
	assert!(prompt.domains_asked().is_empty());
}

#[test]
fn legacy_remote_grants_do_not_authorize_the_new_permission_namespace() {
	futures::executor::block_on(async {
		for (permission, legacy_index) in [
			(RemotePermission::BalanceAccess, 5u8),
			(RemotePermission::NftPurseRead { owner: v01::NftPurseOwner::Root }, 6),
			(RemotePermission::JamPeers { genesis: [7; 32] }, 5),
		] {
			let storage = MemStorage::default();
			let prompt = ScriptedPrompt::new(vec![], vec![]);
			let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
			let request = remote(permission);
			let mut legacy_key = (2u8, PRODUCT.product_id.as_str(), 1u8).encode();
			let mut payload = request.encode();
			payload[0] = legacy_index;
			legacy_key.extend_from_slice(&payload);
			let legacy_key = hex::encode(legacy_key);
			let authorized = StoredAuthorizationStatus::Authorized.encode();
			storage.inner.lock().await.insert(legacy_key.clone(), authorized.clone());

			assert_eq!(
				service.peek_remote(&request).await.unwrap(),
				PermissionAuthorizationStatus::NotDetermined,
			);
			let authorization = PermissionAuthorizationRequest::Remote(request.clone());
			assert_eq!(
				service.authorization_status(&authorization).await.unwrap(),
				PermissionAuthorizationStatus::NotDetermined,
			);
			service
				.set_authorization_status(&authorization, PermissionAuthorizationStatus::Authorized)
				.await
				.unwrap();
			assert_eq!(
				service.peek_remote(&request).await.unwrap(),
				PermissionAuthorizationStatus::Authorized,
			);
			assert_eq!(storage.inner.lock().await.get(&legacy_key), Some(&authorized));
			assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
		}
	});
}

#[test]
fn a_trusted_product_is_authorized_for_any_domain() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);

	for domains in
		[vec!["a.com"], vec!["deep.api.example.com"], vec!["*"], vec!["a.com", "b.com", "*.c.com"]]
	{
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&remote_domains(&domains))).unwrap(),
			PermissionAuthorizationStatus::Authorized,
			"{domains:?} must be authorized for a trusted product"
		);
	}
}

#[test]
fn a_trusted_product_reports_authorized_to_the_admin_surface() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);

	for request in [remote(RemotePermission::ChainSubmit), remote_domains(&["a.com"])] {
		assert_eq!(
			futures::executor::block_on(
				service.authorization_status(&PermissionAuthorizationRequest::Remote(request))
			)
			.unwrap(),
			PermissionAuthorizationStatus::Authorized
		);
	}
}

#[test]
fn a_trusted_product_grant_is_not_persisted() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);
	let request = remote(RemotePermission::ChainSubmit);

	futures::executor::block_on(service.check_or_prompt_remote(request.clone())).unwrap();

	assert_eq!(
		futures::executor::block_on(storage.read_core_storage(
			CoreStorageKey::remote_permission_authorization(
				&ProductId::for_test("peopl.dot"),
				&request
			)
		))
		.unwrap(),
		None,
		"trusted authorization must not create a permission record"
	);
}

/// As in release 0.30, a trusted product's grant is the product's, not a user
/// toggle: a stored denial, exact or wildcard, does not remove it.
#[test]
fn a_trusted_product_stays_authorized_over_a_stored_denial() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);

	for denied in [remote(RemotePermission::ChainSubmit), remote_domains(&["*"])] {
		futures::executor::block_on(service.set_authorization_status(
			&PermissionAuthorizationRequest::Remote(denied),
			PermissionAuthorizationStatus::Denied,
		))
		.unwrap();
	}
	for request in [
		remote(RemotePermission::ChainSubmit),
		remote_domains(&["a.com"]),
		remote_domains(&["a.com", "deep.api.example.com"]),
	] {
		assert_eq!(
			(
				futures::executor::block_on(service.peek_remote(&request)).unwrap(),
				futures::executor::block_on(service.check_or_prompt_remote(request)).unwrap(),
			),
			(PermissionAuthorizationStatus::Authorized, PermissionAuthorizationStatus::Authorized),
		);
	}
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
}

/// JAM peer access is not part of product trust: a trusted product still asks.
#[test]
fn a_trusted_product_still_asks_for_jam_peers() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![false]);
	let service = trusted_service(&storage, &prompt);
	let jam = remote(RemotePermission::JamPeers { genesis: [7; 32] });

	assert_eq!(
		(
			futures::executor::block_on(service.peek_remote(&jam)).unwrap(),
			futures::executor::block_on(service.check_or_prompt_remote(jam)).unwrap(),
		),
		(PermissionAuthorizationStatus::NotDetermined, PermissionAuthorizationStatus::Denied),
	);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 1);
}

/// A trusted label skips every prompt only under an id the stack serves. The
/// host's settings screen reads the same service, so it must not report
/// `peopl.testnet` or `peopl.dot` as authorized on a `paseo` host that runs
/// neither.
#[test]
fn a_trusted_label_is_trusted_only_under_an_id_the_stack_serves() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let stack = crate::test_support::paseo_test_stack();

	let status = |product_id: &str| {
		let product = ProductContext::new(ProductId::for_test(product_id));
		let service = PermissionsService::new(&storage, &prompt, &product, &stack);
		futures::executor::block_on(service.peek_remote(&remote(RemotePermission::ChainSubmit)))
			.unwrap()
	};

	assert_eq!(
		["peopl.paseo", "dim2.paseo", "stash.paseo", "peopl.dot", "peopl.testnet"].map(status),
		[
			PermissionAuthorizationStatus::Authorized,
			PermissionAuthorizationStatus::Authorized,
			PermissionAuthorizationStatus::Authorized,
			PermissionAuthorizationStatus::NotDetermined,
			PermissionAuthorizationStatus::NotDetermined,
		]
	);
}

#[test]
fn a_subdomain_of_a_trusted_label_is_not_trusted() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PEOPL_APP, &STACK);
	let request = remote(RemotePermission::ChainSubmit);

	assert_eq!(
		futures::executor::block_on(service.peek_remote(&request)).unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_remote(request)).unwrap(),
		PermissionAuthorizationStatus::Authorized
	);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_localhost_product_is_not_trusted() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true, true]);

	for product_id in ["localhost", "localhost:3000"] {
		let product = ProductContext::new(ProductId::for_test(product_id));
		let service = PermissionsService::new(&storage, &prompt, &product, &STACK);
		let request = remote(RemotePermission::ChainSubmit);
		assert_eq!(
			futures::executor::block_on(service.peek_remote(&request)).unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
			"{product_id} carries no label to match and must prompt"
		);
		futures::executor::block_on(service.check_or_prompt_remote(request)).unwrap();
	}
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn an_untrusted_product_still_prompts_for_implicitly_trusted_remote_permissions() {
	let storage = MemStorage::default();
	let permissions = every_implicitly_trusted_remote_permission();
	let prompt = ScriptedPrompt::new(vec![], vec![true; permissions.len()]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	for permission in permissions.iter().cloned() {
		futures::executor::block_on(service.check_or_prompt_remote(remote(permission))).unwrap();
	}
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), permissions.len());
}

/// A product trusted for remote permissions alone, such as a funding provider
/// the host lists, gets every remote permission the way a privileged product
/// does, stored denials included, and nothing else: device permissions,
/// identity disclosure and account access are asked and stored as for any
/// product.
#[test]
fn trust_for_remote_permissions_covers_remote_permissions_alone() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_trusted_remote_permissions(true);
	futures::executor::block_on(service.set_authorization_status(
		&PermissionAuthorizationRequest::Remote(remote(RemotePermission::ChainSubmit)),
		PermissionAuthorizationStatus::Denied,
	))
	.unwrap();
	let status =
		|request| futures::executor::block_on(service.authorization_status(&request)).unwrap();

	let permissions = every_implicitly_trusted_remote_permission();
	let remote_statuses: Vec<_> = permissions
		.iter()
		.cloned()
		.map(|permission| {
			futures::executor::block_on(service.check_or_prompt_remote(remote(permission))).unwrap()
		})
		.collect();
	assert_eq!(
		(
			remote_statuses,
			[
				status(PermissionAuthorizationRequest::IdentityDisclosure),
				status(PermissionAuthorizationRequest::AccountAccess {
					target_product_id: ProductId::for_test("other.dot"),
				}),
				status(PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera)),
			],
			futures::executor::block_on(check_or_prompt_device(
				&service,
				HostDevicePermissionRequest::Camera
			))
			.unwrap(),
			prompt.remote_calls.load(Ordering::SeqCst),
			prompt.device_calls.load(Ordering::SeqCst),
		),
		(
			vec![PermissionAuthorizationStatus::Authorized; permissions.len()],
			[PermissionAuthorizationStatus::NotDetermined; 3],
			PermissionAuthorizationStatus::Authorized,
			0,
			1,
		)
	);
}

#[test]
fn a_trusted_product_holds_every_device_permission_without_prompting() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);

	for &permission in HostDevicePermissionRequest::VARIANTS {
		assert_eq!(
			[
				futures::executor::block_on(check_or_prompt_device(&service, permission)).unwrap(),
				futures::executor::block_on(service.authorize_device(permission)).unwrap(),
			],
			[PermissionAuthorizationStatus::Authorized; 2],
			"{permission:?} must be granted to a trusted product without a prompt"
		);
	}
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_trusted_product_is_denied_a_device_capability_the_os_refuses() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let status = ScriptedStatus::per_capability(
		vec![
			(HostDevicePermissionRequest::Notifications, DevicePermissionStatus::Denied),
			(HostDevicePermissionRequest::Camera, DevicePermissionStatus::NotDetermined),
		],
		DevicePermissionStatus::Granted,
	);
	let service = trusted_service(&storage, &prompt).with_status_host(Some(&status));
	let request = |permission| {
		futures::executor::block_on(check_or_prompt_device(&service, permission)).unwrap()
	};

	assert_eq!(
		[
			request(HostDevicePermissionRequest::Notifications),
			request(HostDevicePermissionRequest::Camera),
			request(HostDevicePermissionRequest::Microphone),
		],
		[
			PermissionAuthorizationStatus::Denied,
			// The OS asks its own question where the capability is used.
			PermissionAuthorizationStatus::Authorized,
			PermissionAuthorizationStatus::Authorized,
		],
	);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_trusted_product_reads_no_permission_storage() {
	let storage = FailingStorage;
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PEOPL, &STACK);
	let status = |request| futures::executor::block_on(service.authorization_status(&request));
	assert_eq!(
		[
			status(PermissionAuthorizationRequest::Remote(remote(RemotePermission::ChainSubmit))),
			status(PermissionAuthorizationRequest::IdentityDisclosure),
			status(PermissionAuthorizationRequest::AccountAccess {
				target_product_id: ProductId::for_test("other.dot"),
			}),
			status(PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera)),
			futures::executor::block_on(check_or_prompt_device(
				&service,
				HostDevicePermissionRequest::Notifications
			)),
		],
		[
			Ok(PermissionAuthorizationStatus::Authorized),
			Ok(PermissionAuthorizationStatus::Authorized),
			Ok(PermissionAuthorizationStatus::Authorized),
			Ok(PermissionAuthorizationStatus::Authorized),
			Ok(PermissionAuthorizationStatus::Authorized),
		],
	);
}

#[test]
fn an_empty_domain_bundle_is_denied_for_a_trusted_product() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);

	assert_eq!(
		futures::executor::block_on(service.peek_remote(&remote_domains(&[]))).unwrap(),
		PermissionAuthorizationStatus::Denied
	);
	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&[]))).unwrap(),
		PermissionAuthorizationStatus::Denied,
		"an empty bundle grants nothing, so failing closed outranks the whitelist"
	);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn device_and_remote_caches_are_independent() {
	let storage = MemStorage::default();
	// Device denies, remote grants. If the caches collided we'd see the
	// same answer on the second call.
	let prompt = ScriptedPrompt::new(vec![false], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let device = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();
	let remote =
		futures::executor::block_on(service.check_or_prompt_remote(RemotePermissionRequest {
			permission: RemotePermission::ChainSubmit,
		}))
		.unwrap();

	assert_eq!(device, PermissionAuthorizationStatus::Denied);
	assert_eq!(remote, PermissionAuthorizationStatus::Authorized);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 1);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn device_prompt_does_not_invoke_remote_callback() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let _ = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 1);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn remote_prompt_does_not_invoke_device_callback() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let _ =
		futures::executor::block_on(service.check_or_prompt_remote(RemotePermissionRequest {
			permission: RemotePermission::WebRtc,
		}))
		.unwrap();
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 0);
	assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn peek_returns_not_determined_until_authorized() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let before =
		futures::executor::block_on(service.peek_device(&HostDevicePermissionRequest::Camera))
			.unwrap();
	assert_eq!(before, PermissionAuthorizationStatus::NotDetermined);

	futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();

	let after =
		futures::executor::block_on(service.peek_device(&HostDevicePermissionRequest::Camera))
			.unwrap();
	assert_eq!(after, PermissionAuthorizationStatus::Authorized);
}

#[test]
fn set_authorization_status_writes_and_clears() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	let request = PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera);

	futures::executor::block_on(
		service.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized),
	)
	.unwrap();
	assert_eq!(
		futures::executor::block_on(service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::Authorized
	);

	futures::executor::block_on(
		service.set_authorization_status(&request, PermissionAuthorizationStatus::NotDetermined),
	)
	.unwrap();
	assert_eq!(
		futures::executor::block_on(service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
}

#[test]
fn identity_disclosure_authorization_round_trips() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	let request = PermissionAuthorizationRequest::IdentityDisclosure;

	assert_eq!(
		futures::executor::block_on(service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);

	futures::executor::block_on(
		service.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized),
	)
	.unwrap();
	assert_eq!(
		futures::executor::block_on(service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::Authorized
	);

	let other_product_service = PermissionsService::new(&storage, &prompt, &OTHER_PRODUCT, &STACK);
	assert_eq!(
		futures::executor::block_on(other_product_service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
}

#[test]
fn account_access_authorization_is_scoped_by_requester_and_target() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	let request = PermissionAuthorizationRequest::AccountAccess {
		target_product_id: ProductId::for_test("target.dot"),
	};

	futures::executor::block_on(
		service.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized),
	)
	.unwrap();
	assert_eq!(
		futures::executor::block_on(service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::Authorized
	);
	assert_eq!(
		futures::executor::block_on(service.authorization_status(
			&PermissionAuthorizationRequest::AccountAccess {
				target_product_id: ProductId::for_test("other.dot"),
			}
		))
		.unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);

	let other_product_service = PermissionsService::new(&storage, &prompt, &OTHER_PRODUCT, &STACK);
	assert_eq!(
		futures::executor::block_on(other_product_service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
}

fn account_access(target: &str) -> PermissionAuthorizationRequest {
	PermissionAuthorizationRequest::AccountAccess { target_product_id: ProductId::for_test(target) }
}

/// The entry the account prompt reads and writes for `PRODUCT` and `target`.
fn product_decision_key(target: &str) -> CoreStorageKey {
	CoreStorageKey::product_account_access_authorization(
		&PRODUCT.product_id,
		&ProductId::for_test(target),
	)
}

/// The entry filed for `PRODUCT`'s executable alone, which the manifest grant
/// override still honours when it holds a refusal.
fn executable_decision_key(target: &str) -> CoreStorageKey {
	CoreStorageKey::account_access_authorization(&PRODUCT.product_id, &ProductId::for_test(target))
}

fn store(storage: &dyn CoreStorage, key: CoreStorageKey, status: PermissionAuthorizationStatus) {
	futures::executor::block_on(set_authorization_status(storage, key, status)).unwrap();
}

fn stored(storage: &dyn CoreStorage, key: CoreStorageKey) -> PermissionAuthorizationStatus {
	futures::executor::block_on(authorization_status(storage, key)).unwrap()
}

#[test]
fn settings_show_the_account_decision_made_at_the_prompt() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	store(&storage, product_decision_key("target.dot"), PermissionAuthorizationStatus::Authorized);

	assert_eq!(
		futures::executor::block_on(service.authorization_status(&account_access("target.dot")))
			.unwrap(),
		PermissionAuthorizationStatus::Authorized
	);
}

// The issue's case: "Allow always" answered at the prompt has to be revocable
// from settings, so the change lands in the entry the prompt reads.
#[test]
fn settings_change_the_account_decision_the_prompt_reads() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	store(&storage, product_decision_key("target.dot"), PermissionAuthorizationStatus::Authorized);

	futures::executor::block_on(service.set_authorization_status(
		&account_access("target.dot"),
		PermissionAuthorizationStatus::Denied,
	))
	.unwrap();

	assert_eq!(
		stored(&storage, product_decision_key("target.dot")),
		PermissionAuthorizationStatus::Denied
	);
}

#[test]
fn account_decision_covers_every_executable_of_both_products() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let app = ProductContext::new(ProductId::for_test("app.product.dot"));
	let app_service = PermissionsService::new(&storage, &prompt, &app, &STACK);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	futures::executor::block_on(app_service.set_authorization_status(
		&account_access("app.target.dot"),
		PermissionAuthorizationStatus::Denied,
	))
	.unwrap();

	assert_eq!(
		futures::executor::block_on(service.authorization_status(&account_access("target.dot")))
			.unwrap(),
		PermissionAuthorizationStatus::Denied
	);
}

// Settings show what the core enforces: a refusal filed per executable still
// blocks the publisher's manifest grant, while an approval filed that way is
// ignored by the prompt, which asks again.
#[test]
fn an_executable_refusal_reads_as_denied_and_an_executable_approval_does_not() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	store(&storage, executable_decision_key("refused.dot"), PermissionAuthorizationStatus::Denied);
	store(
		&storage,
		executable_decision_key("approved.dot"),
		PermissionAuthorizationStatus::Authorized,
	);

	let statuses =
		futures::executor::block_on(service.authorization_statuses(&[
			account_access("refused.dot"),
			account_access("approved.dot"),
		]))
		.unwrap();

	assert_eq!(
		statuses,
		vec![PermissionAuthorizationStatus::Denied, PermissionAuthorizationStatus::NotDetermined]
	);
}

// The manifest grant override refuses when either entry holds a refusal, so
// settings must not report the product-wide approval over it.
#[test]
fn a_product_approval_does_not_hide_an_executable_refusal() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	store(&storage, product_decision_key("target.dot"), PermissionAuthorizationStatus::Authorized);
	store(&storage, executable_decision_key("target.dot"), PermissionAuthorizationStatus::Denied);

	assert_eq!(
		futures::executor::block_on(service.authorization_status(&account_access("target.dot")))
			.unwrap(),
		PermissionAuthorizationStatus::Denied
	);
}

#[test]
fn a_settings_change_clears_the_executable_refusal() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	store(&storage, executable_decision_key("target.dot"), PermissionAuthorizationStatus::Denied);

	futures::executor::block_on(service.set_authorization_status(
		&account_access("target.dot"),
		PermissionAuthorizationStatus::Authorized,
	))
	.unwrap();

	assert_eq!(
		(
			stored(&storage, product_decision_key("target.dot")),
			stored(&storage, executable_decision_key("target.dot")),
		),
		(PermissionAuthorizationStatus::Authorized, PermissionAuthorizationStatus::NotDetermined)
	);
}

/// Storage whose writes fail while reads and clears work.
#[derive(Default)]
struct RefusingWrites(MemStorage);

#[async_trait::async_trait]
impl CoreStorage for RefusingWrites {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, truapi::latest::GenericError> {
		self.0.read_core_storage(key).await
	}
	async fn write_core_storage(
		&self,
		_key: CoreStorageKey,
		_value: Vec<u8>,
	) -> Result<(), truapi::latest::GenericError> {
		Err(truapi::latest::GenericError { reason: "write failed".into() })
	}
	async fn clear_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<(), truapi::latest::GenericError> {
		self.0.clear_core_storage(key).await
	}
	async fn compare_exchange_core_storage(
		&self,
		_key: CoreStorageKey,
		_expected: Option<Vec<u8>>,
		_replacement: Vec<u8>,
		_notify_on_success: bool,
	) -> Result<bool, truapi::latest::GenericError> {
		Err(truapi::latest::GenericError { reason: "write failed".into() })
	}
	fn core_storage_changed(&self, _key: CoreStorageKey) {}
}

// Clearing the refusal before the new decision is stored would let a failed
// write turn the user's "no" into the publisher's "yes".
#[test]
fn a_failed_settings_write_keeps_the_executable_refusal() {
	let storage = RefusingWrites::default();
	store(&storage.0, executable_decision_key("target.dot"), PermissionAuthorizationStatus::Denied);
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let result = futures::executor::block_on(service.set_authorization_status(
		&account_access("target.dot"),
		PermissionAuthorizationStatus::Authorized,
	));

	assert!(result.is_err(), "the write was refused, so the change must report failure");
	assert_eq!(
		stored(&storage, executable_decision_key("target.dot")),
		PermissionAuthorizationStatus::Denied
	);
}

/// Prompt callback that always errors, to exercise the transient-failure
/// path (fail closed for the current call, but do not persist the error).
struct FailingPrompt;

#[async_trait::async_trait]
impl Permissions for FailingPrompt {
	async fn device_permission(
		&self,
		_product: &ProductContext,
		_request: HostDevicePermissionRequest,
	) -> Result<PermissionDecision, GenericError> {
		Err(GenericError { reason: "boom".into() })
	}

	async fn remote_permission(
		&self,
		_product: &ProductContext,
		_request: RemotePermissionRequest,
	) -> Result<PermissionDecision, GenericError> {
		Err(GenericError { reason: "boom".into() })
	}
}

#[test]
fn prompt_failure_stays_not_determined_without_persisting() {
	let storage = MemStorage::default();
	let prompt = FailingPrompt;
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let device_decision = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();
	assert_eq!(device_decision, PermissionAuthorizationStatus::NotDetermined);

	let remote_request = RemotePermissionRequest { permission: RemotePermission::ChainSubmit };
	let remote_decision =
		futures::executor::block_on(service.check_or_prompt_remote(remote_request.clone()))
			.unwrap();
	assert_eq!(remote_decision, PermissionAuthorizationStatus::NotDetermined);

	// A transient callback error is not cached, so peek still sees no
	// authorization and the next request re-prompts rather than
	// permanently locking out the capability.
	let cached_device =
		futures::executor::block_on(service.peek_device(&HostDevicePermissionRequest::Camera))
			.unwrap();
	assert_eq!(
		cached_device,
		PermissionAuthorizationStatus::NotDetermined,
		"a transient prompt error must not be persisted"
	);
	let cached_remote = futures::executor::block_on(service.peek_remote(&remote_request)).unwrap();
	assert_eq!(
		cached_remote,
		PermissionAuthorizationStatus::NotDetermined,
		"a transient prompt error must not be persisted"
	);
}

/// A corrupt SCALE-encoded cache entry must be treated as "no cache",
/// not panic. The service falls back to prompting.
#[test]
fn corrupt_cache_entry_returns_none() {
	let storage = MemStorage::default();
	// Write garbage bytes under the canonical key.
	futures::executor::block_on(storage.write_core_storage(
		CoreStorageKey::device_permission_authorization(
			&ProductId::for_test("product.dot"),
			&HostDevicePermissionRequest::Camera,
		),
		vec![0xff, 0xfe, 0xfd],
	))
	.unwrap();

	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let peeked =
		futures::executor::block_on(service.peek_device(&HostDevicePermissionRequest::Camera))
			.unwrap();
	assert_eq!(
		peeked,
		PermissionAuthorizationStatus::NotDetermined,
		"corrupt entry must decode as absent"
	);
}

/// Storage failures must propagate to the caller; the service must not
/// swallow them by silently returning a default authorization.
#[derive(Default)]
struct FailingStorage;

#[async_trait::async_trait]
impl CoreStorage for FailingStorage {
	async fn read_core_storage(
		&self,
		_key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, v01::GenericError> {
		Err(v01::GenericError { reason: "read failed".into() })
	}
	async fn write_core_storage(
		&self,
		_key: CoreStorageKey,
		_value: Vec<u8>,
	) -> Result<(), v01::GenericError> {
		Err(v01::GenericError { reason: "write failed".into() })
	}
	async fn clear_core_storage(&self, _key: CoreStorageKey) -> Result<(), v01::GenericError> {
		Err(v01::GenericError { reason: "clear failed".into() })
	}
	async fn compare_exchange_core_storage(
		&self,
		_key: CoreStorageKey,
		_expected: Option<Vec<u8>>,
		_replacement: Vec<u8>,
		_notify_on_success: bool,
	) -> Result<bool, GenericError> {
		Err(GenericError { reason: "write failed".into() })
	}
	fn core_storage_changed(&self, _key: CoreStorageKey) {
		unreachable!("failed storage cannot notify a successful change")
	}
}

#[test]
fn storage_read_error_propagates() {
	let storage = FailingStorage;
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);

	let err = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.expect_err("read failure must surface");
	std::assert_matches!(err, v01::GenericError { .. });
}

#[test]
fn an_os_denial_overrides_a_stored_grant() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);

	// No device answers scripted: reaching the prompt at all would panic,
	// which is the assertion that a settings-level refusal is not something
	// the user can be asked about.
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let status = ScriptedStatus::always(DevicePermissionStatus::Denied);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&status));

	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Denied,
	);
}

#[test]
fn an_os_denial_leaves_the_stored_grant_intact() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);

	let denied_prompt = ScriptedPrompt::new(vec![], vec![]);
	let denied = ScriptedStatus::always(DevicePermissionStatus::Denied);
	futures::executor::block_on(check_or_prompt_device(
		&PermissionsService::new(&storage, &denied_prompt, &PRODUCT, &STACK)
			.with_status_host(Some(&denied)),
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();

	// The user restores the OS grant in settings. The product decision was
	// never theirs to lose, so this resolves without asking them again.
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let restored = ScriptedStatus::always(DevicePermissionStatus::Granted);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&restored));

	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn an_os_reset_never_reprompts_a_stored_grant() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);

	// Android auto-resets runtime permissions for unused apps. The core
	// cannot ask the OS on its own — the prompt callback also puts the
	// product's question to the user — so it does not try. No answers are
	// scripted: reaching the prompt at all would panic.
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let status = ScriptedStatus::always(DevicePermissionStatus::NotDetermined);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&status));

	// Repeated, because a condition a prompt cannot clear re-fires forever.
	for _ in 0..3 {
		assert_eq!(
			futures::executor::block_on(check_or_prompt_device(
				&service,
				HostDevicePermissionRequest::Camera
			))
			.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
	}
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn an_os_reset_cannot_turn_a_stored_grant_into_a_permanent_denial() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);

	// On iOS and Android the prompt callback *is* the OS dialog, so a
	// "Don't Allow" answered there is an answer about the OS, not about the
	// product. Persisting it would replace the product's grant, and
	// restoring the capability in system settings could never recover it.
	let declining = ScriptedPrompt::new(vec![false], vec![]);
	let reset = ScriptedStatus::always(DevicePermissionStatus::NotDetermined);
	futures::executor::block_on(check_or_prompt_device(
		&PermissionsService::new(&storage, &declining, &PRODUCT, &STACK)
			.with_status_host(Some(&reset)),
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();

	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let restored = ScriptedStatus::always(DevicePermissionStatus::Granted);
	let after = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&restored));
	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&after,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
}

#[test]
fn a_prompt_failure_cannot_mask_a_stored_grant() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);

	// A failing prompt callback resolves to `NotDetermined`, which the
	// runtime reports as `granted: false`. A grant the product already
	// holds must never be reached through that path.
	let failing = FailingPrompt;
	let reset = ScriptedStatus::always(DevicePermissionStatus::NotDetermined);
	let service = PermissionsService::new(&storage, &failing, &PRODUCT, &STACK)
		.with_status_host(Some(&reset));
	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
}

#[test]
fn a_first_request_still_prompts_while_the_os_is_undetermined() {
	// The guard against re-prompting must not swallow the first ask, which
	// is the only one that establishes the product decision at all.
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let status = ScriptedStatus::always(DevicePermissionStatus::NotDetermined);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&status));

	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn an_os_reset_does_not_reprompt_a_stored_denial() {
	let storage = MemStorage::default();
	let seed = ScriptedPrompt::new(vec![false], vec![]);
	futures::executor::block_on(check_or_prompt_device(
		&PermissionsService::new(&storage, &seed, &PRODUCT, &STACK),
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();

	// The product-level "no" is still the user's answer. An OS that forgot
	// its own state is not a reason to put the question again.
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let status = ScriptedStatus::always(DevicePermissionStatus::NotDetermined);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&status));

	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Denied,
	);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_failed_status_query_falls_back_to_the_stored_grant() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);

	// A dropped IPC is not a refusal. Reading it as one would let a flaky
	// channel revoke a capability the OS still allows.
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let status = ScriptedStatus::failing();
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&status));

	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn an_os_denial_denies_before_any_prompt_and_persists_nothing() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let denied = ScriptedStatus::always(DevicePermissionStatus::Denied);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&denied));

	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Denied,
	);

	// Nothing was written, so the product question is still open: once the
	// OS allows it, the user gets asked rather than inheriting a denial
	// they never gave.
	let peek = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	assert_eq!(
		futures::executor::block_on(peek.peek_device(&HostDevicePermissionRequest::Camera))
			.unwrap(),
		PermissionAuthorizationStatus::NotDetermined,
	);
}

#[test]
fn os_status_is_read_for_the_capability_being_checked() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);
	grant_stored(&storage, HostDevicePermissionRequest::Microphone);

	// Only the camera is refused by the OS. A mix-up in which capability
	// reaches the status host would move the denial to the microphone.
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let status = ScriptedStatus::per_capability(
		vec![(HostDevicePermissionRequest::Camera, DevicePermissionStatus::Denied)],
		DevicePermissionStatus::Granted,
	);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&status));

	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Camera
		))
		.unwrap(),
		PermissionAuthorizationStatus::Denied,
	);
	assert_eq!(
		futures::executor::block_on(check_or_prompt_device(
			&service,
			HostDevicePermissionRequest::Microphone
		))
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
	assert_eq!(
		status.asked(),
		vec![HostDevicePermissionRequest::Camera, HostDevicePermissionRequest::Microphone,],
	);
}

#[test]
fn a_host_without_the_capability_resolves_from_stored_state_alone() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![true], vec![]);
	let service =
		PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK).with_status_host(None);

	let first = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();
	let second = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();

	assert_eq!(first, PermissionAuthorizationStatus::Authorized);
	assert_eq!(second, PermissionAuthorizationStatus::Authorized);
	assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn os_device_status_does_not_reach_remote_permissions() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	// Every device capability refused by the OS. A remote grant is a
	// TrUAPI-level decision with no OS gate behind it, so it must resolve
	// untouched.
	let status = ScriptedStatus::always(DevicePermissionStatus::Denied);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&status));

	assert_eq!(
		futures::executor::block_on(
			service.check_or_prompt_remote(remote_domains(&["example.com"]))
		)
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
	assert!(status.asked().is_empty());
}

#[test]
fn a_peeked_grant_the_os_refuses_reads_as_denied() {
	// A settings screen and a request must not disagree. Reporting the
	// stored grant here sends the user hunting for a product toggle when
	// the OS is what refused.
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let refusing = ScriptedStatus::always(DevicePermissionStatus::Denied);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&refusing));

	assert_eq!(
		futures::executor::block_on(service.peek_device(&HostDevicePermissionRequest::Camera))
			.unwrap(),
		PermissionAuthorizationStatus::Denied,
	);
}

#[test]
fn a_peek_under_an_os_refusal_leaves_the_stored_grant_intact() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let refusing = ScriptedStatus::always(DevicePermissionStatus::Denied);
	futures::executor::block_on(
		PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
			.with_status_host(Some(&refusing))
			.peek_device(&HostDevicePermissionRequest::Camera),
	)
	.unwrap();

	// A read is not a decision, so the grant is still there once the user
	// restores the OS grant.
	let restored = ScriptedStatus::always(DevicePermissionStatus::Granted);
	assert_eq!(
		futures::executor::block_on(
			PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
				.with_status_host(Some(&restored))
				.peek_device(&HostDevicePermissionRequest::Camera),
		)
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
}

#[test]
fn a_peeked_grant_survives_an_os_reset_and_a_failed_query() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);
	let prompt = ScriptedPrompt::new(vec![], vec![]);

	for status in
		[ScriptedStatus::always(DevicePermissionStatus::NotDetermined), ScriptedStatus::failing()]
	{
		assert_eq!(
			futures::executor::block_on(
				PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
					.with_status_host(Some(&status))
					.peek_device(&HostDevicePermissionRequest::Camera),
			)
			.unwrap(),
			PermissionAuthorizationStatus::Authorized,
			"only an outright refusal overrides the stored decision"
		);
	}
}

#[test]
fn a_status_read_of_a_remote_permission_never_reaches_the_os() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![true]);
	let refusing = ScriptedStatus::always(DevicePermissionStatus::Denied);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&refusing));
	futures::executor::block_on(service.check_or_prompt_remote(remote_domains(&["example.com"])))
		.unwrap();

	assert_eq!(
		futures::executor::block_on(service.authorization_status(
			&PermissionAuthorizationRequest::Remote(remote_domains(&["example.com"]))
		))
		.unwrap(),
		PermissionAuthorizationStatus::Authorized,
	);
	assert!(refusing.asked().is_empty());
}

#[test]
fn a_device_request_and_a_status_read_agree_once_the_os_refuses() {
	let storage = MemStorage::default();
	grant_stored(&storage, HostDevicePermissionRequest::Camera);
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let refusing = ScriptedStatus::always(DevicePermissionStatus::Denied);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_status_host(Some(&refusing));

	let requested = futures::executor::block_on(check_or_prompt_device(
		&service,
		HostDevicePermissionRequest::Camera,
	))
	.unwrap();
	let read = futures::executor::block_on(service.authorization_status(
		&PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera),
	))
	.unwrap();
	assert_eq!(
		(requested, read),
		(PermissionAuthorizationStatus::Denied, PermissionAuthorizationStatus::Denied,)
	);
}

/// A host can see and take back a signature approval through the
/// administration API. It reaches the key the runtime checks, and nothing
/// is stored, because the approval ends when the product closes.
#[test]
fn a_signature_approval_is_administered_in_memory_only() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let grants = Arc::new(TemporaryPermissions::default());
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
		.with_temporary_permissions(Arc::clone(&grants));
	let request = PermissionAuthorizationRequest::CrossProductSignature {
		target_product_id: ProductId::for_test("dim2.dot"),
		kind: CrossProductSignatureKind::Payload,
	};
	let checked_by_runtime = cross_product_signature_key(
		&PRODUCT.product_id,
		&crate::platform::ProductId::for_test("dim2.dot"),
		CrossProductSignatureKind::Payload,
	);

	futures::executor::block_on(
		service.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized),
	)
	.unwrap();
	assert_eq!(
		(
			futures::executor::block_on(service.authorization_status(&request)).unwrap(),
			grants.authorize(&checked_by_runtime, false),
		),
		(PermissionAuthorizationStatus::Authorized, true),
	);

	futures::executor::block_on(
		service.set_authorization_status(&request, PermissionAuthorizationStatus::NotDetermined),
	)
	.unwrap();
	assert_eq!(
		(
			futures::executor::block_on(service.authorization_status(&request)).unwrap(),
			grants.authorize(&checked_by_runtime, false),
			futures::executor::block_on(storage.inner.lock()).is_empty(),
		),
		(PermissionAuthorizationStatus::NotDetermined, false, true),
	);
}

#[test]
fn a_signature_approval_for_a_target_that_names_no_product_is_refused() {
	let encoded = (4u8, "example", CrossProductSignatureKind::Payload).encode();
	assert!(PermissionAuthorizationRequest::decode(&mut encoded.as_slice()).is_err());
}

#[test]
fn calling_is_exact_scoped_and_never_trusted_or_unscoped() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let service = PermissionsService::new(&storage, &prompt, &PEOPL, &STACK);
		let scoped = PermissionAuthorizationRequest::Calling { network: [1; 32], account: [2; 32] };
		assert_eq!(
			service.authorization_status(&scoped).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
		let unscoped = RemotePermissionRequest { permission: RemotePermission::Calling };
		assert_eq!(
			service.authorize_remote(unscoped).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);
		service
			.set_authorization_status(&scoped, PermissionAuthorizationStatus::Authorized)
			.await
			.unwrap();
		assert_eq!(
			service.authorization_status(&scoped).await.unwrap(),
			PermissionAuthorizationStatus::Authorized
		);
		for request in [
			PermissionAuthorizationRequest::Calling { network: [3; 32], account: [2; 32] },
			PermissionAuthorizationRequest::Calling { network: [1; 32], account: [3; 32] },
		] {
			assert_eq!(
				service.authorization_status(&request).await.unwrap(),
				PermissionAuthorizationStatus::NotDetermined
			);
		}
		let executable = PermissionsService::new(&storage, &prompt, &PEOPL_APP, &STACK);
		assert_eq!(
			executable.authorization_status(&scoped).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
	});
}

#[test]
fn media_reset_discards_late_answers_and_one_use_device_grants() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		for request in [
			PermissionAuthorizationRequest::Calling { network: [1; 32], account: [2; 32] },
			PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera),
		] {
			let pending = service.authorization_snapshot(&request).await.unwrap();
			service
				.set_authorization_status(&request, PermissionAuthorizationStatus::NotDetermined)
				.await
				.unwrap();
			assert!(
				!service
					.set_authorization_status_if_unchanged(
						&pending,
						PermissionAuthorizationStatus::Authorized
					)
					.await
					.unwrap()
			);
			assert_eq!(
				service
					.record_permission_decision_if_unchanged(
						&pending,
						PermissionDecision::AllowOnce,
						false
					)
					.await
					.unwrap(),
				PermissionAuthorizationStatus::NotDetermined
			);
		}
		let request = PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera);
		let pending = service.authorization_snapshot(&request).await.unwrap();
		assert_eq!(
			service
				.record_permission_decision_if_unchanged(
					&pending,
					PermissionDecision::AllowOnce,
					false
				)
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Authorized
		);
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::Authorized
		);
		let admin = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		admin
			.set_authorization_status(&request, PermissionAuthorizationStatus::NotDetermined)
			.await
			.unwrap();
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
	});
}

struct PendingCas {
	key: CoreStorageKey,
	expected: Option<Vec<u8>>,
	replacement: Vec<u8>,
	notify_on_success: bool,
	reply: futures::channel::oneshot::Sender<Result<bool, GenericError>>,
}

/// A foreign host owns dispatched storage work independently of the Rust
/// future waiting for its reply.
struct DeferredCasStorage<'a> {
	inner: &'a MemStorage,
	pending: Mutex<Option<PendingCas>>,
}

impl DeferredCasStorage<'_> {
	async fn complete_host_job(&self) -> Result<bool, GenericError> {
		let job = self.pending.lock().await.take().expect("CAS was dispatched");
		let changed = self
			.inner
			.compare_exchange_core_storage(
				job.key,
				job.expected,
				job.replacement,
				job.notify_on_success,
			)
			.await?;
		let _ = job.reply.send(Ok(changed));
		Ok(changed)
	}
}

#[async_trait::async_trait]
impl CoreStorage for DeferredCasStorage<'_> {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, GenericError> {
		self.inner.read_core_storage(key).await
	}
	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), GenericError> {
		self.inner.write_core_storage(key, value).await
	}
	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), GenericError> {
		self.inner.clear_core_storage(key).await
	}
	async fn compare_exchange_core_storage(
		&self,
		key: CoreStorageKey,
		expected: Option<Vec<u8>>,
		replacement: Vec<u8>,
		notify_on_success: bool,
	) -> Result<bool, GenericError> {
		let (reply, receive) = futures::channel::oneshot::channel();
		*self.pending.lock().await =
			Some(PendingCas { key, expected, replacement, notify_on_success, reply });
		receive.await.map_err(|_| GenericError { reason: "host job lost".into() })?
	}
	fn core_storage_changed(&self, key: CoreStorageKey) {
		self.inner.core_storage_changed(key);
	}
}

async fn persist_calling_decision<P: Permissions + ?Sized>(
	service: &PermissionsService<'_, MemStorage, P>,
	snapshot: PermissionAuthorizationSnapshot,
	status: PermissionAuthorizationStatus,
) -> Result<PermissionAuthorizationStatus, GenericError> {
	if service.set_authorization_status_if_unchanged(&snapshot, status).await? {
		Ok(status)
	} else {
		Ok(PermissionAuthorizationStatus::NotDetermined)
	}
}

#[test]
fn calling_consent_is_scoped_to_product_network_and_account_even_for_trusted_products() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt =
			ScriptedPrompt::new(vec![], vec![]).with_calling_answers(vec![Ok(false), Ok(true)]);
		let service = trusted_service(&storage, &prompt);
		let network = [1; 32];
		let account = [2; 32];
		let request = PermissionAuthorizationRequest::Calling { network, account };

		assert_eq!(
			service
				.check_or_prompt_calling(network, account, |snapshot, status| {
					persist_calling_decision(&service, snapshot, status)
				})
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
		// Reconstructing the service must retain exactly this scope's answer.
		let restored = trusted_service(&storage, &prompt);
		assert_eq!(
			restored
				.check_or_prompt_calling(network, account, |_, _| async {
					panic!("cached decision must not commit")
				})
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
		for (product_id, network, account) in [
			("other.dot", network, account),
			("peopl.dot", [3; 32], account),
			("peopl.dot", network, [4; 32]),
		] {
			let product = ProductContext::new(ProductId::for_test(product_id));
			let isolated = PermissionsService::new(&storage, &prompt, &product, &STACK);
			assert_eq!(
				isolated
					.authorization_status(&PermissionAuthorizationRequest::Calling {
						network,
						account,
					})
					.await
					.unwrap(),
				PermissionAuthorizationStatus::NotDetermined,
			);
		}
		assert_eq!(
			service
				.check_or_prompt_calling(network, [4; 32], |snapshot, status| {
					persist_calling_decision(&service, snapshot, status)
				})
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Denied,
		);
		assert_eq!(
			service
				.check_or_prompt_calling(network, [4; 32], |_, _| async {
					panic!("cached decision must not commit")
				})
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Denied,
		);
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
		assert_eq!(
			*prompt.calling_reviews.lock().await,
			vec![
				CallingReview { product_id: ProductId::for_test("peopl.dot"), network, account },
				CallingReview {
					product_id: ProductId::for_test("peopl.dot"),
					network,
					account: [4; 32],
				},
			],
		);
		// A host reset clears only the selected account's consent.
		service
			.set_authorization_status(&request, PermissionAuthorizationStatus::NotDetermined)
			.await
			.unwrap();
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
		);
		assert_eq!(
			service
				.check_or_prompt_calling(network, [4; 32], |_, _| async {
					panic!("cached decision must not commit")
				})
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Denied,
		);
	});
}

#[test]
fn two_calling_requests_at_once_show_one_prompt() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]).with_calling_answers(vec![Ok(true)]);
		let service = trusted_service(&storage, &prompt);
		let (network, account) = ([1; 32], [2; 32]);
		let request = || {
			service.check_or_prompt_calling(network, account, |snapshot, status| {
				persist_calling_decision(&service, snapshot, status)
			})
		};
		let unanswered = prompt.calling_answers.lock().await;

		let (first, second, ()) = futures::join!(request(), request(), async { drop(unanswered) });

		assert_eq!(
			(first, second, prompt.calling_reviews.lock().await.len()),
			(
				Ok(PermissionAuthorizationStatus::Authorized),
				Ok(PermissionAuthorizationStatus::Authorized),
				1
			)
		);
	});
}

#[test]
fn another_execution_reset_invalidates_an_unconsumed_device_grant() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(
			vec![PermissionDecision::Deny, PermissionDecision::AllowOnce],
			vec![],
		);
		let execution = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let admin = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let device = HostDevicePermissionRequest::Camera;
		assert_eq!(
			check_or_prompt_device(&execution, device).await.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
		admin
			.set_authorization_status(
				&PermissionAuthorizationRequest::Device(device),
				PermissionAuthorizationStatus::NotDetermined,
			)
			.await
			.unwrap();
		assert_eq!(
			execution.authorize_device(device).await.unwrap(),
			PermissionAuthorizationStatus::Denied,
		);
		assert_eq!(prompt.device_calls.load(Ordering::SeqCst), 2);
	});
}

#[test]
fn legacy_unscoped_calling_grants_and_trusted_labels_never_authorize_calling() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		for product_id in ["product.dot", "peopl.dot"] {
			let product = ProductContext::new(ProductId::for_test(product_id));
			let service = PermissionsService::new(&storage, &prompt, &product, &STACK);
			let remote_request = remote(RemotePermission::Calling);
			let request = PermissionAuthorizationRequest::Remote(remote_request.clone());
			assert_eq!(
				service.check_or_prompt_remote(remote_request.clone()).await.unwrap(),
				PermissionAuthorizationStatus::Denied,
			);
			assert!(
				service
					.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized)
					.await
					.is_err()
			);
			let legacy_key = CoreStorageKey::remote_permission_authorization(
				&product.product_id,
				&remote_request,
			);
			assert!(storage.read_core_storage(legacy_key.clone()).await.unwrap().is_none());
			// Simulate an old host that persisted a grant without authenticated scope.
			storage
				.write_core_storage(legacy_key, StoredAuthorizationStatus::Authorized.encode())
				.await
				.unwrap();
			assert_eq!(
				service.authorization_status(&request).await.unwrap(),
				PermissionAuthorizationStatus::Denied,
			);
			assert_eq!(
				service.check_or_prompt_remote(remote_request).await.unwrap(),
				PermissionAuthorizationStatus::Denied,
			);
			assert_eq!(
				service
					.authorization_status(&PermissionAuthorizationRequest::Calling {
						network: [1; 32],
						account: [2; 32],
					})
					.await
					.unwrap(),
				PermissionAuthorizationStatus::NotDetermined,
			);
			for status in [
				PermissionAuthorizationStatus::Denied,
				PermissionAuthorizationStatus::NotDetermined,
			] {
				service.set_authorization_status(&request, status).await.unwrap();
				assert_eq!(
					authorization_status(
						&storage,
						CoreStorageKey::remote_permission_authorization(
							&product.product_id,
							&remote(RemotePermission::Calling)
						)
					)
					.await
					.unwrap(),
					status,
				);
			}
		}
		assert_eq!(prompt.remote_calls.load(Ordering::SeqCst), 0);
	});
}

#[test]
fn a_transient_calling_prompt_error_does_not_persist_a_denial() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]).with_calling_answers(vec![
			Ok(true),
			Err(GenericError { reason: "confirmation channel unavailable".to_string() }),
		]);
		let service = trusted_service(&storage, &prompt);
		let network = [1; 32];
		let account = [2; 32];
		assert_eq!(
			service
				.check_or_prompt_calling(network, account, |_, _| async {
					panic!("a failed review must not commit")
				})
				.await
				.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
		);
		assert_eq!(
			service
				.authorization_status(&PermissionAuthorizationRequest::Calling { network, account })
				.await
				.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
		);
		assert_eq!(
			service
				.check_or_prompt_calling(network, account, |snapshot, status| {
					persist_calling_decision(&service, snapshot, status)
				})
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
	});
}

#[test]
fn independent_permission_services_discard_answers_after_new_policy_generations() {
	futures::executor::block_on(async {
		for request in [
			PermissionAuthorizationRequest::Calling { network: [1; 32], account: [2; 32] },
			PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Microphone),
		] {
			for replacement in [
				PermissionAuthorizationStatus::Denied,
				PermissionAuthorizationStatus::NotDetermined,
				PermissionAuthorizationStatus::Authorized,
			] {
				let storage = MemStorage::default();
				let prompt = ScriptedPrompt::new(vec![], vec![]);
				let pending = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
				let admin = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
				let snapshot = pending.authorization_snapshot(&request).await.unwrap();
				assert_eq!(snapshot.status, PermissionAuthorizationStatus::NotDetermined);
				assert_eq!(
					storage.changes.lock().unwrap().len(),
					0,
					"initializing unanswered consent must not revoke another core's receive-only call"
				);
				admin.set_authorization_status(&request, replacement).await.unwrap();
				assert!(
					!pending
						.set_authorization_status_if_unchanged(
							&snapshot,
							PermissionAuthorizationStatus::Authorized,
						)
						.await
						.unwrap()
				);
				assert_eq!(pending.authorization_status(&request).await.unwrap(), replacement);
				assert_eq!(
					storage.changes.lock().unwrap().len(),
					1,
					"only the explicit policy change notifies other cores"
				);
			}
		}
	});
}

#[test]
fn deleting_and_recreating_a_slot_cannot_resurrect_a_pending_consent() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let request = PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera);
		let old = service.authorization_snapshot(&request).await.unwrap();
		let key = CoreStorageKey::device_permission_authorization(
			&PRODUCT.product_id,
			&HostDevicePermissionRequest::Camera,
		);
		storage.clear_core_storage(key).await.unwrap();
		assert!(
			!service
				.set_authorization_status_if_unchanged(
					&old,
					PermissionAuthorizationStatus::Authorized,
				)
				.await
				.unwrap(),
			"a pre-prompt snapshot never expects a missing slot"
		);
		let fresh = service.authorization_snapshot(&request).await.unwrap();
		assert!(
			!service
				.set_authorization_status_if_unchanged(
					&old,
					PermissionAuthorizationStatus::Authorized,
				)
				.await
				.unwrap(),
			"a recreated Ask is a new generation"
		);
		assert!(
			service
				.set_authorization_status_if_unchanged(
					&fresh,
					PermissionAuthorizationStatus::Denied,
				)
				.await
				.unwrap()
		);
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);
	});
}

#[test]
fn consent_snapshot_is_bound_to_its_product() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let first = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let second = PermissionsService::new(&storage, &prompt, &OTHER_PRODUCT, &STACK);
		let camera = PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera);
		let microphone =
			PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Microphone);
		let snapshot = first.authorization_snapshot(&camera).await.unwrap();
		assert!(
			!second
				.set_authorization_status_if_unchanged(
					&snapshot,
					PermissionAuthorizationStatus::Authorized,
				)
				.await
				.unwrap()
		);
		assert_eq!(
			second.authorization_status(&camera).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
		assert_eq!(
			first.authorization_status(&microphone).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
		assert!(
			first
				.set_authorization_status_if_unchanged(
					&snapshot,
					PermissionAuthorizationStatus::Authorized,
				)
				.await
				.unwrap()
		);
	});
}

#[test]
fn repeating_an_explicit_grant_still_invalidates_the_previous_generation() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let request =
			PermissionAuthorizationRequest::Calling { network: [1; 32], account: [2; 32] };
		service
			.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized)
			.await
			.unwrap();
		let snapshot = service.authorization_snapshot(&request).await.unwrap();
		service
			.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized)
			.await
			.unwrap();
		assert!(
			!service
				.set_authorization_status_if_unchanged(
					&snapshot,
					PermissionAuthorizationStatus::Denied,
				)
				.await
				.unwrap()
		);
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::Authorized
		);
	});
}

struct PolicyChangingPrompt<'a> {
	storage: &'a MemStorage,
	replacement: PermissionAuthorizationStatus,
}

#[async_trait::async_trait]
impl Permissions for PolicyChangingPrompt<'_> {
	async fn device_permission(
		&self,
		product: &ProductContext,
		request: HostDevicePermissionRequest,
	) -> Result<PermissionDecision, GenericError> {
		PermissionsService::new(self.storage, self, product, &STACK)
			.set_authorization_status(
				&PermissionAuthorizationRequest::Device(request),
				self.replacement,
			)
			.await?;
		Ok(PermissionDecision::AllowAlways)
	}

	async fn remote_permission(
		&self,
		_product: &ProductContext,
		_request: RemotePermissionRequest,
	) -> Result<PermissionDecision, GenericError> {
		panic!("only scoped consent should be prompted");
	}
}

#[async_trait::async_trait]
impl UserConfirmation for PolicyChangingPrompt<'_> {
	async fn confirm_user_action(
		&self,
		review: UserConfirmationReview,
	) -> Result<bool, GenericError> {
		let UserConfirmationReview::Calling(review) = review else {
			panic!("only Calling consent should be confirmed");
		};
		PermissionsService::new(self.storage, self, &PRODUCT, &STACK)
			.set_authorization_status(
				&PermissionAuthorizationRequest::Calling {
					network: review.network,
					account: review.account,
				},
				self.replacement,
			)
			.await?;
		Ok(true)
	}
}

#[test]
fn calling_and_direct_device_prompts_capture_policy_before_showing_ui() {
	futures::executor::block_on(async {
		for replacement in
			[PermissionAuthorizationStatus::Denied, PermissionAuthorizationStatus::NotDetermined]
		{
			let storage = MemStorage::default();
			let prompt = PolicyChangingPrompt { storage: &storage, replacement };
			let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
			let device =
				PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Camera);
			assert_ne!(
				check_or_prompt_device(&service, HostDevicePermissionRequest::Camera)
					.await
					.unwrap(),
				PermissionAuthorizationStatus::Authorized
			);
			assert_eq!(service.authorization_status(&device).await.unwrap(), replacement);
			let calling =
				PermissionAuthorizationRequest::Calling { network: [1; 32], account: [2; 32] };
			assert_eq!(
				service
					.check_or_prompt_calling([1; 32], [2; 32], |snapshot, status| {
						persist_calling_decision(&service, snapshot, status)
					})
					.await
					.unwrap(),
				PermissionAuthorizationStatus::NotDetermined
			);
			assert_eq!(service.authorization_status(&calling).await.unwrap(), replacement);
		}
	});
}

#[test]
fn authorization_records_reject_trailing_bytes_and_unknown_formats() {
	assert_eq!(decode_authorization(&[0]), Some(PermissionAuthorizationStatus::Authorized));
	assert_eq!(decode_authorization(&[1]), Some(PermissionAuthorizationStatus::Denied));
	assert_eq!(decode_authorization(&[2]), Some(PermissionAuthorizationStatus::NotDetermined));
	for malformed in [vec![], vec![0, 0], vec![1, 0], vec![2; 33], vec![2; 35], vec![3; 34]] {
		assert_eq!(decode_authorization(&malformed), None);
	}
	for (status, stored) in [
		(PermissionAuthorizationStatus::Authorized, 0),
		(PermissionAuthorizationStatus::Denied, 1),
		(PermissionAuthorizationStatus::NotDetermined, 2),
	] {
		let record = stamped_authorization(status).unwrap();
		assert_eq!((record.len(), record[0], record[33]), (34, 2, stored));
		assert_eq!(decode_authorization(&record), Some(status));
	}
	let mut record = stamped_authorization(PermissionAuthorizationStatus::Authorized).unwrap();
	record[33] = 3;
	assert_eq!(decode_authorization(&record), None);
}

#[test]
fn host_refresh_reads_product_policy_without_os_overlay() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let os = ScriptedStatus::always(DevicePermissionStatus::Denied);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
			.with_status_host(Some(&os));
		let request =
			PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Microphone);
		service
			.set_authorization_status(&request, PermissionAuthorizationStatus::Authorized)
			.await
			.unwrap();
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);
		assert_eq!(
			service.stored_authorization_status(request).await.unwrap(),
			PermissionAuthorizationStatus::Authorized
		);
	});
}

#[test]
fn accepted_foreign_cas_notifies_after_its_requester_is_dropped() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let reader = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let request =
			PermissionAuthorizationRequest::Calling { network: [1; 32], account: [2; 32] };
		let snapshot = reader.authorization_snapshot(&request).await.unwrap();
		let foreign = DeferredCasStorage { inner: &storage, pending: Mutex::new(None) };
		let requester = PermissionsService::new(&foreign, &prompt, &PRODUCT, &STACK);
		let mut decision = Box::pin(requester.set_authorization_status_if_unchanged(
			&snapshot,
			PermissionAuthorizationStatus::Denied,
		));
		assert!(futures::poll!(decision.as_mut()).is_pending());
		drop(decision);
		assert!(foreign.complete_host_job().await.unwrap());
		assert_eq!(
			reader.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);
		assert_eq!(
			storage.changes.lock().unwrap().len(),
			1,
			"persisted revocation must notify even when Rust cannot resume after CAS"
		);
	});
}

#[test]
fn dropped_foreign_approval_cannot_overwrite_a_newer_reset() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let admin = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let request =
			PermissionAuthorizationRequest::Device(HostDevicePermissionRequest::Microphone);
		let snapshot = admin.authorization_snapshot(&request).await.unwrap();
		let foreign = DeferredCasStorage { inner: &storage, pending: Mutex::new(None) };
		let requester = PermissionsService::new(&foreign, &prompt, &PRODUCT, &STACK);
		let mut decision = Box::pin(requester.set_authorization_status_if_unchanged(
			&snapshot,
			PermissionAuthorizationStatus::Authorized,
		));
		assert!(futures::poll!(decision.as_mut()).is_pending());
		drop(decision);
		admin
			.set_authorization_status(&request, PermissionAuthorizationStatus::NotDetermined)
			.await
			.unwrap();
		assert!(!foreign.complete_host_job().await.unwrap());
		assert_eq!(
			admin.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
		assert_eq!(
			storage.changes.lock().unwrap().len(),
			1,
			"only the newer reset notifies; rejected late approval never does"
		);
	});
}

use crate::test_support::StubPlatform;

#[test]
fn old_permission_storage_never_authorizes_jam_or_balance() {
	futures::executor::block_on(async {
		for stored in [0u8, 1u8] {
			let storage = MemStorage::default();
			// Qualified integration: outer PermissionAuthorization2,
			// product string, request Remote1, private JamPeers5, genesis.
			let legacy_key = (2u8, "product.dot", 1u8, 5u8, [7u8; 32]).encode();
			storage.inner.lock().await.insert(hex::encode(legacy_key), vec![stored]);
			let prompt = ScriptedPrompt::new(vec![], vec![]);
			let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
			assert_eq!(
				service
					.peek_remote(&remote(RemotePermission::JamPeers { genesis: [7; 32] }))
					.await
					.unwrap(),
				PermissionAuthorizationStatus::NotDetermined
			);
			assert_eq!(
				service.peek_remote(&remote(RemotePermission::BalanceAccess)).await.unwrap(),
				PermissionAuthorizationStatus::NotDetermined
			);
		}
	});
}

#[test]
fn administration_cancels_pending_identity_and_chat_consent() {
	futures::executor::block_on(async {
		for request in [
			PermissionAuthorizationRequest::IdentityDisclosure,
			PermissionAuthorizationRequest::ChatAuthority,
		] {
			let storage = MemStorage::default();
			let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowAlways]);
			let authority = Arc::new(PermissionAuthority::default());
			let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
				.with_authority(Arc::clone(&authority));
			let admin = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
				.with_authority(authority);
			let pending_answer = prompt.remote_answers.lock().await;
			let mut consent = Box::pin(async {
				match request {
					PermissionAuthorizationRequest::IdentityDisclosure => {
						assert_eq!(
							service.check_or_prompt_identity_disclosure(|| true).await.unwrap(),
							PermissionAuthorizationStatus::NotDetermined
						);
					},
					PermissionAuthorizationRequest::ChatAuthority => {
						assert_eq!(
							service.check_or_prompt_chat_authority().await.unwrap(),
							ChatAuthorityConsent::Refused
						);
					},
					_ => unreachable!(),
				}
			});
			assert!(futures::poll!(&mut consent).is_pending());
			admin
				.set_authorization_status(&request, PermissionAuthorizationStatus::Denied)
				.await
				.unwrap();
			consent.await;
			drop(pending_answer);
			assert_eq!(
				service.authorization_status(&request).await.unwrap(),
				PermissionAuthorizationStatus::Denied
			);
		}
	});
}

#[test]
fn authority_reset_fences_an_identity_decision_waiting_to_commit() {
	futures::executor::block_on(async {
		for product in [Some(&PRODUCT.product_id), None] {
			let storage = MemStorage::default();
			let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowAlways]);
			let authority = Arc::new(PermissionAuthority::default());
			let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
				.with_authority(authority.clone());
			let pending_answer = prompt.remote_answers.lock().await;
			let mut consent = Box::pin(service.check_or_prompt_identity_disclosure(|| true));
			assert!(futures::poll!(&mut consent).is_pending());

			let mutation = authority.mutation.lock().await;
			drop(pending_answer);
			assert!(futures::poll!(&mut consent).is_pending());
			drop(mutation);
			drop(authority.invalidate_pending(product).await);

			assert!(consent.await.is_err());
			assert_eq!(
				service
					.authorization_status(&PermissionAuthorizationRequest::IdentityDisclosure)
					.await
					.unwrap(),
				PermissionAuthorizationStatus::NotDetermined,
			);
		}
	});
}

#[test]
fn authority_reset_serializes_with_an_identity_decision_already_writing() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowAlways]);
		let authority = Arc::new(PermissionAuthority::default());
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
			.with_authority(authority.clone());
		let pending_answer = prompt.remote_answers.lock().await;
		let mut consent = Box::pin(service.check_or_prompt_identity_disclosure(|| true));
		assert!(futures::poll!(&mut consent).is_pending());

		let pending_write = storage.inner.lock().await;
		drop(pending_answer);
		assert!(futures::poll!(&mut consent).is_pending());
		let mut reset = Box::pin(authority.invalidate_pending(None));
		assert!(futures::poll!(&mut reset).is_pending());

		drop(pending_write);
		assert_eq!(consent.await.unwrap(), PermissionAuthorizationStatus::Authorized);
		drop(reset.await);
		assert_eq!(
			service
				.authorization_status(&PermissionAuthorizationRequest::IdentityDisclosure)
				.await
				.unwrap(),
			PermissionAuthorizationStatus::Authorized,
		);
	});
}

#[test]
fn identity_consent_checks_captured_authority_before_persisting() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowAlways]);
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let current = std::sync::atomic::AtomicBool::new(true);
		let pending_answer = prompt.remote_answers.lock().await;
		let mut consent = Box::pin(
			service.check_or_prompt_identity_disclosure(|| current.load(Ordering::SeqCst)),
		);
		assert!(futures::poll!(&mut consent).is_pending());
		current.store(false, Ordering::SeqCst);
		drop(pending_answer);
		assert!(consent.await.is_err());
		assert_eq!(
			service
				.authorization_status(&PermissionAuthorizationRequest::IdentityDisclosure)
				.await
				.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
		);
	});
}

#[test]
fn trusted_products_still_require_profile_disclosure() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);
	assert_eq!(
		futures::executor::block_on(
			service.authorization_status(&PermissionAuthorizationRequest::ProfileDisclosure)
		)
		.unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
}

#[test]
fn administration_cancels_pending_profile_disclosure() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::decisions(vec![], vec![PermissionDecision::AllowAlways]);
		let authority = Arc::new(PermissionAuthority::default());
		let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
			.with_authority(Arc::clone(&authority));
		let admin =
			PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK).with_authority(authority);
		let request = PermissionAuthorizationRequest::ProfileDisclosure;
		let pending_answer = prompt.remote_answers.lock().await;
		let mut consent = Box::pin(service.check_or_prompt_profile_disclosure());
		assert!(futures::poll!(&mut consent).is_pending());
		admin
			.set_authorization_status(&request, PermissionAuthorizationStatus::Denied)
			.await
			.unwrap();
		assert_eq!(consent.await.unwrap(), PermissionAuthorizationStatus::NotDetermined);
		drop(pending_answer);
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);
	});
}

#[test]
fn trusted_products_still_require_chat_authority() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = trusted_service(&storage, &prompt);
	assert_eq!(
		futures::executor::block_on(
			service.authorization_status(&PermissionAuthorizationRequest::ChatAuthority)
		)
		.unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
}

#[test]
fn chat_authority_uses_its_own_cached_permission() {
	let platform = StubPlatform { chat_authority_confirmed: true, ..Default::default() };
	let chat_product = ProductContext::new_with_execution(
		ProductId::for_test("chat.paseo"),
		crate::platform::ExecutableKind::Worker,
	);
	let service = PermissionsService::new(&platform, &platform, &chat_product, &STACK);

	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_chat_authority()).unwrap(),
		ChatAuthorityConsent::Persisted
	);
	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_chat_authority()).unwrap(),
		ChatAuthorityConsent::Persisted
	);
	assert_eq!(
		platform.chat_authority_reviews.lock().as_slice(),
		&[ChatAuthorityReview { product_id: "chat.paseo".to_string() }]
	);
	assert_eq!(platform.identity_disclosure_calls.load(Ordering::SeqCst), 0);
	assert_eq!(
		futures::executor::block_on(
			service.authorization_status(&PermissionAuthorizationRequest::IdentityDisclosure)
		)
		.unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
}

#[test]
fn chat_authority_allow_once_is_not_cached_in_the_execution() {
	let platform = StubPlatform { chat_authority_confirmed: false, ..Default::default() };
	platform
		.permission_confirmation_decisions
		.lock()
		.expect("permission confirmation mutex poisoned")
		.push_back(PermissionDecision::AllowOnce);
	let chat_product = ProductContext::new_with_execution(
		ProductId::for_test("chat.paseo"),
		crate::platform::ExecutableKind::Worker,
	);
	let grants = Arc::new(TemporaryPermissions::default());
	let service = PermissionsService::new(&platform, &platform, &chat_product, &STACK)
		.with_temporary_permissions(Arc::clone(&grants));

	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_chat_authority()).unwrap(),
		ChatAuthorityConsent::Session
	);
	assert_eq!(platform.chat_authority_reviews.lock().len(), 1);
	let request = PermissionAuthorizationRequest::ChatAuthority;
	assert_eq!(
		futures::executor::block_on(service.authorization_status(&request)).unwrap(),
		PermissionAuthorizationStatus::NotDetermined
	);
	assert!(
		!grants.authorize(
			&CoreStorageKey::chat_authority_authorization(&ProductId::for_test("chat.paseo")),
			false,
		),
		"execution grants must not extend Chat consent across wallet sessions"
	);
	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_chat_authority()).unwrap(),
		ChatAuthorityConsent::Refused
	);
	assert_eq!(platform.chat_authority_reviews.lock().len(), 2);

	futures::executor::block_on(
		service.set_authorization_status(&request, PermissionAuthorizationStatus::Denied),
	)
	.unwrap();
	assert_eq!(
		futures::executor::block_on(service.check_or_prompt_chat_authority()).unwrap(),
		ChatAuthorityConsent::Refused
	);
	assert_eq!(platform.chat_authority_reviews.lock().len(), 2);
}

#[test]
fn trusted_products_cannot_bypass_explicit_chat_or_profile_denial() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		// Either callback would panic: a saved refusal must not ask again.
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let service = trusted_service(&storage, &prompt);
		for request in [
			PermissionAuthorizationRequest::ChatAuthority,
			PermissionAuthorizationRequest::ProfileDisclosure,
		] {
			service
				.set_authorization_status(&request, PermissionAuthorizationStatus::Denied)
				.await
				.unwrap();
			assert_eq!(
				service.authorization_status(&request).await.unwrap(),
				PermissionAuthorizationStatus::Denied,
			);
		}
		assert_eq!(
			service.check_or_prompt_chat_authority().await.unwrap(),
			ChatAuthorityConsent::Refused,
		);
		assert_eq!(
			service.check_or_prompt_profile_disclosure().await.unwrap(),
			PermissionAuthorizationStatus::Denied,
		);
	});
}

#[test]
fn resetting_feature_consent_cancels_an_old_prompt_without_saving_its_answer() {
	futures::executor::block_on(async {
		for request in [
			PermissionAuthorizationRequest::ChatAuthority,
			PermissionAuthorizationRequest::ProfileDisclosure,
		] {
			for decision in [PermissionDecision::AllowOnce, PermissionDecision::AllowAlways] {
				let storage = MemStorage::default();
				let prompt = ScriptedPrompt::decisions(vec![], vec![decision]);
				let authority = Arc::new(PermissionAuthority::default());
				let execution = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
					.with_authority(Arc::clone(&authority));
				let admin = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK)
					.with_authority(authority);
				let pending_answer = prompt.remote_answers.lock().await;
				let mut consent = Box::pin(async {
					match request {
						PermissionAuthorizationRequest::ChatAuthority => assert_eq!(
							execution.check_or_prompt_chat_authority().await.unwrap(),
							ChatAuthorityConsent::Refused,
						),
						PermissionAuthorizationRequest::ProfileDisclosure => assert_eq!(
							execution.check_or_prompt_profile_disclosure().await.unwrap(),
							PermissionAuthorizationStatus::NotDetermined,
						),
						_ => unreachable!(),
					}
				});
				assert!(futures::poll!(&mut consent).is_pending());
				admin
					.set_authorization_status(
						&request,
						PermissionAuthorizationStatus::NotDetermined,
					)
					.await
					.unwrap();
				consent.await;
				drop(pending_answer);
				assert_eq!(
					execution.authorization_status(&request).await.unwrap(),
					PermissionAuthorizationStatus::NotDetermined,
				);
			}
		}
	});
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn canonical_policy_edits_fence_late_consent_and_reject_unscoped_calling() {
	futures::executor::block_on(async {
		let storage = MemStorage::default();
		let prompt = ScriptedPrompt::new(vec![], vec![]);
		let execution = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let settings = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
		let scoped = PermissionAuthorizationRequest::Calling { network: [1; 32], account: [2; 32] };
		let snapshot = execution.authorization_snapshot(&scoped).await.unwrap();

		settings
			.set_canonical_authorization_status(&scoped, PermissionAuthorizationStatus::Denied)
			.await
			.unwrap();
		assert!(
			!execution
				.set_authorization_status_if_unchanged(
					&snapshot,
					PermissionAuthorizationStatus::Authorized,
				)
				.await
				.unwrap()
		);
		assert_eq!(
			execution.authorization_status(&scoped).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);

		let unscoped = PermissionAuthorizationRequest::Remote(remote(RemotePermission::Calling));
		let authorized = PermissionAuthorizationStatus::Authorized;
		assert!(
			settings
				.set_canonical_authorization_status(&unscoped, authorized)
				.await
				.is_err()
		);
		assert!(
			settings
				.commit_if_current(&unscoped, authorized, settings.scope().revision())
				.await
				.is_err()
		);
		assert!(settings.import_authorization_status(&unscoped, authorized).await.is_err());
		assert!(
			stored_authorization_status(
				&storage,
				authorization_key(&PRODUCT.product_id, &unscoped)
			)
			.await
			.unwrap()
			.is_none()
		);
	});
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn resetting_a_permission_prevents_reimporting_a_legacy_grant() {
	let storage = MemStorage::default();
	let prompt = ScriptedPrompt::new(vec![], vec![]);
	let service = PermissionsService::new(&storage, &prompt, &PRODUCT, &STACK);
	let request = PermissionAuthorizationRequest::Remote(remote(RemotePermission::ChainSubmit));
	futures::executor::block_on(async {
		service
			.set_canonical_authorization_status(
				&request,
				PermissionAuthorizationStatus::NotDetermined,
			)
			.await
			.unwrap();
		service
			.import_authorization_status(&request, PermissionAuthorizationStatus::Authorized)
			.await
			.unwrap();
		assert_eq!(
			service.authorization_status(&request).await.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
		);
		assert_eq!(
			stored_authorization_status(
				&storage,
				authorization_key(&PRODUCT.product_id, &request),
			)
			.await
			.unwrap(),
			Some(PermissionAuthorizationStatus::NotDetermined),
		);
	});
}
