mod profile_tests;

use super::*;
use crate::frame_server::ProductRuntimeFactory;
use truapi::{DebugEvent, FrameSink, ProductContext, ProductRuntime};

/// A script turns `HOST_CLI_ALLOW_RESERVED_VALUES` off with `0` or `false`, so
/// a spelling of "no" must not turn the flag on.
#[test]
fn an_environment_flag_is_unset_by_a_blank_value_or_a_spelling_of_no() {
	let set = ["1", "true", "yes"];
	let unset = ["", "  ", "0", "false", "No", "OFF", "n", "f"];

	assert_eq!((set.map(sets_flag), unset.map(sets_flag)), ([true; 3], [false; 8]));
}

const SESSION_MNEMONIC: &str =
	"abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

fn root_public_key(entropy: &RootEntropy) -> [u8; 32] {
	entropy.derive_root_keypair().unwrap().public.to_bytes()
}

async fn unfinished_session(base_path: &Path, name: &str) -> Result<SigningHostSession> {
	let network = Network::default().bundled_stack(ChainBackend::Rpc);
	let catalog = SessionCatalog::new(base_path.to_path_buf(), network.state_directory())?;
	catalog.set_current(name)?;
	start_signing_host(&SigningHostArgs::default(), catalog, name.to_string(), network, None).await
}

fn finish_session_account(session: &SigningHostSession) -> Result<Vec<u8>> {
	let profile = session.profile.as_ref().unwrap();
	let accounts = serde_json::to_vec(&serde_json::json!({
		"version": 1,
		"accounts": [{
			"name": "auto-1",
			"network": session.network.state_directory(),
			"mnemonic": SESSION_MNEMONIC,
			"lite_username": "pending.01",
			"public_key_hex": "0x00",
			"address": "test",
			"created_at_unix": 1,
			"attested": true
		}]
	}))?;
	std::fs::write(profile.account_base_path.join("accounts.json"), &accounts)?;
	Ok(accounts)
}

#[tokio::test]
async fn session_selection_retries_the_active_unfinished_profile() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let mut session = unfinished_session(temporary.path(), "pending").await?;
	session.network = session.network.with_dub("http://127.0.0.1:1/");
	let runtime = session.runtime.clone();

	let error = switch_session(&mut session, "pending".to_string())
		.await
		.expect_err("an unfinished active session must attempt provisioning");

	assert_eq!(
		(
			error.to_string(),
			Arc::ptr_eq(&runtime, &session.runtime),
			session.catalog.current_session()?,
			session.runtime.has_active_session(),
		),
		(
			"check lite username \"pending\" availability".to_string(),
			true,
			CurrentSession::Pointed("pending".to_string()),
			false,
		)
	);
	Ok(())
}

/// A clear may name the running session by the name it was created under
/// before its promotion. Whether the clear includes the running session is
/// decided from the name it resolves to, so the host warns and stops before
/// that session's data goes, and its messages name the session it clears.
#[tokio::test]
async fn a_clear_by_the_name_the_running_session_was_created_under_includes_it() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let network = Network::default().bundled_stack(ChainBackend::Rpc);
	let catalog = SessionCatalog::new(temporary.path().to_path_buf(), network.state_directory())?;
	let provisional = catalog.ensure_profile("worker-0")?;
	let promoted = catalog.promote_to_user(&provisional, "alice.01")?;
	std::fs::write(promoted.path.join("accounts.json"), r#"{"version":1,"accounts":[]}"#)?;
	let session = unfinished_session(temporary.path(), "alice.01").await?;

	assert_eq!(
		validate_session_clear(&session, &SessionClearTarget::Named("worker-0".to_string()))?,
		(SessionClearTarget::Named("alice.01".to_string()), true)
	);
	Ok(())
}

/// An `--account` name from the store an earlier release shared between stacks
/// no longer resolves. Such a run leaves the remembered session in place, so
/// the next run without `--account` restores that session and its pairings
/// rather than provisioning the default one.
#[tokio::test]
async fn an_unresolved_account_keeps_the_remembered_session() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let network = Network::default().bundled_stack(ChainBackend::Rpc);
	let catalog = SessionCatalog::new(temporary.path().to_path_buf(), network.state_directory())?;
	catalog.set_current("headless.01")?;
	let args =
		SigningHostArgs { account: Some("auto-1".to_string()), ..SigningHostArgs::default() };

	let session =
		start_signing_host(&args, catalog, DEFAULT_SESSION_NAME.to_string(), network, None).await?;

	assert_eq!(
		(session.signer.is_none(), session.catalog.current_session()?),
		(true, CurrentSession::Pointed("headless.01".to_string()))
	);
	Ok(())
}

/// A clear deletes the session's own files. Sessions promoted later got a copy
/// of its mnemonic, and an earlier release kept one in `accounts.json` directly
/// under `v2`. No clear touches those, so the prompt says they may stay.
#[tokio::test]
async fn the_clear_prompt_says_what_it_leaves() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let session = unfinished_session(temporary.path(), "alice").await?;

	let (_, detail) =
		session_clear_confirmation(&session, &SessionClearTarget::Named("alice".to_string()), true);

	assert_eq!(
		detail,
		"This permanently deletes its signer keys, scripts, storage, and permissions for \
		 paseo-next-v2. On-chain usernames are not removed. Copies of the mnemonics may remain in \
		 other sessions' accounts.json, and in accounts.json directly under v2 from an earlier \
		 release. The active session is included, so the signing host will stop."
	);
	Ok(())
}

