use truapi::platform::ProductStorageScope;

use super::*;
use crate::chain::ChainBackend;

/// Root public keys of the accounts the pairing storage tests connect.
const ALICE: truapi::Bytes32 = [0xa1; 32];
const BOB: truapi::Bytes32 = [0xb0; 32];

/// The pairing user directory of `account` under `network_dir`.
fn account_directory(network_dir: &Path, account: truapi::Bytes32) -> PathBuf {
	network_dir.join(format!("{}_pairing_host", hex::encode(account)))
}

/// The preset production builds from, so tests exercise the same config.
fn test_network() -> crate::network::Stack {
	crate::network::Network::default().bundled_stack(ChainBackend::Rpc)
}

/// Battery examples that preflight `getChainInfo` resolve the genesis they
/// ask for through this set, so an error here fails every one of them.
///
/// Serving the preset's three roles unblocks the preflight in every example
/// that asks for one: `People` for account-alias, account-proof, ring-VRF
/// registration and both create-transaction variants, and `AssetHub` for the
/// other seventeen.
///
/// `feature_supported` answers from the roles the stack serves, the same roles
/// the core's `get_chain_info` answers for, so the two cannot disagree. The
/// negatives are the malformed inputs, a well-formed hash the host serves no
/// role for, and the all-zero SSO sentinel, which the provider does route, to
/// the People fallback, yet is still not a served role.
#[test]
fn feature_supported_resolves_against_the_served_chain_set() {
	let platform = CliPlatform::new(&test_network(), None, ApprovalPolicy::AutoAccept, None);
	let stack = crate::network::Network::default().bundled_stack(ChainBackend::Rpc);

	let supported =
		|genesis: Vec<u8>| {
			futures::executor::block_on(platform.feature_supported(
				api::HostFeatureSupportedRequest::Chain { genesis_hash: genesis },
			))
			.expect("feature_supported is wired")
			.supported
		};

	// Every role the host serves answers supported. The reverse direction is the
	// `unserved` assertion below, since every served role is now a real chain.
	for (identifier, genesis_hash) in stack.served_roles() {
		assert!(
			supported(genesis_hash.to_vec()),
			"{identifier:?} is served but reported unsupported"
		);
	}

	// A well-formed hash the host does not serve is unsupported. Asset Hub used
	// to be this case; without a stand-in, "supported" could degrade to "is 32
	// bytes" and only the all-zero sentinel would notice.
	let unserved = [0xab; 32];
	assert!(
		!stack.served_roles().iter().any(|(_, genesis_hash)| *genesis_hash == unserved),
		"the stand-in must not be a served role"
	);
	assert!(!supported(unserved.to_vec()));

	// A malformed genesis is unsupported, never a panic or a truncated match.
	assert!(!supported(Vec::new()));
	assert!(!supported(stack.genesis().people[..31].to_vec()));
	assert!(!supported([stack.genesis().people.as_slice(), &[0u8]].concat()));
	assert!(!supported(vec![0u8; 32]));
}

use tempfile::tempdir;

#[test]
fn record_approval_appends_one_line_per_decision() {
	let dir = tempdir().expect("tempdir");
	let path = dir.path().join("approvals.log");
	record_approval(&path, true, "allocate resources");
	record_approval(&path, false, "sign VRF transcript");
	record_approval(&path, true, "sign VRF transcript");
	assert_eq!(
		std::fs::read_to_string(&path).expect("approvals transcript"),
		"approved allocate resources\ndenied sign VRF transcript\napproved sign VRF transcript\n",
	);
}

#[test]
fn record_navigation_appends_one_json_line_per_request() {
	let dir = tempdir().expect("tempdir");
	let path = dir.path().join("navigations.log");
	record_navigation(&path, "polkadot://dim2.dot/recover", 1).expect("first");
	record_navigation(&path, "https://example.com/a?b=\"c\"", 2).expect("second");
	let text = std::fs::read_to_string(&path).expect("navigation transcript");
	let lines: Vec<serde_json::Value> = text
		.lines()
		.map(|line| serde_json::from_str(line).expect("json line"))
		.collect();
	assert_eq!(
		lines,
		vec![
			serde_json::json!({ "url": "polkadot://dim2.dot/recover", "at": 1 }),
			serde_json::json!({ "url": "https://example.com/a?b=\"c\"", "at": 2 }),
		]
	);
}

#[test]
fn record_navigation_reports_an_unwritable_transcript() {
	let dir = tempdir().expect("tempdir");
	let path = dir.path().join("missing").join("navigations.log");
	let error = record_navigation(&path, "polkadot://dim2.dot", 1).unwrap_err();
	let StorageError::RecordNavigation { path: failed_path, source } = &error else {
		panic!("expected the navigation operation and path: {error:?}");
	};
	assert_eq!((failed_path, source.kind()), (&path, std::io::ErrorKind::NotFound));
	let reason = format!("could not record navigation in {}: {source}", path.display());
	let source_kind = std::error::Error::source(&error)
		.and_then(|source| source.downcast_ref::<std::io::Error>())
		.map(std::io::Error::kind);
	assert_eq!(
		(source_kind, api::GenericError::from(error)),
		(Some(std::io::ErrorKind::NotFound), api::GenericError { reason })
	);
}

