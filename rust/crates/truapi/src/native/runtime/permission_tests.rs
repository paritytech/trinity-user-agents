use super::*;
use crate::{
	native::tests::{
		EventCallbacks, native_bundled_stack, native_execution_config, native_host_runtime_config,
	},
	platform::{CoreStorageKey, PermissionDecision},
};
use truapi::latest::{RemotePermission, RemotePermissionRequest};

fn block_on<T>(future: impl Future<Output = T>) -> T {
	// Native construction synchronously opens its database through the futures
	// executor; use the existing native Tokio test convention around that API.
	tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("test runtime")
		.block_on(future)
}

fn request() -> PermissionAuthorizationRequest {
	PermissionAuthorizationRequest::Remote(RemotePermissionRequest {
		permission: RemotePermission::ChainSubmit,
	})
}

fn host(callbacks: &Arc<EventCallbacks>) -> Arc<NativeTrUApiHostRuntime> {
	try_host(callbacks).unwrap()
}

fn try_host(
	callbacks: &Arc<EventCallbacks>,
) -> Result<Arc<NativeTrUApiHostRuntime>, NativeRuntimeConfigError> {
	let mut config = native_host_runtime_config();
	config.stack = native_bundled_stack(&crate::test_support::test_descriptor(
		"dot", [0xa2; 32], [0xbb; 32], [0xcc; 32],
	));
	// A signed fixture may exercise the reserved Polkadot product namespace.
	config.stack.allows_reserved_values = true;
	NativeTrUApiHostRuntime::with_runtime_config(callbacks.clone(), config)
}

fn open(
	host: &NativeTrUApiHostRuntime,
	callbacks: &Arc<EventCallbacks>,
	product: &str,
) -> Arc<NativeProductExecution> {
	host.open_product_execution(
		callbacks.clone(),
		None,
		None,
		None,
		native_execution_config(product, ExecutableKind::App),
	)
	.unwrap()
}

fn entry(status: PermissionAuthorizationStatus) -> PermissionAuthorizationEntry {
	PermissionAuthorizationEntry { request: request(), status }
}

#[test]
fn legacy_tag_five_jam_peers_never_grants_balance_and_prompts_again() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks {
			remote_permission_result: Ok(PermissionDecision::AllowAlways),
			..EventCallbacks::new()
		});
		migrate_chat_authority_permissions(callbacks.as_ref()).await.unwrap();
		seity_storage_migration::migrate(callbacks.as_ref()).await.unwrap();
		let product = ProductId::for_test("settings.dot");
		let genesis = [0xa5u8; 32];
		// #1010: CoreStorageKey::PermissionAuthorization(2), product string,
		// PermissionAuthorizationRequest::Remote(1), JamPeers(5), raw genesis.
		let old_key = (2u8, product.as_str(), 1u8, 5u8, genesis).encode();
		assert_eq!(
			crate::platform::describe_core_storage_key(&old_key),
			Err(crate::platform::CoreStorageKeyDescriptionError::TrailingBytes),
		);
		let balance = RemotePermissionRequest { permission: RemotePermission::BalanceAccess };
		let balance_key = CoreStorageKey::remote_permission_authorization(&product, &balance);
		{
			let mut storage = callbacks.core_storage.lock().unwrap();
			// StoredAuthorizationStatus::Authorized was SCALE discriminant zero.
			storage.insert(old_key.clone(), vec![0]);
			// A device that previously ran plain 0.33 also asks for balance again.
			storage.insert(balance_key.encode(), vec![0]);
		}

		callbacks.core_storage_keys_failure.store(true, Ordering::SeqCst);
		assert!(matches!(
			NativeTrUApiHostRuntime::with_runtime_config(
				callbacks.clone(),
				native_host_runtime_config(),
			),
			Err(NativeRuntimeConfigError::RuntimeUnavailable { reason })
				if reason.starts_with("could not migrate JAM peer permissions:")
		));
		assert!(callbacks.core_storage.lock().unwrap().contains_key(&old_key));
		callbacks.core_storage_keys_failure.store(false, Ordering::SeqCst);

		let runtime = host(&callbacks);
		assert!(!callbacks.core_storage.lock().unwrap().contains_key(&old_key));
		assert!(runtime.permission_authorizations(product.clone()).await.unwrap().is_empty());
		assert!(runtime.permission_authorization_products().await.unwrap().is_empty());
		let execution = open(&runtime, &callbacks, product.as_str());
		let admin = execution.admin();
		let connection = admin.product_runtime().connection();
		let balance = PermissionAuthorizationRequest::Remote(balance);
		assert_eq!(
			connection
				.permission_authorization_statuses(vec![balance.clone()])
				.await
				.unwrap(),
			[PermissionAuthorizationStatus::NotDetermined],
		);
		assert_eq!(callbacks.remote_permission_calls.load(Ordering::SeqCst), 0);

		connection.require_jam_peers(genesis).await.unwrap();
		assert_eq!(callbacks.remote_permission_calls.load(Ordering::SeqCst), 1);
		connection.require_jam_peers(genesis).await.unwrap();
		assert_eq!(callbacks.remote_permission_calls.load(Ordering::SeqCst), 1);
		let entries = runtime.permission_authorizations(product.clone()).await.unwrap();
		assert_eq!(entries.len(), 1);
		assert_eq!(entries[0].status, PermissionAuthorizationStatus::Authorized);
		assert_eq!(
			entries[0].request,
			PermissionAuthorizationRequest::Remote(RemotePermissionRequest {
				permission: RemotePermission::JamPeers { genesis },
			}),
		);

		runtime
			.set_permission_authorization_status(
				product.clone(),
				balance.clone(),
				PermissionAuthorizationStatus::Authorized,
			)
			.await
			.unwrap();
		drop(execution);
		drop(runtime);

		let restarted = host(&callbacks);
		let current = restarted.permission_authorizations(product.clone()).await.unwrap();
		assert_eq!(current.len(), 2);
		assert!(current.iter().any(|entry| entry.request == balance
			&& entry.status == PermissionAuthorizationStatus::Authorized));
		let execution = open(&restarted, &callbacks, product.as_str());
		execution
			.admin()
			.product_runtime()
			.connection()
			.require_jam_peers(genesis)
			.await
			.unwrap();
		assert_eq!(callbacks.remote_permission_calls.load(Ordering::SeqCst), 1);
	});
}