#[tokio::test]
async fn session_selection_activates_a_finished_account_without_reprovisioning() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let mut session = unfinished_session(temporary.path(), "pending").await?;
	let accounts = finish_session_account(&session)?;
	session.network = session.network.with_dub("http://127.0.0.1:1/");
	let mut resets = session.runtime_factory.connection_reset().unwrap();
	let expected_key = root_public_key(&RootEntropy::new([0; 16]));

	switch_session(&mut session, "pending".to_string()).await?;

	assert_eq!(
		(
			session.runtime.has_active_session(),
			session.runtime.statement_renewal_owner_key().ok(),
			session.profile.as_ref().map(|profile| profile.name.as_str()),
			session.catalog.current_session()?,
			*resets.borrow_and_update(),
			std::fs::read(
				session.profile.as_ref().unwrap().account_base_path.join("accounts.json")
			)?,
		),
		(
			true,
			Some(expected_key),
			Some("pending.01"),
			CurrentSession::Pointed("pending.01".to_string()),
			1,
			accounts,
		)
	);
	let runtime = session.runtime.clone();
	switch_session(&mut session, "pending".to_string()).await?;
	assert_eq!((Arc::ptr_eq(&runtime, &session.runtime), resets.has_changed()?), (true, false));
	Ok(())
}

#[tokio::test]
async fn session_selection_preserves_the_active_profile_when_promotion_cannot_commit() -> Result<()>
{
	// The blocked pointer cannot be read, so the catalog falls back to the provisioned sessions,
	// which never include the default profile.
	for (name, slash_command, unpointed) in [
		(DEFAULT_SESSION_NAME, false, CurrentSession::Fresh),
		("pending", true, CurrentSession::Recovered("pending".to_string())),
		("pending", false, CurrentSession::Recovered("pending".to_string())),
	] {
		let temporary = tempfile::tempdir()?;
		let mut session = unfinished_session(temporary.path(), name).await?;
		let profile = session.profile.clone().unwrap();
		let accounts = finish_session_account(&session)?;
		let contents = [
			(
				profile.path.join("session.json"),
				br#"{"version":1,"last_script":"saved.ts"}"#.to_vec(),
			),
			(profile.path.join("core-storage.json"), br#"{"values":{}}"#.to_vec()),
			(profile.path.join("scripts/saved.ts"), b"console.log('saved');".to_vec()),
			(profile.product_storage_dir.join("saved"), b"product data".to_vec()),
		];
		for (path, bytes) in &contents {
			std::fs::create_dir_all(path.parent().unwrap())?;
			std::fs::write(path, bytes)?;
		}
		let role = session.catalog.profile(DEFAULT_SESSION_NAME)?;
		let blocked_pointer = role.path.join("current-session");
		std::fs::remove_file(&blocked_pointer)?;
		std::fs::create_dir(&blocked_pointer)?;
		let runtime = session.runtime.clone();
		let resets = session.runtime_factory.connection_reset().unwrap();

		let result = if slash_command {
			switch_session(&mut session, "pending".to_string()).await
		} else {
			ensure_signer(&mut session).await
		};
		let error = result.expect_err("failed persistence must leave the active profile usable");

		assert!(error.to_string().contains("write current session"), "{error:#}");
		assert_eq!(
			(
				Arc::ptr_eq(&runtime, &session.runtime),
				session.profile.as_ref(),
				session.catalog.current_session()?,
				resets.has_changed()?,
				std::fs::read(profile.account_base_path.join("accounts.json"))?,
			),
			(true, Some(&profile), unpointed, false, accounts.clone())
		);
		for (path, bytes) in &contents {
			assert_eq!(
				std::fs::read(path).with_context(|| format!("read restored {}", path.display()))?,
				*bytes,
				"{}",
				path.display()
			);
		}

		std::fs::remove_dir(&blocked_pointer)?;
		std::fs::write(&blocked_pointer, format!("{name}\n"))?;
		if slash_command {
			switch_session(&mut session, "pending".to_string()).await?;
		} else {
			ensure_signer(&mut session).await?;
		}
		assert_eq!(
			(
				session.runtime.has_active_session(),
				session.runtime.statement_renewal_owner_key().ok(),
				std::fs::read(
					session.profile.as_ref().unwrap().account_base_path.join("accounts.json")
				)?,
			),
			(true, Some(root_public_key(&RootEntropy::new([0; 16]))), accounts)
		);
	}
	Ok(())
}

async fn active_session(base_path: &Path) -> Result<SigningHostSession> {
	let mut session = unfinished_session(base_path, "pending").await?;
	finish_session_account(&session)?;
	switch_session(&mut session, "pending".to_string()).await?;
	Ok(session)
}

#[tokio::test]
async fn session_selection_failure_keeps_the_working_identity_and_responders() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let mut session = active_session(temporary.path()).await?;
	let runtime = session.runtime.clone();
	let owner = runtime.statement_renewal_owner_key().unwrap();
	let resets = session.runtime_factory.connection_reset().unwrap();
	let serving = tokio::spawn(std::future::pending::<()>());
	let serving_abort = serving.abort_handle();
	session.serving = Some(serving);
	session.network = session.network.with_dub("http://127.0.0.1:1/");

	session.catalog.ensure_profile("workbench.99")?;
	for name in ["foo", "carol", "workbench.99", "another"] {
		let expected_error = match name {
			"foo" | "carol" => {
				format!(
					"session name {name:?} must contain at least 6 lowercase ASCII letters to create an account; digits and separators do not count"
				)
			},
			"workbench.99" => {
				format!(
					"session {name:?} has no saved account; choose a username base to create one"
				)
			},
			_ => format!("check lite username {name:?} availability"),
		};
		let error = switch_session(&mut session, name.to_string())
			.await
			.expect_err("failed selection must preserve the active signer");

		assert_eq!(
			(
				error.to_string(),
				Arc::ptr_eq(&runtime, &session.runtime),
				session.runtime.statement_renewal_owner_key().ok(),
				session.catalog.current_session()?,
				resets.has_changed()?,
				session.serving.is_some(),
				serving_abort.is_finished(),
				session.catalog.exists(name),
			),
			(
				expected_error,
				true,
				Some(owner),
				CurrentSession::Pointed("pending.01".to_string()),
				false,
				true,
				false,
				matches!(name, "workbench.99" | "another"),
			)
		);
	}
	Ok(())
}