#[tokio::test]
async fn navigate_to_records_the_url_it_was_handed() {
	let dir = tempdir().expect("tempdir");
	let path = dir.path().join("navigations.log");
	let mut platform = CliPlatform::new(&test_network(), None, ApprovalPolicy::Prompt, None);
	Arc::get_mut(&mut platform).expect("sole owner").navigations_log = Some(path.clone());
	platform
		.navigate_to("polkadot://dim2.dot/recover".to_string())
		.await
		.expect("navigate_to");
	let text = std::fs::read_to_string(&path).expect("navigation transcript");
	let line: serde_json::Value = serde_json::from_str(text.trim_end()).expect("one json line");
	assert_eq!(line["url"], "polkadot://dim2.dot/recover");
	assert!(line["at"].as_u64().expect("unix ms") > 1_700_000_000_000);
}

#[tokio::test]
async fn navigate_to_without_a_transcript_still_succeeds() {
	let platform = CliPlatform::new(&test_network(), None, ApprovalPolicy::Prompt, None);
	platform
		.navigate_to("polkadot://dim2.dot".to_string())
		.await
		.expect("navigate_to");
}

#[tokio::test]
async fn approval_policy_changes_apply_to_future_confirmations() {
	let platform = CliPlatform::new(&test_network(), None, ApprovalPolicy::Prompt, None);

	assert_eq!(platform.approval_policy(), ApprovalPolicy::Prompt);
	platform.set_approval_policy(ApprovalPolicy::AutoAccept);
	assert_eq!(platform.approval_policy(), ApprovalPolicy::AutoAccept);
	assert!(platform.decide("test action", "test detail".to_string()).await);

	platform.set_approval_policy(ApprovalPolicy::Prompt);
	assert_eq!(platform.approval_policy(), ApprovalPolicy::Prompt);
}

fn honour_vote_review() -> UserConfirmationReview {
	UserConfirmationReview::Honour(HonourReview {
		calling_product_id: ProductId::for_test("browse.dot"),
		subject: api::HonourSubject::DotNs(ProductId::for_test("chess.dot")),
		action: api::HonourAction::Vote(api::HonourDirection::Up),
		sheet: HonourSheet::Confirm { removal: None },
	})
}

/// A platform under `--auto-accept` whose terminal UI is closed, so a prompt
/// is declined at once.
fn auto_accept_platform_with_closed_ui() -> Arc<CliPlatform> {
	let (ui, handle) = crate::terminal_ui::TerminalUi::new(
		"test",
		ChainBackend::Rpc,
		ProductId::for_test("browse.dot"),
		"session",
		Vec::new(),
		String::new(),
	);
	drop(ui);
	CliPlatform::new(&test_network(), None, ApprovalPolicy::AutoAccept, Some(handle))
}

/// A vote, a clear and a notice are the user's own decision, so
/// `--auto-accept` leaves an Honour sheet to a prompt, here declined by the
/// closed terminal, while it still approves every other confirmation.
#[tokio::test]
async fn honour_sheet_prompt_under_auto_accept() {
	let platform = auto_accept_platform_with_closed_ui();
	let disclosure =
		UserConfirmationReview::IdentityDisclosure(truapi::platform::IdentityDisclosureReview {
			product_id: ProductId::for_test("browse.dot"),
		});

	assert_eq!(
		(
			platform.confirm_user_action(honour_vote_review()).await,
			platform.confirm_user_action(disclosure).await,
		),
		(Ok(false), Ok(true))
	);
}

/// An end-to-end suite answers an Honour sheet through the scripted
/// decisions, which apply before the prompt.
#[cfg(feature = "test-host")]
#[tokio::test]
async fn scripted_honour_approval() {
	let mut platform = auto_accept_platform_with_closed_ui();
	Arc::get_mut(&mut platform).expect("the platform is shared").action_decisions =
		parse_action_decisions("cast Honour vote", "");

	assert_eq!(platform.confirm_user_action(honour_vote_review()).await, Ok(true));
}

#[cfg(feature = "test-host")]
#[test]
fn action_decisions_by_label() {
	let decisions =
		parse_action_decisions("cast Honour vote, clear Honour vote,", "clear Honour vote");

	assert_eq!(
		decisions,
		HashMap::from([
			("cast Honour vote".to_string(), PermissionDecision::AllowOnce),
			("clear Honour vote".to_string(), PermissionDecision::Deny),
		])
	);
}