// #1217 b0dacfb836: PermissionAuthorization (2), SCALE String "settings.dot"
// (12 UTF-8 bytes), then unit ChatAuthority (4). Authorized is stored as 0.
const DEPLOYED_CHAT_KEY: &[u8] = b"\x02\x30settings.dot\x04";
const DEPLOYED_CHAT_VALUE: &[u8] = &[0];

#[test]
fn unmigrated_deployed_chat_consent_neither_grants_nor_decodes_as_cross_product_signature() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let runtime = host(&callbacks);
		// Insert after startup to exercise the current reader without migration.
		callbacks
			.core_storage
			.lock()
			.unwrap()
			.insert(DEPLOYED_CHAT_KEY.to_vec(), DEPLOYED_CHAT_VALUE.to_vec());
		assert!(CoreStorageKey::decode(&mut &*DEPLOYED_CHAT_KEY).is_err());
		let execution = open(&runtime, &callbacks, "settings.dot");
		for request in [
			PermissionAuthorizationRequest::ChatAuthority,
			PermissionAuthorizationRequest::CrossProductSignature {
				target_product_id: ProductId::for_test("other.dot"),
				kind: crate::platform::CrossProductSignatureKind::Payload,
			},
		] {
			assert_eq!(
				execution.permission_authorization_status(request).await.unwrap(),
				PermissionAuthorizationStatus::NotDetermined,
			);
		}
		assert!(
			runtime
				.permission_authorizations(ProductId::for_test("settings.dot"))
				.await
				.is_err()
		);
	});
}