/// A session kept in `path`, with its product storage under `storage`.
fn session_profile_at(path: &Path) -> SessionProfile {
	SessionProfile {
		name: "test".to_string(),
		path: path.to_path_buf(),
		product_storage_dir: path.join("storage"),
		account_base_path: path.to_path_buf(),
	}
}

#[tokio::test]
async fn pairing_rejects_an_invalid_code_before_provisioning_a_signer() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let mut session = unfinished_session(temporary.path(), "pending").await?;
	session.network = session.network.with_dub("http://127.0.0.1:1/");
	let invalid = "polkadotapp://pair?handshake=ff";

	for result in [
		respond_to_deeplink(&mut session, invalid.to_string()).await,
		start_deeplink_responder(&mut session, invalid.to_string()).await,
	] {
		let error = result.expect_err("the code uses an unknown version");
		std::assert_matches!(
			error.downcast_ref::<SessionOperationError>(),
			Some(SessionOperationError::Pairing(PairHostError::UnsupportedVersion {
				version: 256
			})),
			"an invalid code must fail before contacting the identity service: {error:#}"
		);
	}
	Ok(())
}

#[tokio::test]
async fn cancelling_a_slot_request_does_not_leave_an_unpaired_device_in_the_ledger() -> Result<()> {
	use truapi::PairedHostSlots;

	let temporary = tempfile::tempdir()?;
	let session = active_session(temporary.path()).await?;
	let peer = PairedSsoPeer { statement_account_id: [7; 32], encryption_public_key: [8; 32] };
	let mut allocations = session.slots.await_pairing(peer);
	let interrupted = async {
		let request = allocations.recv().await.unwrap();
		session
			.runtime
			.track_statement_renewal_targets(vec![pairing_device_renewal_target(
				peer.statement_account_id,
			)])
			.await
			.unwrap();
		drop(request);
	};

	let (result, ()) = tokio::join!(session.slots.allocate(peer), interrupted);

	std::assert_matches!(result, Err(PairedHostSlotError::Failed { .. }));
	assert_eq!(session.runtime.statement_renewal_targets().await.unwrap(), Vec::new());
	Ok(())
}

/// A paired host's statement slot is renewed every period until it is
/// released, so a host the core forgets has to leave the renewal ledger.
#[tokio::test]
async fn a_released_slot_is_no_longer_renewed() -> Result<()> {
	use truapi::PairedHostSlots;

	let temporary = tempfile::tempdir()?;
	let session = active_session(temporary.path()).await?;
	let peer = PairedSsoPeer { statement_account_id: [7; 32], encryption_public_key: [8; 32] };
	let kept = pairing_device_renewal_target([9; 32]);
	session
		.runtime
		.track_statement_renewal_targets(vec![
			pairing_device_renewal_target(peer.statement_account_id),
			kept.clone(),
		])
		.await
		.expect("the targets are tracked");

	session.slots.release(peer).await;

	let renewed = session.runtime.statement_renewal_targets().await.expect("the ledger is read");
	let targets: Vec<_> = renewed.into_iter().map(|tracked| tracked.target).collect();
	assert_eq!(targets, vec![kept]);
	Ok(())
}

#[tokio::test]
async fn the_signing_runtime_keeps_its_core_database_in_the_profile_directory() {
	// Each profile keeps its own durable state, so switching users never
	// mixes two ledgers.
	let profile = tempfile::tempdir().unwrap();
	let SigningRuntime { runtime, .. } = build_signing_runtime(
		&crate::network::Network::PaseoNextV2.bundled_stack(ChainBackend::Rpc),
		&session_profile_at(profile.path()),
		ApprovalPolicy::AutoAccept,
		None,
		None,
		None,
	)
	.unwrap();

	let status = runtime.core_database_status().await.unwrap();

	let file = profile.path().canonicalize().unwrap().join(truapi::store::CORE_DB_FILE);
	assert_eq!(
		status.path,
		Some(file.to_string_lossy().into_owned()),
		"the core database lives in the profile directory"
	);
}