/// A pairing user's directory is named by its account, so a username that
/// changes, as after a stack wipe, keeps the user's storage, and another
/// account that gets the username starts from its own. The CLI switches on
/// the `Connected` state the core reports.
#[tokio::test]
async fn pairing_storage_follows_the_account_and_not_the_username() {
	use truapi::platform::AuthPresenter;

	let dir = tempdir().expect("tempdir");
	let network_dir = dir.path().join("paseo");
	let platform = CliPlatform::new(
		&test_network(),
		Some(CliStoragePaths::pairing(network_dir.clone())),
		ApprovalPolicy::AutoAccept,
		None,
	);
	let connect = |account: truapi::Bytes32, username: &str| {
		AuthState::Connected(Box::new(SessionUiInfo {
			public_key: account,
			lite_username: Some(username.to_string()),
			..SessionUiInfo::default()
		}))
	};
	let key = ProductStorageKey::new(
		ProductId::for_test("demo-product.dot"),
		ProductStorageScope::Anonymous,
		"secret",
	);
	platform.auth_state_changed(connect(ALICE, "alice"));
	platform
		.write(key.encode(), b"alice-only".to_vec())
		.await
		.expect("alice product write");

	platform.auth_state_changed(connect(ALICE, "alice2"));
	let renamed = platform.read(key.encode()).await.expect("read");
	platform.auth_state_changed(connect(BOB, "alice"));
	let other_account = platform.read(key.encode()).await.expect("read");

	assert_eq!(
		(renamed, other_account, platform.state_dir()),
		(Some(b"alice-only".to_vec()), None, Some(account_directory(&network_dir, BOB)))
	);
}

#[tokio::test]
async fn unreadable_account_storage_blocks_access_without_losing_secrets() {
	let directory = tempdir().expect("create storage directory");
	let path = directory.path().join("core-storage.json");
	for damaged in [
		r#"{"values":{"00":"cafebabe","01":"deadbeef","ff":"zzzz"}}"#,
		r#"{"values":{"00":"cafebabe","oops":"deadbeef"}}"#,
		r#"{"values":{"00":"cafebabe""#,
	] {
		fs::write(&path, damaged).expect("seed unreadable account storage");
		let platform = session_platform(directory.path());
		platform
			.read_secret(SecretKey::AuthSession)
			.await
			.expect_err("an unreadable session must not look absent");
		platform
			.write_secret(SecretKey::AuthSession, vec![1])
			.await
			.expect_err("a replacement session would discard the other secrets");
		platform
			.clear_secret(SecretKey::PairingDeviceIdentity)
			.await
			.expect_err("deleting one key must preserve all others");
		platform
			.write_setting(SettingsKey::SessionTimes, vec![2])
			.await
			.expect_err("settings share the file with the unreadable session");
		assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
	}
}

#[tokio::test]
async fn a_settings_save_cannot_commit_failed_secret_changes() {
	let directory = tempdir().expect("create storage directory");
	let path = directory.path().join("core-storage.json");
	let backup = directory.path().join("saved");
	let platform = session_platform(directory.path());
	platform.write_secret(SecretKey::AuthSession, vec![1]).await.unwrap();
	platform.write_secret(SecretKey::PairingDeviceIdentity, vec![2]).await.unwrap();

	fs::rename(&path, &backup).unwrap();
	fs::create_dir(&path).unwrap();
	platform
		.write_secret(SecretKey::AuthSession, vec![3])
		.await
		.expect_err("the directory blocks the session write");
	platform
		.clear_secret(SecretKey::PairingDeviceIdentity)
		.await
		.expect_err("the directory blocks the deletion");
	fs::remove_dir(&path).unwrap();
	fs::rename(&backup, &path).unwrap();

	platform.write_setting(SettingsKey::SessionTimes, vec![4]).await.unwrap();
	for host in [platform, session_platform(directory.path())] {
		assert_eq!(
			(
				host.read_secret(SecretKey::AuthSession).await.unwrap(),
				host.read_secret(SecretKey::PairingDeviceIdentity).await.unwrap(),
				host.read_setting(SettingsKey::SessionTimes).await.unwrap(),
			),
			(Some(vec![1]), Some(vec![2]), Some(vec![4]))
		);
	}
}

#[tokio::test]
async fn an_unreadable_target_account_never_exposes_the_previous_accounts_secrets() {
	let directory = tempdir().expect("create storage directory");
	let open = || {
		CliPlatform::new(
			&test_network(),
			Some(CliStoragePaths::pairing(directory.path().to_owned())),
			ApprovalPolicy::AutoAccept,
			None,
		)
	};
	let platform = open();
	platform.switch_pairing_user_storage(ALICE).unwrap();
	platform.write_secret(SecretKey::AuthSession, vec![1]).await.unwrap();
	platform.write_secret(SecretKey::AutoSigningKeys, vec![2]).await.unwrap();
	let bob = account_directory(directory.path(), BOB);
	fs::create_dir(&bob).unwrap();
	let path = bob.join("core-storage.json");
	let damaged = r#"{"values":{"00":"zz"}}"#;
	fs::write(&path, damaged).unwrap();

	platform
		.switch_pairing_user_storage(BOB)
		.expect_err("the target profile is unreadable");
	platform
		.read_secret(SecretKey::AutoSigningKeys)
		.await
		.expect_err("an unreadable profile must not serve Alice's signing keys");
	assert_eq!(
		(
			platform.state_dir(),
			fs::read_to_string(path).unwrap(),
			open().read_secret(SecretKey::AuthSession).await.unwrap(),
		),
		(Some(bob), damaged.to_owned(), Some(vec![1]))
	);
}