#[test]
fn migrated_chat_consent_preserves_exact_decisions_and_cross_product_signatures() {
	block_on(async {
		use crate::platform::CrossProductSignatureKind;

		let callbacks = Arc::new(EventCallbacks::new());
		let product = ProductId::for_test("settings.dot");
		let cross_product = crate::host_internal::permissions::cross_product_signature_key(
			&product,
			&ProductId::for_test("other.dot"),
			CrossProductSignatureKind::Payload,
		)
		.encode();
		let same_prefix = [DEPLOYED_CHAT_KEY, b"\x14other\x00"].concat();
		{
			let mut storage = callbacks.core_storage.lock().unwrap();
			storage.insert(DEPLOYED_CHAT_KEY.to_vec(), DEPLOYED_CHAT_VALUE.to_vec());
			storage.insert(b"\x02\x18no.dot\x04".to_vec(), vec![1]);
			storage.insert(b"\x02\x24reset.dot\x04".to_vec(), vec![2]);
			storage.insert(cross_product.clone(), vec![0]);
			storage.insert(same_prefix.clone(), vec![1]);
			storage.insert(b"other-permission-migration/v034".to_vec(), vec![1]);
		}

		let runtime = host(&callbacks);
		let records = runtime.permission_authorizations(product.clone()).await.unwrap();
		assert_eq!(records.len(), 1);
		assert_eq!(records[0].request, PermissionAuthorizationRequest::ChatAuthority);
		assert_eq!(records[0].status, PermissionAuthorizationStatus::Authorized);
		let execution = open(&runtime, &callbacks, product.as_str());
		assert_eq!(
			execution
				.permission_authorization_status(
					PermissionAuthorizationRequest::CrossProductSignature {
						target_product_id: ProductId::for_test("other.dot"),
						kind: CrossProductSignatureKind::Payload,
					}
				)
				.await
				.unwrap(),
			PermissionAuthorizationStatus::NotDetermined,
		);
		let storage = callbacks.core_storage.lock().unwrap();
		assert_eq!(storage.get(b"\x02\x30settings.dot\x09".as_slice()), Some(&vec![0]));
		assert_eq!(storage.get(b"\x02\x18no.dot\x09".as_slice()), Some(&vec![1]));
		assert_eq!(storage.get(b"\x02\x24reset.dot\x09".as_slice()), Some(&vec![2]));
		for old in [DEPLOYED_CHAT_KEY, b"\x02\x18no.dot\x04", b"\x02\x24reset.dot\x04"] {
			assert!(!storage.contains_key(old));
		}
		assert_eq!(storage.get(&cross_product), Some(&vec![0]));
		assert_eq!(storage.get(&same_prefix), Some(&vec![1]));
		assert_eq!(storage.get(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY), Some(&vec![1]));
		assert_eq!(
			storage.get(crate::native::MEDIA_PERMISSION_MIGRATION_KEY),
			Some(&vec![1]),
		);
		assert_eq!(storage.get(b"other-permission-migration/v034".as_slice()), Some(&vec![1]));
	});
}

#[test]
fn chat_migration_preserves_canonical_decisions_and_skips_after_its_marker() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let canonical = b"\x02\x30settings.dot\x09".as_slice();
		{
			let mut storage = callbacks.core_storage.lock().unwrap();
			storage.insert(DEPLOYED_CHAT_KEY.to_vec(), DEPLOYED_CHAT_VALUE.to_vec());
			storage.insert(canonical.to_vec(), vec![2]);
		}
		drop(host(&callbacks));
		{
			let mut storage = callbacks.core_storage.lock().unwrap();
			assert_eq!(storage.get(canonical), Some(&vec![2]));
			assert!(!storage.contains_key(DEPLOYED_CHAT_KEY));
			storage.insert(DEPLOYED_CHAT_KEY.to_vec(), DEPLOYED_CHAT_VALUE.to_vec());
		}
		callbacks.core_storage_keys_failure.store(true, Ordering::SeqCst);
		drop(host(&callbacks)); // No enumeration once marked.
		let storage = callbacks.core_storage.lock().unwrap();
		assert_eq!(storage.get(canonical), Some(&vec![2]));
		assert_eq!(storage.get(DEPLOYED_CHAT_KEY).map(Vec::as_slice), Some(DEPLOYED_CHAT_VALUE));
	});
}

#[test]
fn chat_migration_closes_on_storage_errors_and_retries_without_losing_consent() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let canonical = b"\x02\x30settings.dot\x09".as_slice();
		callbacks
			.core_storage
			.lock()
			.unwrap()
			.insert(DEPLOYED_CHAT_KEY.to_vec(), DEPLOYED_CHAT_VALUE.to_vec());
		for failure in [
			&callbacks.core_storage_keys_failure,
			&callbacks.core_storage_write_failure,
			&callbacks.core_storage_clear_failure,
		] {
			failure.store(true, Ordering::SeqCst);
			assert!(matches!(
				try_host(&callbacks),
				Err(NativeRuntimeConfigError::RuntimeUnavailable { reason })
					if reason.starts_with("could not migrate Chat authority permissions"),
			));
			let storage = callbacks.core_storage.lock().unwrap();
			assert!(!storage.contains_key(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY));
			assert_eq!(
				storage.get(DEPLOYED_CHAT_KEY).map(Vec::as_slice),
				Some(DEPLOYED_CHAT_VALUE)
			);
			failure.store(false, Ordering::SeqCst);
		}
		// The failed clear must not roll back the copy or mark the migration.
		assert_eq!(callbacks.core_storage.lock().unwrap().get(canonical), Some(&vec![0]));
		drop(host(&callbacks));
		let storage = callbacks.core_storage.lock().unwrap();
		assert_eq!(storage.get(canonical), Some(&vec![0]));
		assert!(!storage.contains_key(DEPLOYED_CHAT_KEY));
		assert_eq!(storage.get(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY), Some(&vec![1]));
	});
}