#[tokio::test]
async fn a_core_database_this_build_cannot_open_asks_for_cleanup() {
	// Running an older build on a session a newer build migrated must tell
	// the user how to restart cleanly instead of only reporting the failure.
	let root = tempfile::tempdir().unwrap();
	let profile = root.path().join("my session");
	std::fs::create_dir_all(&profile).unwrap();
	let database = profile.join(truapi::store::CORE_DB_FILE);
	rusqlite::Connection::open(&database)
		.unwrap()
		.pragma_update(None, "user_version", 1000)
		.unwrap();
	let build = || {
		build_signing_runtime(
			&crate::network::Network::PaseoNextV2.bundled_stack(ChainBackend::Rpc),
			&session_profile_at(&profile),
			ApprovalPolicy::AutoAccept,
			None,
			None,
			None,
		)
	};

	let error = build().err().expect("a newer schema is rejected");

	let database = database.display();
	let cleanup = format!("rm -f '{database}' '{database}-wal' '{database}-shm'");
	assert_eq!(
		error.to_string(),
		format!(
			"cannot open the core database {database}. A newer truapi-host may have \
			 written it, or it is damaged. Run a newer truapi-host, or delete it to \
			 start clean; the session keeps its accounts and its paired devices pair \
			 again:\n  {cleanup}"
		)
	);
	let status = std::process::Command::new("sh").arg("-c").arg(&cleanup).status().unwrap();
	assert!(status.success());
	build().expect("the session starts cleanly after cleanup");
}

/// The pairing deeplink of a CLI pairing host on the default network, whose
/// stack has a link.
///
/// How tightly a QR code packs a key depends on the digits in its hex, and
/// about one random pair of keys in a thousand packs worse than this one.
pub fn linked_pairing_deeplink() -> String {
	let config = pairing_host_config(Network::default().app_stack())
		.expect("the pairing host config is valid");
	let key = |hex_key: &str| -> [u8; 32] { hex::decode(hex_key).unwrap().try_into().unwrap() };
	truapi::host_logic::sso::pairing::build_pairing_deeplink(
		DEEPLINK_SCHEME,
		key("529d31d13b272565aa92ba37985d0380d3a558539cc432bcf4893c31f5300c50"),
		key("21deaafee70148d0ae5ed7268beca0471b59fecb9e8dbcdf5326798f5d2642d8"),
		&config,
	)
}

const NO_LINK_REFUSAL: &str = "this host runs a stack with no link, so it cannot pair with a \
                               host that names its stack; run it with --stack <link>";

/// A signing host on a local descriptor file has no link, so it cannot show it
/// runs the stack a pairing host names. The refusal says to run it with
/// `--stack <link>`. That would not help a signing host on another stack, whose
/// refusal gives the link to open on the pairing host.
#[test]
fn a_signing_host_without_a_stack_link_says_how_to_pair_with_a_named_stack() {
	let deeplink = linked_pairing_deeplink();
	let other = Network::PcfDevnet.app_stack();
	let local = Network::default().bundled_stack(ChainBackend::Rpc).core_stack();

	pairing_code_for_stack(&Network::default().app_stack(), &deeplink)
		.expect("both hosts run the default network's stack");
	assert_eq!(pairing_code_for_stack(&local, &deeplink).unwrap_err().to_string(), NO_LINK_REFUSAL);
	assert_eq!(
		pairing_code_for_stack(&other, &deeplink).unwrap_err().to_string(),
		format!(
			"the pairing host names another stack, or this host's by another link; open {} on it \
			 and scan its new code",
			Network::PcfDevnet.pointer().to_link(trinity_stack::DEFAULT_LINK_BASE)
		)
	);
}

/// Pairing refuses the stack before it announces or allocates anything. Both
/// start by resolving the session's signer, so a session that still has none
/// did neither.
#[tokio::test]
async fn pairing_refuses_the_stack_before_announcing_anything() -> Result<()> {
	let base_path = tempfile::tempdir()?;
	let mut session = unfinished_session(base_path.path(), "pending").await?;
	finish_session_account(&session)?;
	let deeplink = linked_pairing_deeplink();

	for result in [
		respond_to_deeplink(&mut session, deeplink.clone()).await,
		start_deeplink_responder(&mut session, deeplink).await,
	] {
		let refused = result.expect_err("the local stack has no link");
		assert_eq!(
			(refused.to_string().as_str(), session.signer.is_none(), session.serving.is_none()),
			(NO_LINK_REFUSAL, true, true)
		);
	}
	Ok(())
}

/// The light client drops a PGAS claim, so a submit there would only wait
/// out its timeout. It is refused before a key is derived or a chain dialed.
#[tokio::test]
async fn pgas_check_refuses_to_submit_on_the_light_client() {
	let network = Network::default().bundled_stack(ChainBackend::LightClient);

	let error = run_pgas_check(String::new(), network, Some("00".repeat(32)), true)
		.await
		.expect_err("a submit on the light client is refused");

	assert_eq!(
		error.to_string(),
		"--submit needs --chain-backend rpc: the light client drops a PGAS claim, because \
		 smoldot refuses the proof Asset Hub's nodes return for its validation"
	);
}

#[test]
fn paired_device_list_is_sorted_and_includes_available_display_metadata() {
	use truapi::{PairingId, platform::PairingProposalMetadata};

	let host = |byte: u8, metadata| PairedHost {
		pairing_id: PairingId(i64::from(byte)),
		peer: PairedSsoPeer {
			statement_account_id: [byte; 32],
			encryption_public_key: [byte + 10; 32],
		},
		metadata,
		paired_at: 0,
	};
	let named = host(
		2,
		PairingProposalMetadata {
			host_name: Some("Desktop".to_string()),
			host_version: Some("1.2.3".to_string()),
			platform_type: Some("macOS".to_string()),
			platform_version: Some("26.1".to_string()),
			stack: None,
		},
	);
	let unknown = host(1, PairingProposalMetadata::default());

	assert_eq!(
		format_paired_device_list("alice.01", vec![named, unknown]),
		format!(
			"Paired devices for session alice.01\n0x{}  <unknown device>\n0x{}  Desktop · 1.2.3 · macOS 26.1",
			hex::encode([1; 32]),
			hex::encode([2; 32])
		)
	);
}