fn session_platform(root: &Path) -> Arc<CliPlatform> {
	CliPlatform::new(
		&test_network(),
		Some(test_storage_paths(root, "session")),
		ApprovalPolicy::AutoAccept,
		None,
	)
}

fn test_storage_paths(root: &Path, session: &str) -> CliStoragePaths {
	CliStoragePaths::new(root.to_path_buf(), root.join("storage").join(session))
}

#[test]
fn connected_user_id_prefers_the_full_username() {
	let info = SessionUiInfo {
		lite_username: Some("alice.dot".to_string()),
		full_username: Some("Alice".to_string()),
		..SessionUiInfo::default()
	};
	assert_eq!(connected_user_id(&info), Some("Alice"));

	let info =
		SessionUiInfo { lite_username: Some("alice.dot".to_string()), ..SessionUiInfo::default() };
	assert_eq!(connected_user_id(&info), Some("alice.dot"));
	assert_eq!(connected_user_id(&SessionUiInfo::default()), None);
}

#[test]
fn pairing_storage_switches_with_the_connected_account() {
	let temporary = tempdir().expect("create pairing storage root");
	let network_dir = temporary.path().join("testnet");
	let platform = CliPlatform::new(
		&test_network(),
		Some(CliStoragePaths::pairing(network_dir.clone())),
		ApprovalPolicy::AutoAccept,
		None,
	);
	let product_key = ProductStorageKey::new(
		ProductId::for_test("product.dot"),
		ProductStorageScope::Anonymous,
		"theme",
	);

	platform.switch_pairing_user_storage(ALICE).expect("select alice");
	futures::executor::block_on(platform.write(product_key.encode(), b"dark".to_vec()))
		.expect("write alice product value");

	platform.switch_pairing_user_storage(BOB).expect("select bob");
	assert_eq!(
		futures::executor::block_on(platform.read(product_key.encode()))
			.expect("read bob product value"),
		None
	);

	platform.switch_pairing_user_storage(ALICE).expect("restore alice");
	assert_eq!(
		futures::executor::block_on(platform.read(product_key.encode()))
			.expect("read alice product value"),
		Some(b"dark".to_vec())
	);
	assert_eq!(
		platform.state_dir().as_deref(),
		Some(account_directory(&network_dir, ALICE).as_path())
	);
	assert_eq!(
		read_current_pairing_user(&network_dir.join("pairing-host")),
		Some(hex::encode(ALICE))
	);
}

/// A switch moves only the session to the account that connected. The rest of
/// what the account it leaves stored, here its auto-signing keys, stays in its
/// directory, and the session no longer does.
#[test]
fn a_switch_moves_the_session_and_leaves_the_rest() {
	let temporary = tempdir().expect("create pairing storage root");
	let network_dir = temporary.path().join("testnet");
	let platform = CliPlatform::new(
		&test_network(),
		Some(CliStoragePaths::pairing(network_dir.clone())),
		ApprovalPolicy::AutoAccept,
		None,
	);
	platform.switch_pairing_user_storage(ALICE).expect("select alice");
	futures::executor::block_on(async {
		platform.write_secret(SecretKey::AuthSession, vec![1]).await?;
		platform.write_setting(SettingsKey::SessionTimes, vec![3]).await?;
		platform.write_secret(SecretKey::PairingDeviceIdentity, vec![4]).await?;
		platform
			.write_setting(SettingsKey::LastProcessedPairingStatement, vec![5])
			.await?;
		platform.write_secret(SecretKey::AutoSigningKeys, vec![2]).await
	})
	.expect("store the session and the auto-signing keys");

	platform.switch_pairing_user_storage(BOB).expect("select bob");

	let stored = |account| {
		load_hex_key_map(&account_directory(&network_dir, account).join("core-storage.json"))
			.unwrap()
	};
	assert_eq!(
		(stored(ALICE), stored(BOB)),
		(
			HashMap::from([(vec![6], vec![2])]),
			HashMap::from([
				(vec![0], vec![1]),
				(vec![18], vec![3]),
				(vec![1], vec![4]),
				(vec![4], vec![5])
			]),
		)
	);
}