#[test]
fn chat_migration_rejects_a_noncanonical_decision_and_never_matches_malformed_keys() {
	assert!(!is_deployed_chat_authority_key(b"\x02\x31\x00settings.dot\x04"));
	assert!(!is_deployed_chat_authority_key(b"\x02\x04\xff\x04"));
	assert!(!is_deployed_chat_authority_key(b"\x02\x30settings.dot\x04\xff"));
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		callbacks
			.core_storage
			.lock()
			.unwrap()
			.insert(DEPLOYED_CHAT_KEY.to_vec(), vec![0, 1]);
		assert!(matches!(
			try_host(&callbacks),
			Err(NativeRuntimeConfigError::RuntimeUnavailable { reason })
				if reason.contains("invalid deployed Chat authority decision"),
		));
		let storage = callbacks.core_storage.lock().unwrap();
		assert_eq!(storage.get(DEPLOYED_CHAT_KEY), Some(&vec![0, 1]));
		assert!(!storage.contains_key(b"\x02\x30settings.dot\x09".as_slice()));
		assert!(!storage.contains_key(CHAT_AUTHORITY_PERMISSION_MIGRATION_KEY));
	});
}

#[test]
fn native_permission_settings_enumerate_existing_grants_and_preserve_canonical_resets() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		// Bytes written by the old native runtime, before settings integration.
		let key = CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("settings.dot"),
			&RemotePermissionRequest { permission: RemotePermission::ChainSubmit },
		);
		callbacks.core_storage.lock().expect("storage").insert(key.encode(), vec![1]);
		callbacks.core_storage.lock().expect("storage").insert(
			CoreStorageKey::product_account_access_authorization(
				&ProductId::for_test("settings.dot"),
				&ProductId::for_test("other.dot"),
			)
			.encode(),
			vec![0],
		);
		let runtime = host(&callbacks);
		let records = runtime
			.permission_authorizations(ProductId::for_test("settings.dot"))
			.await
			.unwrap();
		assert_eq!(records.len(), 2);
		assert!(records.iter().any(|record| record.request == request()
			&& record.status == PermissionAuthorizationStatus::Denied));
		assert!(records.iter().any(|record| matches!(&record.request,
			PermissionAuthorizationRequest::AccountAccess { target_product_id }
			if target_product_id.as_str() == "other.dot")));
		let imported = runtime
			.import_permission_authorizations(
				ProductId::for_test("settings.dot"),
				vec![entry(PermissionAuthorizationStatus::Authorized)],
			)
			.await
			.unwrap();
		assert!(imported.iter().any(|record| record.request == request()
			&& record.status == PermissionAuthorizationStatus::Denied));
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				request(),
				PermissionAuthorizationStatus::NotDetermined,
			)
			.await
			.unwrap();
		let restarted = host(&callbacks);
		let imported = restarted
			.import_permission_authorizations(
				ProductId::for_test("settings.dot"),
				vec![entry(PermissionAuthorizationStatus::Authorized)],
			)
			.await
			.unwrap();
		assert!(imported.iter().any(|record| record.request == request()
			&& record.status == PermissionAuthorizationStatus::NotDetermined));
		assert!(
			restarted
				.permission_authorization_products()
				.await
				.unwrap()
				.contains(&"settings.dot".to_string())
		);
		assert!(callbacks.permission_changes.lock().contains(&"settings.dot".to_string()));
	});
}