#[test]
fn paired_device_list_reports_an_empty_session() {
	assert_eq!(
		format_paired_device_list("alice.01", Vec::new()),
		"No paired devices for session alice.01"
	);
}

#[test]
fn a_session_name_promoted_away_still_selects_its_own_session() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let catalog = SessionCatalog::new(temporary.path().to_path_buf(), "testnet")?;
	let provisional = catalog.ensure_profile("worker-0")?;
	catalog.promote_to_user(&provisional, "alice.01")?;
	let args =
		SigningHostArgs { session: Some("worker-0".to_string()), ..SigningHostArgs::default() };

	assert_eq!(initial_session_name(&args, &catalog)?, "alice.01");
	Ok(())
}

#[test]
fn a_base_path_with_several_provisioned_sessions_and_no_pointer_refuses_to_guess() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let catalog = SessionCatalog::new(temporary.path().to_path_buf(), "testnet")?;
	for name in ["alice.01", "bob.02"] {
		let profile = catalog.ensure_profile(name)?;
		std::fs::write(profile.path.join("accounts.json"), "{}")?;
	}

	let error = initial_session_name(&SigningHostArgs::default(), &catalog)
		.expect_err("an ambiguous base path must not select an identity");

	let message = error.to_string();
	assert!(message.contains("alice.01"), "{message}");
	assert!(message.contains("bob.02"), "{message}");
	assert!(message.contains("--session"), "{message}");
	Ok(())
}

#[test]
fn a_lost_pointer_reselects_the_provisioned_session_instead_of_the_bootstrap_profile() -> Result<()>
{
	let temporary = tempfile::tempdir()?;
	let catalog = SessionCatalog::new(temporary.path().to_path_buf(), "testnet")?;
	let profile = catalog.ensure_profile("alice.01")?;
	std::fs::write(profile.path.join("accounts.json"), "{}")?;

	assert_eq!(initial_session_name(&SigningHostArgs::default(), &catalog)?, "alice.01");
	Ok(())
}

#[test]
fn slot_exhaustion_reaches_the_core_as_no_free_slot() {
	let errors = [
		anyhow::anyhow!("People chain is unavailable").context("pairing allowance renewal failed"),
		anyhow::anyhow!("no free StatementStore slot in period 42 (max 3)")
			.context("pairing allowance renewal failed"),
	];

	assert_eq!(
		errors.each_ref().map(slot_error),
		[
			PairedHostSlotError::Failed {
				reason: "pairing allowance renewal failed: People chain is unavailable".to_string(),
			},
			PairedHostSlotError::NoFreeSlot,
		]
	);
}

#[test]
fn an_auto_managed_signer_never_rotates_while_a_paired_host_depends_on_it() {
	assert!(signer_identity_may_rotate(true, 0));
	assert!(!signer_identity_may_rotate(true, 1));
	assert!(!signer_identity_may_rotate(true, 2));
	assert!(!signer_identity_may_rotate(false, 0));
}

#[test]
fn trace_log_level_is_available_before_or_after_the_subcommand() {
	let before = Cli::try_parse_from(["truapi-host", "--log-level", "trace", "signing-host"])
		.expect("global log level before subcommand should parse");
	let after = Cli::try_parse_from(["truapi-host", "signing-host", "--log-level", "trace"])
		.expect("global log level after subcommand should parse");

	assert_eq!(before.log_level, Some(LogLevel::Trace));
	assert_eq!(after.log_level, Some(LogLevel::Trace));
	assert_eq!(LogLevel::Trace.scoped_filter(), "warn,truapi=trace,truapi_host=trace");
}

#[test]
fn noisy_transport_targets_are_always_excluded_from_cli_logs() {
	assert!(!log_target_is_visible(terminal_ui::SSO_TRANSCRIPT_TARGET));
	assert!(!log_target_is_visible("rustls"));
	assert!(!log_target_is_visible("rustls::client::tls13"));
	assert!(!log_target_is_visible("tungstenite::protocol"));
	assert!(!log_target_is_visible("tungstenite::protocol::frame::socket"));
	assert!(log_target_is_visible("tungstenite::handshake"));
	assert!(log_target_is_visible("truapi::runtime"));
}

#[test]
fn signing_host_exec_accepts_one_slash_command() {
	let cli =
		Cli::try_parse_from(["truapi-host", "signing-host", "--auto-accept", "exec", "/help"])
			.expect("exec slash command should parse");
	let Command::SigningHost(args) = cli.command else {
		panic!("expected signing-host command");
	};
	let Some(SigningHostAction::Exec { command }) = args.action else {
		panic!("expected exec action");
	};
	assert_eq!(command, "/help");
	assert_eq!(args.frame_listen, None);
}

/// The product id and the frame port are the two values the host and the
/// product must agree on, and `dev` derives both so they cannot drift.
#[test]
fn dev_derives_the_product_id_from_the_app_port_and_wraps_a_command() {
	let cli = Cli::try_parse_from([
		"truapi-host",
		"dev",
		"--app-port",
		"5173",
		"--",
		"pnpm",
		"dev",
		"--host",
	])
	.expect("dev should parse a wrapped command");
	let Command::Dev(args) = cli.command else {
		panic!("expected dev command");
	};

	assert_eq!(args.app_port, 5173);
	assert_eq!(args.port, DEFAULT_DEV_PORT);
	assert_eq!(args.product_id, None);
	assert_eq!(args.command, ["pnpm", "dev", "--host"]);
}