/// A switch writes the account it moves to before it takes the session out of
/// the directory it leaves, so one that fails between the two leaves the user
/// signed in after a restart, not signed in nowhere. The account that
/// connected is mounted all the same, so it is not served the storage of the
/// account before it.
#[cfg(unix)]
#[test]
fn a_switch_that_cannot_write_the_new_account_keeps_the_session() {
	use std::os::unix::fs::PermissionsExt;

	let temporary = tempdir().expect("create pairing storage root");
	let network_dir = temporary.path().join("testnet");
	let open = || {
		CliPlatform::new(
			&test_network(),
			Some(CliStoragePaths::pairing(network_dir.clone())),
			ApprovalPolicy::AutoAccept,
			None,
		)
	};
	let platform = open();
	platform.switch_pairing_user_storage(ALICE).expect("select alice");
	futures::executor::block_on(platform.write_secret(SecretKey::AuthSession, vec![1]))
		.expect("store the session");
	let bob = account_directory(&network_dir, BOB);
	fs::create_dir_all(&bob).expect("create bob's directory");
	fs::set_permissions(&bob, fs::Permissions::from_mode(0o500)).expect("make it read-only");

	let switched = platform.switch_pairing_user_storage(BOB);
	fs::set_permissions(&bob, fs::Permissions::from_mode(0o700)).expect("make it writable");

	let restarted = open();
	assert_eq!(
		(
			switched.is_err(),
			platform.state_dir(),
			futures::executor::block_on(restarted.read_secret(SecretKey::AuthSession))
				.expect("read the session after a restart"),
		),
		(true, Some(bob), Some(vec![1]))
	);
}