#[test]
fn native_migration_removes_legacy_remote_calling_without_granting_nft_purse_read() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let product = ProductId::for_test("media-settings.dot");
		let mut legacy_calling = vec![2];
		legacy_calling.extend(product.as_str().encode());
		legacy_calling.extend([1, 6]);
		let nft = RemotePermissionRequest {
			permission: RemotePermission::NftPurseRead { owner: truapi::v01::NftPurseOwner::Root },
		};
		let nft_key = CoreStorageKey::remote_permission_authorization(&product, &nft).encode();
		{
			let mut storage = callbacks.core_storage.lock().unwrap();
			storage.insert(legacy_calling.clone(), vec![0]);
			// This prefix also matches a row with a tail that decodes as an NFT grant.
			storage.insert(nft_key.clone(), vec![0]);
		}

		let runtime = host(&callbacks);
		assert!(runtime.permission_authorizations(product.clone()).await.unwrap().is_empty());
		let storage = callbacks.core_storage.lock().unwrap();
		assert!(!storage.contains_key(&legacy_calling));
		assert!(!storage.contains_key(&nft_key));
	});
}

#[test]
fn native_migration_preserves_grants_written_after_the_marker() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let product = ProductId::for_test("media-settings.dot");
		let nft = PermissionAuthorizationRequest::Remote(RemotePermissionRequest {
			permission: RemotePermission::NftPurseRead { owner: truapi::v01::NftPurseOwner::Root },
		});
		let runtime = host(&callbacks);
		assert!(
			callbacks.core_storage.lock().unwrap()
				.contains_key(crate::native::MEDIA_PERMISSION_MIGRATION_KEY),
		);
		runtime
			.set_permission_authorization_status(
				product.clone(),
				nft.clone(),
				PermissionAuthorizationStatus::Authorized,
			)
			.await
			.unwrap();
		drop(runtime);

		let restarted = host(&callbacks);
		let grants = restarted.permission_authorizations(product).await.unwrap();
		let [grant] = grants.as_slice() else { panic!("expected one persisted grant: {grants:?}") };
		assert_eq!(grant.request, nft);
		assert_eq!(grant.status, PermissionAuthorizationStatus::Authorized);
	});
}

#[test]
fn native_migration_preserves_scoped_calling_grants_unchanged() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let product = ProductId::for_test("media-settings.dot");
		let network = [1; 32];
		let account = [2; 32];
		let mut scoped_calling = vec![2];
		scoped_calling.extend(product.as_str().encode());
		scoped_calling.push(7);
		scoped_calling.extend(network);
		scoped_calling.extend(account);
		callbacks.core_storage.lock().unwrap().insert(scoped_calling.clone(), vec![0]);

		let runtime = host(&callbacks);
		let grants = runtime.permission_authorizations(product).await.unwrap();
		let [grant] = grants.as_slice() else { panic!("expected one scoped grant: {grants:?}") };
		assert_eq!(grant.request, PermissionAuthorizationRequest::Calling { network, account });
		assert_eq!(grant.status, PermissionAuthorizationStatus::Authorized);
		assert_eq!(
			callbacks.core_storage.lock().unwrap().get(&scoped_calling).map(Vec::as_slice),
			Some(&[0][..]),
		);
	});
}

#[test]
fn native_permission_settings_only_show_the_products_chat_and_allowance_grants() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let product = ProductId::for_test("settings.dot");
		let unrelated = ProductId::for_test("other.dot");
		let derivation_index = Some(v01::DerivationIndex::Index(7));
		{
			let mut storage = callbacks.core_storage.lock().unwrap();
			for (key, status) in [
				(CoreStorageKey::chat_authority_authorization(&product), 0),
				(
					CoreStorageKey::statement_store_allowance_authorization(
						&product,
						derivation_index.clone(),
					),
					1,
				),
				(CoreStorageKey::chat_authority_authorization(&unrelated), 1),
			] {
				storage.insert(key.encode(), vec![status]);
			}
		}
		let records = host(&callbacks).permission_authorizations(product).await.unwrap();
		assert_eq!(records.len(), 2);
		assert!(
			records
				.iter()
				.any(|record| record.request == PermissionAuthorizationRequest::ChatAuthority
					&& record.status == PermissionAuthorizationStatus::Authorized)
		);
		assert!(records.iter().any(|record| matches!(
			&record.request,
			PermissionAuthorizationRequest::StatementStoreAllowance { derivation_index: index } if index == &derivation_index
		) &&
			record.status == PermissionAuthorizationStatus::Denied));
	});
}