#[test]
fn dev_runs_a_bare_host_when_no_command_is_wrapped() {
	let cli = Cli::try_parse_from(["truapi-host", "dev", "--product-id", "playground.paseo"])
		.expect("dev should parse without a wrapped command");
	let Command::Dev(args) = cli.command else {
		panic!("expected dev command");
	};

	assert_eq!(args.product_id.as_ref().map(ProductId::as_str), Some("playground.paseo"));
	assert_eq!(args.app_port, 3000);
	assert!(args.command.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn script_completion_removes_the_private_frame_socket_before_returning() -> Result<()> {
	struct UnusedRuntimeFactory;

	impl frame_server::ProductRuntimeFactory for UnusedRuntimeFactory {
		fn product_runtime(
			&self,
			_product: truapi::ProductContext,
			_sink: Arc<dyn truapi::FrameSink>,
		) -> truapi::ProductRuntime {
			panic!("the completed script must not open a product connection")
		}
	}

	for script_failed in [false, true] {
		let frame_server = frame_server::bind(None).await?;
		let socket = PathBuf::from(
			frame_server
				.endpoint()
				.strip_prefix("ws+unix:")
				.context("expected a private Unix socket")?,
		);
		let directory = socket.parent().context("socket has no directory")?;
		assert!(socket.exists());
		let product = frame_server::ProductSelection::new(
			ProductId::for_test("script-cleanup.dot"),
			ExecutableKind::App,
			&network::Network::default().bundled_stack(ChainBackend::Rpc).core_stack(),
		)?;
		let result =
			with_frame_server(Arc::new(UnusedRuntimeFactory), product, frame_server, async move {
				anyhow::ensure!(!script_failed, "script failed");
				Ok(())
			})
			.await;

		assert_eq!(
			(result.is_err(), socket.exists(), directory.exists()),
			(script_failed, false, false),
		);
	}
	Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn dev_force_kills_a_term_ignoring_descendant_after_its_launcher_exits() -> Result<()> {
	const READY_PATH_ENV: &str = "TRUAPI_DEV_COMMAND_TEST_READY_PATH";

	if let Some(ready_path) = std::env::var_os(READY_PATH_ENV) {
		let _terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
		let _listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
		std::fs::write(ready_path, format!("{} {}", _listener.local_addr()?, std::process::id()))?;
		return std::future::pending().await;
	}

	let temporary = tempfile::tempdir()?;
	let ready_path = temporary.path().join("descendant-ready");
	let executable = std::env::current_exe()?.to_string_lossy().into_owned();
	let launcher = r#"
"$1" --exact tests::dev_force_kills_a_term_ignoring_descendant_after_its_launcher_exits --no-capture &
attempts=0
while [ ! -s "$TRUAPI_DEV_COMMAND_TEST_READY_PATH" ] && [ "$attempts" -lt 500 ]; do
    attempts=$((attempts + 1))
    sleep 0.01
done
test -s "$TRUAPI_DEV_COMMAND_TEST_READY_PATH"
"#;
	let started = std::time::Instant::now();
	let exit_code = run_dev_command(vec![
		"env".to_string(),
		format!("{READY_PATH_ENV}={}", ready_path.display()),
		"sh".to_string(),
		"-c".to_string(),
		launcher.to_string(),
		"sh".to_string(),
		executable,
	])
	.await?;
	let ready = std::fs::read_to_string(&ready_path)?;
	let (address, pid) =
		ready.split_once(' ').context("descendant readiness record is incomplete")?;
	let address = address.parse::<SocketAddr>()?;
	let port_was_released = std::net::TcpListener::bind(address).is_ok();
	if !port_was_released {
		let pid = pid
			.trim()
			.parse::<i32>()
			.ok()
			.and_then(rustix::process::Pid::from_raw)
			.context("descendant pid is invalid")?;
		let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
	}

	assert_eq!(
		(exit_code, port_was_released, started.elapsed() >= DEV_COMMAND_GRACE,),
		(0, true, true)
	);
	Ok(())
}

#[test]
fn frame_listen_explicitly_selects_tcp_websockets() {
	let cli = Cli::try_parse_from(["truapi-host", "pairing-host", "--frame-listen", "127.0.0.1:0"])
		.expect("explicit TCP frame listener should parse");
	let Command::PairingHost(args) = cli.command else {
		panic!("expected pairing-host command");
	};

	assert_eq!(args.frame_listen, Some("127.0.0.1:0".parse().expect("valid socket address")));
}

#[test]
fn signing_host_rejects_script_and_exec_together() {
	let cli = Cli::try_parse_from([
		"truapi-host",
		"signing-host",
		"--script",
		"smoke.ts",
		"exec",
		"/help",
	])
	.expect("clap should parse parent options before exec");
	let Command::SigningHost(args) = cli.command else {
		panic!("expected signing-host command");
	};
	assert!(
		validate_signing_args(&args)
			.unwrap_err()
			.to_string()
			.contains("--script cannot be combined")
	);
}

#[test]
fn signing_host_serve_needs_no_tty_and_refuses_one_shot_modes() {
	let cli = Cli::try_parse_from([
		"truapi-host",
		"signing-host",
		"--serve",
		"--frame-listen",
		"127.0.0.1:9955",
		"--auto-accept",
	])
	.expect("serve should parse");
	let Command::SigningHost(args) = cli.command else {
		panic!("expected signing-host command");
	};
	assert!(args.serve);
	assert!(validate_signing_args(&args).is_ok());

	let with_script =
		Cli::try_parse_from(["truapi-host", "signing-host", "--serve", "--script", "smoke.ts"])
			.expect("serve with a script should parse");
	let Command::SigningHost(args) = with_script.command else {
		panic!("expected signing-host command");
	};
	assert!(
		validate_signing_args(&args)
			.unwrap_err()
			.to_string()
			.contains("--serve cannot be combined with --script")
	);

	let with_exec =
		Cli::try_parse_from(["truapi-host", "signing-host", "--serve", "exec", "/help"])
			.expect("serve with exec should parse");
	let Command::SigningHost(args) = with_exec.command else {
		panic!("expected signing-host command");
	};
	assert!(
		validate_signing_args(&args)
			.unwrap_err()
			.to_string()
			.contains("--serve cannot be combined with the exec subcommand")
	);
}

#[test]
fn serve_ready_names_the_endpoint_and_the_approval_policy() {
	let prompting = terminal_ui::SystemEvent::ServeReady {
		url: "ws://127.0.0.1:9955".to_string(),
		auto_accept: false,
	}
	.human();
	assert!(prompting.contains("ws://127.0.0.1:9955"));
	assert!(prompting.contains("--auto-accept"));

	let accepting = terminal_ui::SystemEvent::ServeReady {
		url: "ws://127.0.0.1:9955".to_string(),
		auto_accept: true,
	}
	.human();
	assert!(accepting.contains("approved automatically"));
}

#[test]
fn signing_host_accepts_a_startup_session() {
	let cli = Cli::try_parse_from([
		"truapi-host",
		"signing-host",
		"--session",
		"alice",
		"exec",
		"/session",
	])
	.expect("startup session should parse");
	let Command::SigningHost(args) = cli.command else {
		panic!("expected signing-host command");
	};

	assert_eq!(args.session.as_deref(), Some("alice"));
	assert!(validate_signing_args(&args).is_ok());
}

#[test]
fn rerun_without_a_selected_script_does_not_create_or_edit_a_project() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let projects = temporary.path().join("scripts");

	let error = select_script(&ScriptCommand::Run(None), &projects, &mut None).unwrap_err();

	assert_eq!(
		(error.to_string(), projects.exists()),
		(
			"no script selected; use /script to create one or /script <path> to select one"
				.to_string(),
			false
		)
	);
	Ok(())
}

#[test]
fn clearing_sessions_keeps_managed_script_projects() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let base = Some(temporary.path().to_path_buf());
	let catalog = SessionCatalog::new(state_base_path(base.clone()), "testnet")?;
	let profile = catalog.ensure_profile(DEFAULT_SESSION_NAME)?;
	let projects = script_project_directory(base);
	let script = select_script_to_edit(&projects, &mut None)?;
	sessions::store_session_last_script(&profile.path, &script)?;

	catalog.clear(catalog.prepare_clear(&SessionClearTarget::All)?)?;

	assert_eq!(
		(projects, script.is_file(), profile.path.exists()),
		(temporary.path().join("scripts"), true, false)
	);
	Ok(())
}

#[test]
fn bare_script_selection_reuses_the_last_existing_script() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let mut last_script = None;

	let first = select_script_to_edit(temporary.path(), &mut last_script)?;
	let second = select_script_to_edit(temporary.path(), &mut last_script)?;
	assert_eq!(second, first);

	std::fs::remove_file(&first)?;
	let replacement = select_script_to_edit(temporary.path(), &mut last_script)?;
	assert_ne!(replacement, first);
	assert!(replacement.is_file());
	Ok(())
}