#[tokio::test]
async fn nft_secrets_stay_in_the_signing_profile_apart_from_the_device_identity() {
	let directory = tempdir().expect("create storage directory");
	let path = directory.path().join("cleartext-storage.json");
	let item = SecretKey::NftItemSecret { public_key: [1; 32] };
	let receive = SecretKey::NftReceiveKey { public_key: [2; 32] };
	let item_key = hex::encode([b"nft/item-secret/".as_slice(), &[1; 32]].concat());
	let receive_key = hex::encode([b"nft/receive-key/".as_slice(), &[2; 32]].concat());
	fs::write(&path, format!(r#"{{"{item_key}":"ab"}}"#)).expect("seed imported secret");

	let platform = session_platform(directory.path());
	assert_eq!(platform.read_secret(item.clone()).await.unwrap(), Some(vec![0xab]));
	platform.write_secret(receive, vec![0xcd]).await.unwrap();
	session_platform(directory.path()).clear_secret(item).await.unwrap();

	assert_eq!(
		serde_json::from_slice::<HashMap<String, String>>(&fs::read(path).unwrap()).unwrap(),
		HashMap::from([(receive_key, "cd".to_owned())])
	);
	assert!(
		!directory.path().join("device-storage.json").exists(),
		"NFT secrets must stay out of device storage"
	);
}

#[tokio::test]
async fn an_unreadable_device_key_must_not_generate_a_new_identity() {
	let directory = tempdir().expect("create storage directory");
	let path = directory.path().join("device-storage.json");
	let unreadable = r#"{"values":{"09":"zzzz"}}"#;
	fs::write(&path, unreadable).expect("seed unreadable device storage");
	let platform = session_platform(directory.path());

	platform
		.read_secret(SecretKey::DeviceEncryptionKey)
		.await
		.expect_err("an absent key would cause the core to replace the identity");
	assert_eq!(fs::read_to_string(path).expect("read device storage"), unreadable);
}

#[test]
fn device_encryption_key_outlives_pairing_user_switches() {
	let temporary = tempdir().expect("create pairing storage root");
	let network_dir = temporary.path().join("testnet");
	let platform = CliPlatform::new(
		&test_network(),
		Some(CliStoragePaths::pairing(network_dir.clone())),
		ApprovalPolicy::AutoAccept,
		None,
	);

	platform.switch_pairing_user_storage(ALICE).expect("select alice");
	futures::executor::block_on(platform.write_secret(SecretKey::DeviceEncryptionKey, vec![7; 32]))
		.expect("write device key");
	assert_eq!(
		load_hex_key_map(&network_dir.join("pairing-host/device-storage.json")).unwrap(),
		HashMap::from([(vec![9], vec![7; 32])]),
		"existing installations must find their device key at the same path and slot"
	);

	// Peers address this install by the matching public key, so switching
	// users must not strand them on a regenerated one.
	platform.switch_pairing_user_storage(BOB).expect("select bob");
	assert_eq!(
		futures::executor::block_on(platform.read_secret(SecretKey::DeviceEncryptionKey))
			.expect("read device key as bob"),
		Some(vec![7; 32])
	);

	// A user-scoped slot stays isolated, so the routing is not simply
	// making every slot global.
	futures::executor::block_on(platform.write_secret(SecretKey::AutoSigningKeys, vec![1, 2, 3]))
		.expect("write bob auto-signing keys");
	platform.switch_pairing_user_storage(ALICE).expect("restore alice");
	assert_eq!(
		futures::executor::block_on(platform.read_secret(SecretKey::AutoSigningKeys))
			.expect("read alice auto-signing keys"),
		None
	);

	// It also survives a fresh process reading the same directories.
	let restarted = CliPlatform::new(
		&test_network(),
		Some(CliStoragePaths::pairing(network_dir)),
		ApprovalPolicy::AutoAccept,
		None,
	);
	assert_eq!(
		futures::executor::block_on(restarted.read_secret(SecretKey::DeviceEncryptionKey))
			.expect("read device key after restart"),
		Some(vec![7; 32])
	);
}

/// A pairing login writes product KV before its account connects, so the
/// bootstrap directory's products must follow the first account that does
/// instead of being stranded outside every account's directory.
#[test]
fn product_storage_written_before_the_account_connects_carries_into_its_directory() {
	let temporary = tempdir().expect("create pairing storage root");
	let network_dir = temporary.path().join("testnet");
	let product_key = ProductStorageKey::new(
		ProductId::for_test("product.dot"),
		ProductStorageScope::Anonymous,
		"theme",
	);
	save_product_storage(
		&network_dir.join("pairing-host/storage"),
		&ProductId::for_test("product.dot"),
		&HashMap::from([(product_key.encode(), b"dark".to_vec())]),
	)
	.expect("write bootstrap pairing product storage");
	let platform = CliPlatform::new(
		&test_network(),
		Some(CliStoragePaths::pairing(network_dir.clone())),
		ApprovalPolicy::AutoAccept,
		None,
	);

	platform
		.switch_pairing_user_storage(ALICE)
		.expect("resolve the bootstrap storage owner");

	assert_eq!(
		futures::executor::block_on(platform.read(product_key.encode()))
			.expect("read carried product value"),
		Some(b"dark".to_vec())
	);
	// Persisted, not merely carried in memory: a restart must find it too.
	assert_eq!(
		load_product_storage(&account_directory(&network_dir, ALICE).join("storage")),
		HashMap::from([(
			ProductId::for_test("product.dot"),
			HashMap::from([(product_key.encode(), b"dark".to_vec())]),
		)])
	);
}

/// Both products by name, because a signature made with an account the
/// caller does not own is the thing the user has to be able to see.
#[test]
fn statement_proof_approval_names_both_products_without_dumping_payload() {
	let review = UserConfirmationReview::StatementStoreProductSign(
		truapi::platform::StatementStoreProductSignReview {
			calling_product_id: Some(ProductId::for_test("dim2next.paseo")),
			account: api::ProductAccountId {
				dot_ns_identifier: ProductId::for_test("dim2.paseo"),
				derivation_index: api::DerivationIndex::Index(0),
			},
			payload: vec![0x42; 128],
		},
	);

	let (action, detail) = approval_summary(&review);

	assert_eq!(action, "sign statement proof");
	assert_eq!(
		detail,
		"Product dim2next.paseo requested a Statement Store proof signature for the \
         dim2.paseo account over a 128-byte payload."
	);
	assert!(!detail.contains("[66"));
}

#[test]
fn vrf_approval_names_both_products_without_dumping_transcript_values() {
	let review = UserConfirmationReview::SignVrf(truapi::platform::SignVrfReview {
		calling_product_id: ProductId::for_test("caller.dot"),
		request: truapi::v01::HostAccountSignVrfRequest {
			account: truapi::v01::ProductAccountId {
				dot_ns_identifier: ProductId::for_test("target.dot"),
				derivation_index: truapi::v01::DerivationIndex::Raw([7; 32]),
			},
			transcript_label: b"lottery".to_vec(),
			items: vec![truapi::v01::VrfTranscriptItem {
				label: b"round".to_vec(),
				value: vec![0x42; 128],
			}],
		},
	});

	let (action, detail) = approval_summary(&review);

	assert_eq!(action, "sign VRF transcript");
	assert_eq!(
		detail,
		"Product caller.dot requested a VRF signature for the target.dot account over 1 transcript items."
	);
	assert!(!detail.contains("[66"));
}

/// The CLI approves what the core rendered, so it prints the call and the
/// account that signs it.
#[test]
fn content_approval_shows_the_call_the_account_and_the_details() {
	let review = UserConfirmationReview::Content(truapi::platform::ContentReview {
		requester: truapi::platform::ConfirmationRequester {
			product_id: ProductId::for_test("caller.dot"),
			brand: None,
		},
		origin: truapi::platform::ConfirmationOrigin::ProductAccount(api::ProductAccountId {
			dot_ns_identifier: ProductId::for_test("target.dot"),
			derivation_index: api::DerivationIndex::Index(0),
		}),
		title: truapi::platform::ConfirmationTitle::Call {
			pallet_name: "System".to_string(),
			call_name: "remark".to_string(),
		},
		blocks: vec![truapi::platform::ConfirmationBlock::Text("{}".to_string())],
	});

	let (action, detail) = approval_summary(&review);

	assert_eq!(action, "confirm call");
	assert_eq!(
		detail,
		"Product caller.dot requested System.remark from the target.dot account.\n\n{}"
	);
}

#[test]
fn cli_notifications_return_stable_ids_and_cancel_idempotently() {
	let platform = CliPlatform::new(&test_network(), None, ApprovalPolicy::AutoAccept, None);
	let first =
		futures::executor::block_on(platform.push_notification(api::HostPushNotificationRequest {
			title: None,
			text: "Hello".to_string(),
			deeplink: None,
			scheduled_at: None,
		}))
		.expect("immediate notification");
	let second =
		futures::executor::block_on(platform.push_notification(api::HostPushNotificationRequest {
			title: None,
			text: "Again".to_string(),
			deeplink: Some("polkadot://example".to_string()),
			scheduled_at: None,
		}))
		.expect("second notification");

	assert_eq!(first.id, 1);
	assert_eq!(second.id, 2);
	futures::executor::block_on(platform.cancel_notification(first.id))
		.expect("already-fired cancellation is idempotent");
	futures::executor::block_on(platform.cancel_notification(999))
		.expect("unknown cancellation is idempotent");
}

#[test]
fn product_storage_uses_safe_per_product_files() {
	let temporary = tempdir().expect("create product storage root");
	let first = ProductStorageKey::new(
		ProductId::for_test("first.dot"),
		ProductStorageScope::Anonymous,
		"theme",
	);
	let localhost = ProductStorageKey::new(
		ProductId::for_test("localhost:3000"),
		ProductStorageScope::Anonymous,
		"theme",
	);
	let platform = CliPlatform::new(
		&test_network(),
		Some(test_storage_paths(temporary.path(), "test")),
		ApprovalPolicy::AutoAccept,
		None,
	);

	futures::executor::block_on(async {
		platform
			.write(first.encode(), b"dark".to_vec())
			.await
			.expect("write first product");
		platform
			.write(localhost.encode(), b"light".to_vec())
			.await
			.expect("write localhost product");
	});

	let directory = temporary.path().join("storage").join("test");
	let files = fs::read_dir(&directory)
		.expect("list product storage")
		.map(|entry| entry.expect("product storage entry").path())
		.collect::<Vec<_>>();
	assert_eq!(files.len(), 2);
	assert!(files.iter().all(|path| {
		path.parent() == Some(directory.as_path()) &&
			path.extension().and_then(|extension| extension.to_str()) == Some("json") &&
			!path
				.file_name()
				.and_then(|name| name.to_str())
				.is_some_and(|name| name.contains(':'))
	}));

	drop(platform);
	let restored = CliPlatform::new(
		&test_network(),
		Some(test_storage_paths(temporary.path(), "test")),
		ApprovalPolicy::AutoAccept,
		None,
	);
	let (first_value, localhost_value) = futures::executor::block_on(async {
		(
			restored.read(first.encode()).await.expect("read first"),
			restored.read(localhost.encode()).await.expect("read localhost"),
		)
	});
	assert_eq!(first_value, Some(b"dark".to_vec()));
	assert_eq!(localhost_value, Some(b"light".to_vec()));
}

// Clearing removes the product's file rather than leaving an empty one, and
// writes none for a product that never stored anything.
#[test]
fn a_cleared_product_stays_cleared_after_a_restart() {
	let temporary = tempdir().expect("create product storage root");
	let cleared_product = ProductId::for_test("cleared.dot");
	let cleared =
		ProductStorageKey::new(cleared_product.clone(), ProductStorageScope::Anonymous, "theme");
	let kept = ProductStorageKey::new(
		ProductId::for_test("kept.dot"),
		ProductStorageScope::Anonymous,
		"theme",
	);
	let open = || {
		CliPlatform::new(
			&test_network(),
			Some(test_storage_paths(temporary.path(), "test")),
			ApprovalPolicy::AutoAccept,
			None,
		)
	};
	let platform = open();
	futures::executor::block_on(async {
		platform.write(cleared.encode(), b"dark".to_vec()).await.expect("write cleared");
		platform.write(kept.encode(), b"light".to_vec()).await.expect("write kept");
		platform.clear_product(cleared_product.clone()).await.expect("clear product");
		platform
			.clear_product(cleared_product.clone())
			.await
			.expect("clearing again is Ok");
		platform
			.clear_product(ProductId::for_test("never.dot"))
			.await
			.expect("clearing a product that never stored is Ok");
	});

	let directory = temporary.path().join("storage").join("test");
	assert_eq!(fs::read_dir(&directory).expect("list product storage").count(), 1);
	drop(platform);
	let restored = open();
	let values = futures::executor::block_on(async {
		(
			restored.read(cleared.encode()).await.expect("read cleared"),
			restored.read(kept.encode()).await.expect("read kept"),
		)
	});
	assert_eq!(values, (None, Some(b"light".to_vec())));
}

/// A version 1 file holds each value under the product's own key. The value is read back under the
/// key the core handed the host for it then, so the core finds it and moves it into the
/// first wallet's scope.
#[test]
fn a_version_1_value_is_listed_under_its_unscoped_key() {
	let temporary = tempdir().expect("create product storage root");
	let product_id = ProductId::for_test("old.dot");
	let directory = temporary.path().join("storage").join("test");
	fs::create_dir_all(&directory).expect("create product storage directory");
	let document = format!(
		r#"{{"version":1,"productId":"old.dot","values":{{"theme":"{}"}}}}"#,
		hex::encode(b"dark")
	);
	fs::write(product_storage_path(&directory, &product_id), document).expect("write old file");
	let platform = CliPlatform::new(
		&test_network(),
		Some(test_storage_paths(temporary.path(), "test")),
		ApprovalPolicy::AutoAccept,
		None,
	);

	let unscoped = format!("{}theme", ProductStorageKey::unscoped_owner_prefix(&product_id));
	let (listed, value) = futures::executor::block_on(async {
		let prefix = ProductStorageKey::unscoped_owner_prefix(&product_id);
		(
			platform.keys(prefix).await.expect("list keys"),
			platform.read(unscoped.clone()).await.expect("read old key"),
		)
	});

	assert_eq!((listed, value), (vec![unscoped], Some(b"dark".to_vec())));
}

#[test]
fn product_storage_is_isolated_by_session_then_product() {
	let temporary = tempdir().expect("create session storage root");
	let same_product = ProductId::for_test("same.dot");
	let key = ProductStorageKey::new(same_product.clone(), ProductStorageScope::Anonymous, "value");
	let first = CliPlatform::new(
		&test_network(),
		Some(test_storage_paths(temporary.path(), "first")),
		ApprovalPolicy::AutoAccept,
		None,
	);
	let second = CliPlatform::new(
		&test_network(),
		Some(test_storage_paths(temporary.path(), "second")),
		ApprovalPolicy::AutoAccept,
		None,
	);

	futures::executor::block_on(async {
		first.write(key.encode(), b"one".to_vec()).await.expect("write first session");
		second.write(key.encode(), b"two".to_vec()).await.expect("write second session");
	});

	let first_path =
		product_storage_path(&temporary.path().join("storage").join("first"), &same_product);
	let second_path =
		product_storage_path(&temporary.path().join("storage").join("second"), &same_product);
	assert!(first_path.is_file());
	assert!(second_path.is_file());
	assert_ne!(
		fs::read_to_string(first_path).expect("read first session file"),
		fs::read_to_string(second_path).expect("read second session file")
	);
}

/// Core storage holds the auth session and the allowance and auto-signing
/// keys, device storage the key peers encrypt to, and product storage what
/// products chose to keep. Another user on the machine must not read any of
/// it, so the directories the host creates are owner-only and so is every
/// file, also once a user switch writes a new namespace.
#[cfg(unix)]
#[test]
fn storage_the_host_creates_is_readable_by_its_owner_only() {
	use crate::file_access::mode;

	let temporary = tempdir().expect("create pairing storage root");
	let network_dir = temporary.path().join("testnet");
	let platform = CliPlatform::new(
		&test_network(),
		Some(CliStoragePaths::pairing(network_dir.clone())),
		ApprovalPolicy::AutoAccept,
		None,
	);
	let product_id = ProductId::for_test("product.dot");
	let product_key =
		ProductStorageKey::new(product_id.clone(), ProductStorageScope::Anonymous, "theme");

	futures::executor::block_on(async {
		platform
			.write_secret(SecretKey::AuthSession, vec![1])
			.await
			.expect("write core storage");
		platform
			.write_secret(SecretKey::DeviceEncryptionKey, vec![7; 32])
			.await
			.expect("write device storage");
		platform
			.write(product_key.encode(), b"dark".to_vec())
			.await
			.expect("write product");
	});
	platform.switch_pairing_user_storage(ALICE).expect("select alice");

	let bootstrap = network_dir.join("pairing-host");
	let alice = account_directory(&network_dir, ALICE);
	let directories = [&network_dir, &bootstrap, &alice, &alice.join("storage")];
	let files = [
		bootstrap.join("device-storage.json"),
		bootstrap.join("current-user"),
		alice.join("core-storage.json"),
		product_storage_path(&alice.join("storage"), &product_id),
	];
	let expected = directories
		.iter()
		.map(|directory| (directory.to_path_buf(), 0o700))
		.chain(files.iter().map(|file| (file.clone(), 0o600)))
		.collect::<Vec<_>>();
	let actual = expected.iter().map(|(path, _)| (path.clone(), mode(path))).collect::<Vec<_>>();
	assert_eq!(actual, expected);
}