#[test]
fn native_permission_revocation_cancels_pending_prompt_and_all_sibling_executions() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks {
			remote_permission_result: Ok(PermissionDecision::AllowAlways),
			..EventCallbacks::new()
		});
		let runtime = host(&callbacks);
		let execution = open(&runtime, &callbacks, "settings.dot");
		let sibling = open(&runtime, &callbacks, "settings.dot");
		let unrelated = open(&runtime, &callbacks, "other.dot");
		let other_executable = open(&runtime, &callbacks, "app.settings.dot");
		let (release, reply) = futures::channel::oneshot::channel();
		*callbacks.remote_permission_reply.lock().expect("reply") = Some(reply);
		let pending = execution.authorize_remote_permission(RemotePermissionRequest {
			permission: RemotePermission::ChainSubmit,
		});
		futures::pin_mut!(pending);
		assert!(futures::poll!(&mut pending).is_pending());
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				request(),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();
		assert!(execution.is_closed());
		assert!(sibling.is_closed());
		assert!(!unrelated.is_closed());
		assert!(!other_executable.is_closed());
		assert!(
			runtime
				.permission_authorization_revision(ProductId::for_test("settings.paseo"))
				.is_err()
		);
		assert_eq!(
			runtime
				.permission_authorization_revision(ProductId::for_test("app.settings.dot"))
				.unwrap(),
			0
		);
		// Completes without dismissing/releasing the old native consent UI.
		assert!(pending.await.is_err());
		assert!(release.send(Ok(PermissionDecision::AllowAlways)).is_err());
		let fresh = open(&runtime, &callbacks, "settings.dot");
		assert!(!fresh.is_closed());
		assert!(
			!fresh
				.authorize_remote_permission(RemotePermissionRequest {
					permission: RemotePermission::ChainSubmit
				})
				.await
				.unwrap()
		);
		assert!(
			unrelated
				.authorize_remote_permission(RemotePermissionRequest {
					permission: RemotePermission::ChainSubmit
				})
				.await
				.unwrap()
		);
		assert_eq!(
			runtime
				.permission_authorizations(ProductId::for_test("settings.dot"))
				.await
				.unwrap()[0]
				.status,
			PermissionAuthorizationStatus::Denied
		);
	});
}

#[test]
fn native_permission_revocation_clears_sibling_one_use_grants() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks {
			remote_permission_result: Ok(PermissionDecision::AllowOnce),
			..EventCallbacks::new()
		});
		let runtime = host(&callbacks);
		let first = open(&runtime, &callbacks, "settings.dot");
		let second = open(&runtime, &callbacks, "settings.dot");
		let first_admin = first.admin();
		let second_admin = second.admin();
		for admin in [&first_admin, &second_admin] {
			admin
				.product_runtime()
				.request_remote_permission(
					&truapi::CallContext::default(),
					truapi::versioned::permissions::RemotePermissionRequest::V1(
						RemotePermissionRequest { permission: RemotePermission::ChainSubmit },
					),
				)
				.await
				.unwrap();
			assert_eq!(
				admin.permission_authorization_status(request()).await.unwrap(),
				PermissionAuthorizationStatus::Authorized
			);
		}
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				request(),
				PermissionAuthorizationStatus::NotDetermined,
			)
			.await
			.unwrap();
		for admin in [&first_admin, &second_admin] {
			assert_eq!(
				admin.permission_authorization_status(request()).await.unwrap(),
				PermissionAuthorizationStatus::NotDetermined
			);
		}
	});
}

#[test]
fn native_permission_legacy_commit_is_fenced_without_breaking_grant_bundles() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let runtime = host(&callbacks);
		let revision = runtime
			.permission_authorization_revision(ProductId::for_test("settings.dot"))
			.unwrap();
		assert!(
			runtime
				.set_permission_authorization_status_if_current(
					ProductId::for_test("settings.dot"),
					request(),
					PermissionAuthorizationStatus::Authorized,
					revision
				)
				.await
				.unwrap()
		);
		assert_eq!(
			runtime
				.permission_authorization_revision(ProductId::for_test("settings.dot"))
				.unwrap(),
			revision
		);
		assert!(
			runtime
				.set_permission_authorization_status_if_current(
					ProductId::for_test("settings.dot"),
					PermissionAuthorizationRequest::IdentityDisclosure,
					PermissionAuthorizationStatus::Authorized,
					revision
				)
				.await
				.unwrap()
		);
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				request(),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();
		assert!(
			!runtime
				.set_permission_authorization_status_if_current(
					ProductId::for_test("settings.dot"),
					request(),
					PermissionAuthorizationStatus::Authorized,
					revision
				)
				.await
				.unwrap()
		);
		let next = runtime
			.permission_authorization_revision(ProductId::for_test("settings.dot"))
			.unwrap();
		assert_eq!(next, revision + 1);
		assert!(
			runtime
				.set_permission_authorization_status_if_current(
					ProductId::for_test("settings.dot"),
					request(),
					PermissionAuthorizationStatus::NotDetermined,
					next
				)
				.await
				.unwrap()
		);
		assert_eq!(
			runtime
				.permission_authorization_revision(ProductId::for_test("settings.dot"))
				.unwrap(),
			next + 1
		);
	});
}