#[test]
fn explicit_script_becomes_the_next_bare_script_selection() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let scripts = temporary.path().join("scripts");
	std::fs::create_dir_all(&scripts)?;
	let scratch = scripts.join("scratch.ts");
	std::fs::write(&scratch, "console.log('scratch');")?;
	let mut last_script = Some(scratch);
	let explicit = temporary.path().join("product-script.ts");
	std::fs::write(&explicit, "console.log('product');")?;

	let remembered = remember_script(Some(temporary.path()), &mut last_script, explicit.clone())?;
	let selected = select_script_to_edit(&scripts, &mut last_script)?;

	assert_eq!(remembered, explicit);
	assert_eq!(selected, explicit);
	assert_eq!(
		sessions::session_last_script(temporary.path())?.as_deref(),
		Some(explicit.as_path())
	);
	Ok(())
}

#[test]
fn signing_host_rejects_managed_session_with_mnemonic() {
	let cli = Cli::try_parse_from([
		"truapi-host",
		"signing-host",
		"--mnemonic",
		"abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
		"--session",
		"alice",
		"exec",
		"/session",
	])
	.expect("clap should parse conflicting signer options");
	let Command::SigningHost(args) = cli.command else {
		panic!("expected signing-host command");
	};

	assert!(
		validate_signing_args(&args)
			.unwrap_err()
			.to_string()
			.contains("--session cannot be used")
	);
}