#[test]
fn native_permission_import_cannot_race_an_inflight_canonical_write() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let runtime = host(&callbacks);
		let (release, wait) = futures::channel::oneshot::channel();
		*callbacks.core_storage_write_release.lock() = Some(wait);
		let canonical = runtime.set_permission_authorization_status(
			ProductId::for_test("settings.dot"),
			request(),
			PermissionAuthorizationStatus::Denied,
		);
		let import = runtime.import_permission_authorizations(
			ProductId::for_test("settings.dot"),
			vec![entry(PermissionAuthorizationStatus::Authorized)],
		);
		futures::pin_mut!(canonical, import);
		assert!(futures::poll!(&mut canonical).is_pending());
		assert!(futures::poll!(&mut import).is_pending());
		release.send(()).unwrap();
		let (written, imported) = futures::join!(canonical, import);
		written.unwrap();
		assert_eq!(imported.unwrap()[0].status, PermissionAuthorizationStatus::Denied);
	});
}

#[test]
fn native_permission_revoke_waits_out_prior_persistence_before_acknowledging() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks {
			remote_permission_result: Ok(PermissionDecision::AllowAlways),
			..EventCallbacks::new()
		});
		let runtime = host(&callbacks);
		let execution = open(&runtime, &callbacks, "settings.dot");
		let (release, wait) = futures::channel::oneshot::channel();
		*callbacks.core_storage_write_release.lock() = Some(wait);
		let grant = execution.authorize_remote_permission(RemotePermissionRequest {
			permission: RemotePermission::ChainSubmit,
		});
		let revoke = runtime.set_permission_authorization_status(
			ProductId::for_test("settings.dot"),
			request(),
			PermissionAuthorizationStatus::Denied,
		);
		futures::pin_mut!(grant, revoke);
		assert!(futures::poll!(&mut grant).is_pending());
		assert!(futures::poll!(&mut revoke).is_pending());
		release.send(()).unwrap();
		let (_, revoked) = futures::join!(grant, revoke);
		revoked.unwrap();
		assert_eq!(
			runtime
				.permission_authorizations(ProductId::for_test("settings.dot"))
				.await
				.unwrap()[0]
				.status,
			PermissionAuthorizationStatus::Denied
		);
		assert!(execution.is_closed());
	});
}

#[test]
fn native_permission_failures_are_errors_not_empty_lists_or_successful_revokes() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let runtime = host(&callbacks);
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				request(),
				PermissionAuthorizationStatus::Authorized,
			)
			.await
			.unwrap();
		let execution = open(&runtime, &callbacks, "settings.dot");
		callbacks.core_storage_write_failure.store(true, Ordering::SeqCst);
		assert!(
			runtime
				.set_permission_authorization_status(
					ProductId::for_test("settings.dot"),
					request(),
					PermissionAuthorizationStatus::Denied
				)
				.await
				.is_err()
		);
		assert!(execution.is_closed());
		assert_eq!(
			runtime
				.permission_authorizations(ProductId::for_test("settings.dot"))
				.await
				.unwrap()[0]
				.status,
			PermissionAuthorizationStatus::Authorized
		);
		callbacks.core_storage_keys_failure.store(true, Ordering::SeqCst);
		assert!(
			runtime
				.permission_authorizations(ProductId::for_test("settings.dot"))
				.await
				.is_err()
		);
		assert!(runtime.permission_authorization_products().await.is_err());
	});
}

#[test]
fn native_permission_account_aliases_never_display_phantom_authority() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		callbacks.core_storage.lock().expect("storage").insert(
			CoreStorageKey::account_access_authorization(
				&ProductId::for_test("settings.dot"),
				&ProductId::for_test("other.dot"),
			)
			.encode(),
			vec![0],
		);
		let runtime = host(&callbacks);
		let records = runtime
			.permission_authorizations(ProductId::for_test("settings.dot"))
			.await
			.unwrap();
		assert!(records.is_empty());
		callbacks.core_storage.lock().expect("storage").insert(
			CoreStorageKey::product_account_access_authorization(
				&ProductId::for_test("settings.dot"),
				&ProductId::for_test("other.dot"),
			)
			.encode(),
			vec![1],
		);
		let records = runtime
			.permission_authorizations(ProductId::for_test("settings.dot"))
			.await
			.unwrap();
		assert_eq!(records.len(), 1);
		assert_eq!(records[0].status, PermissionAuthorizationStatus::Denied);
		assert_eq!(
			records[0].request,
			PermissionAuthorizationRequest::AccountAccess {
				target_product_id: ProductId::for_test("other.dot")
			}
		);
	});
}

#[test]
fn native_permission_account_revocation_preserves_existing_bare_grantee_scope() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let runtime = host(&callbacks);
		let root = open(&runtime, &callbacks, "settings.dot");
		let app = open(&runtime, &callbacks, "app.settings.dot");
		let unrelated = open(&runtime, &callbacks, "other.dot");
		let revision = runtime
			.permission_authorization_revision(ProductId::for_test("app.settings.dot"))
			.unwrap();
		let request = PermissionAuthorizationRequest::AccountAccess {
			target_product_id: ProductId::for_test("target.dot"),
		};
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				request.clone(),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();
		assert!(root.is_closed() && app.is_closed());
		assert!(!unrelated.is_closed());
		assert!(
			!runtime
				.set_permission_authorization_status_if_current(
					ProductId::for_test("app.settings.dot"),
					request.clone(),
					PermissionAuthorizationStatus::Authorized,
					revision
				)
				.await
				.unwrap()
		);
		let fresh = open(&runtime, &callbacks, "app.settings.dot");
		assert_eq!(
			fresh.admin().permission_authorization_status(request).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);
	});
}

#[test]
fn native_permission_bundle_import_and_edits_do_not_rewrite_singleton_authority() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let runtime = host(&callbacks);
		let domain_request = |domains: &[&str]| {
			PermissionAuthorizationRequest::Remote(RemotePermissionRequest {
				permission: RemotePermission::Remote {
					domains: domains.iter().map(|domain| (*domain).to_owned()).collect(),
				},
			})
		};
		let bundle = domain_request(&["a.example", "b.example"]);
		let singleton = domain_request(&["a.example"]);
		runtime
			.import_permission_authorizations(
				ProductId::for_test("settings.dot"),
				vec![PermissionAuthorizationEntry {
					request: bundle.clone(),
					status: PermissionAuthorizationStatus::Denied,
				}],
			)
			.await
			.unwrap();
		let execution = open(&runtime, &callbacks, "settings.dot");
		assert_eq!(
			execution.admin().permission_authorization_status(bundle.clone()).await.unwrap(),
			PermissionAuthorizationStatus::Denied
		);
		assert_eq!(
			execution
				.admin()
				.permission_authorization_status(singleton.clone())
				.await
				.unwrap(),
			PermissionAuthorizationStatus::NotDetermined
		);
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				singleton.clone(),
				PermissionAuthorizationStatus::Authorized,
			)
			.await
			.unwrap();
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("settings.dot"),
				bundle,
				PermissionAuthorizationStatus::NotDetermined,
			)
			.await
			.unwrap();
		let fresh = open(&runtime, &callbacks, "settings.dot");
		assert_eq!(
			fresh.admin().permission_authorization_status(singleton).await.unwrap(),
			PermissionAuthorizationStatus::Authorized
		);
		assert_eq!(
			runtime
				.permission_authorizations(ProductId::for_test("settings.dot"))
				.await
				.unwrap()
				.len(),
			2
		);
	});
}

#[test]
fn native_permission_explicit_bundle_denial_overrides_trusted_default_only_for_that_bundle() {
	block_on(async {
		let callbacks = Arc::new(EventCallbacks::new());
		let runtime = host(&callbacks);
		let bundle = RemotePermissionRequest {
			permission: RemotePermission::Remote {
				domains: vec!["a.example".into(), "b.example".into()],
			},
		};
		runtime
			.set_permission_authorization_status(
				ProductId::for_test("peopl.dot"),
				PermissionAuthorizationRequest::Remote(bundle.clone()),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();
		let execution = open(&runtime, &callbacks, "peopl.dot");
		assert!(!execution.authorize_remote_permission(bundle).await.unwrap());
		assert!(
			execution
				.authorize_remote_permission(RemotePermissionRequest {
					permission: RemotePermission::Remote { domains: vec!["a.example".into()] },
				})
				.await
				.unwrap()
		);
	});
}