#[test]
fn paired_device_management_rejects_an_ephemeral_mnemonic_session() {
	let cli = Cli::try_parse_from([
		"truapi-host",
		"signing-host",
		"--mnemonic",
		"abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
		"exec",
		"/devices",
	])
	.expect("clap should parse the command before lifecycle validation");
	let Command::SigningHost(args) = cli.command else {
		panic!("expected signing-host command");
	};

	assert_eq!(
		validate_signing_args(&args).unwrap_err().to_string(),
		"paired-device management is unavailable when launched with --mnemonic"
	);
}

#[test]
fn saved_log_level_is_the_default_but_explicit_selection_wins() {
	assert_eq!(
		[
			resolve_log_level(None, None),
			resolve_log_level(None, Some(LogLevel::Debug)),
			resolve_log_level(Some(LogLevel::Trace), Some(LogLevel::Debug)),
		],
		[LogLevel::Info, LogLevel::Debug, LogLevel::Trace]
	);
}

#[test]
fn log_levels_display_in_lowercase() {
	assert_eq!(
		[LogLevel::Error, LogLevel::Warn, LogLevel::Info, LogLevel::Debug, LogLevel::Trace,]
			.map(|level| level.to_string()),
		["error", "warn", "info", "debug", "trace"]
	);
}

#[test]
fn valid_rust_log_value_replaces_the_resolved_level() {
	let (filter, displayed) = startup_filter(Some(" warn,truapi=trace "), LogLevel::Info);
	let (_, fallback) = startup_filter(Some("truapi=verbose"), LogLevel::Debug);

	assert_eq!(
		(filter.to_string(), displayed, fallback),
		("truapi=trace,warn".to_string(), "warn,truapi=trace".to_string(), "debug".to_string())
	);
}

#[test]
fn log_preference_uses_the_selected_host_base_path() {
	for arguments in [
		vec!["truapi-host", "pairing-host", "--base-path", "custom-state"],
		vec!["truapi-host", "signing-host", "--base-path", "custom-state"],
		vec!["truapi-host", "dev", "--base-path", "custom-state"],
		vec!["truapi-host", "materials", "resolve", "face.json", "--base-path", "custom-state"],
	] {
		let cli = Cli::try_parse_from(arguments).expect("host command should parse");

		assert_eq!(command_base_path(&cli.command), PathBuf::from("custom-state/v2"));
	}
}

#[test]
fn log_level_preference_round_trips() -> Result<()> {
	let temporary = tempfile::tempdir()?;

	assert_eq!(load_log_level(temporary.path())?, None);
	store_log_level(temporary.path(), LogLevel::Debug)?;
	store_log_level(temporary.path(), LogLevel::Trace)?;

	assert_eq!(load_log_level(temporary.path())?, Some(LogLevel::Trace));
	Ok(())
}

#[test]
fn invalid_saved_log_level_is_reported() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	std::fs::write(temporary.path().join(LOG_LEVEL_FILE), "verbose\n")?;

	let error = format!("{:#}", load_log_level(temporary.path()).unwrap_err());

	assert!(error.contains("invalid log level `verbose`"), "{error}");
	Ok(())
}

#[test]
fn log_controller_persists_successful_updates() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let reloaded = Arc::new(std::sync::Mutex::new(None));
	let observed = reloaded.clone();
	let controller = LogController {
		reload: Arc::new(move |level| {
			*observed.lock().expect("reload observation lock") = Some(level);
			Ok(())
		}),
		base_path: temporary.path().to_path_buf(),
	};

	controller.set(LogLevel::Debug)?;

	assert_eq!(
		(*reloaded.lock().expect("reload observation lock"), load_log_level(temporary.path())?,),
		(Some(LogLevel::Debug), Some(LogLevel::Debug))
	);
	Ok(())
}

#[test]
fn log_controller_does_not_reload_when_persistence_fails() -> Result<()> {
	let temporary = tempfile::tempdir()?;
	let base_path = temporary.path().join("not-a-directory");
	std::fs::write(&base_path, "occupied")?;
	let reloaded = Arc::new(std::sync::Mutex::new(None));
	let observed = reloaded.clone();
	let controller = LogController {
		reload: Arc::new(move |level| {
			*observed.lock().expect("reload observation lock") = Some(level);
			Ok(())
		}),
		base_path,
	};

	let error = controller.set(LogLevel::Debug).unwrap_err().to_string();

	assert!(error.contains("persist saved log level"), "{error}");
	assert_eq!(*reloaded.lock().expect("reload observation lock"), None);
	Ok(())
}

struct SilentSink;

impl DebugSink for SilentSink {
	fn emit(&self, _event: DebugEvent) {}
}

struct UnusedFactory;

impl frame_server::ProductRuntimeFactory for UnusedFactory {
	fn product_runtime(
		&self,
		_product: ProductContext,
		_sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		panic!("this test observes the wrapping decision only")
	}
}

/// What `DebugTappedRuntime` does once installed is covered next to it. This
/// covers whether it is installed at all: a `tap_for_debugger` that returned
/// `factory` in both arms leaves a host that accepts `--debugger`, announces
/// the dial, and streams nothing.
#[test]
fn the_tap_wraps_the_factory_exactly_when_a_sink_was_opened() {
	let factory: Arc<dyn frame_server::ProductRuntimeFactory> = Arc::new(UnusedFactory);
	let tapped = tap_for_debugger(factory.clone(), Some(Arc::new(SilentSink)));
	let untapped = tap_for_debugger(factory.clone(), None);

	assert_eq!((Arc::ptr_eq(&factory, &tapped), Arc::ptr_eq(&factory, &untapped)), (false, true));
}
