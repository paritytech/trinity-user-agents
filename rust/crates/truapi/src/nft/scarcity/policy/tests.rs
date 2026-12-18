use futures::executor::block_on;
use subxt::{ext::frame_decode::extrinsics::decode_extrinsic, utils::H256};
use truapi::latest::GenericError;

use super::*;
use crate::{
	chain::{
		DEFAULT_MORTALITY_PERIOD, HashAndNumber, Mortality, StorageWatchError,
		extrinsic_service_serving,
	},
	durable::{DomainId, DurableTxStatus, SubmissionPlan, Window},
	encrypted_storage::{EncryptedStorage, MemoryEncryptedStorage},
	host_logic::root_entropy::RootEntropy,
	nft::{
		ItemSlot, PurseId,
		keys::ItemIndex,
		scarcity::{
			chain::TransferContext,
			testing::{ASSET_HUB_PIPELINE, FixedMoveBudget},
		},
		testing::{FixedEntropy, TEST_ENTROPY, TEST_INSTALLATION, imported_test_key},
	},
	runtime::AuthorityError,
	test_support::{ASSET_HUB_METADATA_BYTES, asset_hub_metadata},
	unix_time::current_unix_secs,
};

const FINALIZED: HashAndNumber = HashAndNumber { hash: H256([0x0f; 32]), number: 2_138_796 };
/// The best head, ahead of [`FINALIZED`]: an NFT minted there is held only here.
const BEST: HashAndNumber = HashAndNumber { hash: H256([0x0b; 32]), number: 2_138_800 };
const DESTINATION: ItemKey = ItemKey([0x08; 32]);
const INSTANCE: u64 = 330;
const NOW: u64 = 1_700_000_000;
/// The genesis the scripted node's chain is configured with.
const GENESIS: H256 = H256([0xab; 32]);

/// Builds transfers over a scripted node serving the Asset Hub fixture.
fn transfer_extrinsics() -> Arc<ExtrinsicService> {
	Arc::new(extrinsic_service_serving(ASSET_HUB_METADATA_BYTES, ASSET_HUB_PIPELINE))
}

/// Scarcity storage a test writes by hand, held at [`BEST`] only.
#[derive(Default)]
struct ScriptedScarcity {
	held: HashMap<ItemKey, ScarcityNft>,
	locked_until: HashMap<ItemKey, u64>,
}

#[async_trait::async_trait]
impl ScarcityChain for ScriptedScarcity {
	async fn nfts_at(
		&self,
		at: H256,
		keys: &[ItemKey],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		let held = |key: &ItemKey| self.held.get(key).copied().filter(|_| at == BEST.hash);
		Ok(keys.iter().map(held).collect())
	}

	async fn instances_at(
		&self,
		at: H256,
		instances: &[u64],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		assert_eq!(at, BEST.hash);
		let found =
			|instance: &u64| self.held.values().find(|nft| nft.instance == *instance).copied();
		Ok(instances.iter().map(found).collect())
	}

	async fn locks_at(&self, at: H256, keys: &[ItemKey]) -> Result<KeyLocks, StorageWatchError> {
		assert_eq!(at, BEST.hash);
		let until = keys.iter().map(|key| self.locked_until.get(key).copied()).collect();
		Ok(KeyLocks { now: NOW, until })
	}

	async fn transfer_context(&self) -> Result<TransferContext, StorageWatchError> {
		Ok(TransferContext { birth: FINALIZED, best: BEST })
	}
}

/// What the source key holds when the transfer is still possible.
fn held_nft() -> ScarcityNft {
	ScarcityNft {
		instance: INSTANCE,
		collection: 27,
		item: 13,
		minted_at: 0,
		last_moved: 0,
		state_nonce: 3,
		moves: 0,
	}
}

/// A deferred transfer of the first key of purse 0 to [`DESTINATION`], as
/// the ledger registers it.
struct RegisteredTransfer {
	source: ItemKey,
	deferred: DeferredDurableTx,
}

fn registered_transfer(attempts: u32) -> RegisteredTransfer {
	registered_transfer_until(attempts, current_unix_secs() + TRANSFER_WAIT_LIMIT_SECS)
}

/// [`registered_transfer`] that stops waiting at unix time `give_up_after`.
fn registered_transfer_until(attempts: u32, give_up_after: u64) -> RegisteredTransfer {
	let slot = ItemSlot { purse: PurseId(0), installation: TEST_INSTALLATION, index: ItemIndex(0) };
	let source = RootEntropy::new(TEST_ENTROPY).item_keys(&[slot]).unwrap()[0];
	let params = TransferParams {
		source,
		signer: TransferSigner::Derived(slot),
		destination: DESTINATION,
		source_revision: SourceRevision::Unknown,
		give_up_after,
		mode: TransferMode::FeeLess,
	};
	deferred_transfer(params, attempts)
}

/// [`registered_transfer`] after one attempt that moved [`INSTANCE`].
fn retried_transfer() -> RegisteredTransfer {
	with_held_nft_revision(registered_transfer(1), SourceRevision::Built)
}

/// A transfer never built whose source key was handed off holding
/// [`held_nft`], as a reclaim of a cheque registers it.
fn handed_off_transfer() -> RegisteredTransfer {
	with_held_nft_revision(registered_transfer(0), SourceRevision::HandedOff)
}

/// `registered` with [`held_nft`] at its revision as its source revision,
/// recorded as `recorded_as`.
fn with_held_nft_revision(
	mut registered: RegisteredTransfer,
	recorded_as: fn(InstanceRevision) -> SourceRevision,
) -> RegisteredTransfer {
	let mut params = TransferParams::try_from(&registered.deferred.plan.params).unwrap();
	let state_nonce = held_nft().state_nonce;
	params.source_revision = recorded_as(InstanceRevision { instance: INSTANCE, state_nonce });
	registered.deferred.plan.params = params.into();
	registered
}

/// [`held_nft`] at `state_nonce`, held by a key that is neither the source
/// nor the destination.
fn held_elsewhere_at(state_nonce: u64) -> ScriptedScarcity {
	let elsewhere = ScarcityNft { state_nonce, ..held_nft() };
	let held = HashMap::from([(ItemKey([0xee; 32]), elsewhere)]);
	ScriptedScarcity { held, ..ScriptedScarcity::default() }
}

/// The answer for a transfer that waits for what its source key holds to
/// change.
fn waiting_for_source(registered: &RegisteredTransfer) -> Option<Preparation> {
	let tag = holding_change_tag(&registered.source);
	Some(Preparation::Wait(WaitCondition::Tag(tag)))
}

/// A deferred import of [`imported_test_key`] 0 to [`DESTINATION`], as the
/// ledger registers it, that stops waiting at unix time `give_up_after`.
fn registered_import_until(give_up_after: u64) -> RegisteredTransfer {
	let params = TransferParams {
		source: imported_test_key(0).key(),
		signer: TransferSigner::Imported,
		destination: DESTINATION,
		source_revision: SourceRevision::Unknown,
		give_up_after,
		mode: TransferMode::FeeLess,
	};
	deferred_transfer(params, 0)
}

fn deferred_transfer(params: TransferParams, attempts: u32) -> RegisteredTransfer {
	let source = params.source;
	let plan = SubmissionPlan { params: params.into() };
	let id = DurableTxId(1);
	let deferred = DeferredDurableTx {
		id,
		domain: DomainId::new("nft"),
		group: None,
		plan,
		attempts,
		dependencies: vec![],
	};
	RegisteredTransfer { source, deferred }
}

fn policy(chain: ScriptedScarcity) -> ScarcityTransferPolicy {
	policy_importing_from(chain, Arc::new(MemoryEncryptedStorage::default()))
}

/// A policy that reads imported secrets from `encrypted`.
fn policy_importing_from(
	chain: ScriptedScarcity,
	encrypted: Arc<dyn EncryptedStorage>,
) -> ScarcityTransferPolicy {
	ScarcityTransferPolicy::new(ScarcityTransferPolicyDeps {
		chain: Arc::new(chain),
		signer: Arc::new(FixedEntropy::new(TEST_ENTROPY)),
		imported: ImportedSecretStore::new(encrypted),
		extrinsics: transfer_extrinsics(),
		genesis: GENESIS,
		budget: Arc::new(FixedMoveBudget(MoveBudget::new(16))),
	})
}

/// Encrypted storage holding the secret of [`imported_test_key`] 0.
fn storage_with_imported_secret() -> Arc<dyn EncryptedStorage> {
	let encrypted = Arc::new(MemoryEncryptedStorage::default());
	let store = ImportedSecretStore::new(encrypted.clone());
	block_on(store.store_secrets(&[imported_test_key(0)])).unwrap();
	encrypted
}

fn prepare_import(
	registered: &RegisteredTransfer,
	chain: ScriptedScarcity,
	encrypted: Arc<dyn EncryptedStorage>,
) -> Option<Preparation> {
	let batch = [registered.deferred.clone()];
	let policy = policy_importing_from(chain, encrypted);
	block_on(policy.prepare(&batch)).unwrap().remove(&registered.deferred.id)
}

fn holding(registered: &RegisteredTransfer, nft: ScarcityNft) -> ScriptedScarcity {
	let held = HashMap::from([(registered.source, nft)]);
	ScriptedScarcity { held, ..ScriptedScarcity::default() }
}

fn prepare_one(registered: &RegisteredTransfer, chain: ScriptedScarcity) -> Option<Preparation> {
	let batch = [registered.deferred.clone()];
	let mut prepared = block_on(policy(chain).prepare(&batch)).unwrap();
	prepared.remove(&registered.deferred.id)
}

/// `registered` as a paid move whose PGAS claim reached `claim`.
fn paid_with_claim(registered: RegisteredTransfer, claim: DependencyStatus) -> RegisteredTransfer {
	let mut paid = registered;
	let mut params = TransferParams::try_from(&paid.deferred.plan.params).unwrap();
	params.mode = TransferMode::Paid;
	paid.deferred.plan.params = params.into();
	paid.deferred.dependencies = vec![DependencyStatusRecord { id: DurableTxId(0), status: claim }];
	paid
}

/// What the NFT at the source looks like once it used `moves` fee-less moves.
fn held_after_moves(moves: u16) -> ScarcityNft {
	ScarcityNft { moves, ..held_nft() }
}

/// Whether the policy builds `params` again after an attempt failed as `kind`.
fn retries(params: &TransferParams, kind: VerdictFailureKind) -> bool {
	let entry = DurableTxEntry {
		id: DurableTxId(1),
		domain: DomainId::new("nft"),
		group: None,
		tx_hash: H256([0x01; 32]),
		window: Window { birth: FINALIZED.number, period: 64 },
		status: DurableTxStatus::Pending,
		scanned_to: None,
		plan: None,
	};
	policy(ScriptedScarcity::default()).can_retry(&entry, &params.clone().into(), kind)
}
/// The answer for a transfer that is not built yet.
fn still_waiting() -> Option<Preparation> {
	Some(Preparation::Wait(WaitCondition::AskAgain))
}

/// An item is available once the best block holds it, so a transfer is judged
/// there: an NFT minted at the best head and not finalized yet is built, its
/// era born at the finalized head.
#[test]
fn an_nft_held_at_the_best_head_is_built_born_at_the_finalized_head() {
	let registered = registered_transfer(0);

	let prepared = prepare_one(&registered, holding(&registered, held_nft()));

	let Some(Preparation::Ready { extrinsic: signed, .. }) = prepared else {
		panic!("built: {prepared:?}")
	};
	assert_eq!(signed.mortality, Mortality::new(FINALIZED, DEFAULT_MORTALITY_PERIOD).unwrap());
}

/// The chain only accepts a transfer signed by the key that holds the NFT,
/// so the build signs with the key the params name, derived again at the
/// slot registration recorded.
#[test]
fn a_transfer_is_signed_by_the_key_it_spends() {
	let registered = registered_transfer(0);
	let metadata = asset_hub_metadata();

	let prepared = prepare_one(&registered, holding(&registered, held_nft()));

	let Some(Preparation::Ready { extrinsic: signed, .. }) = prepared else {
		panic!("built: {prepared:?}")
	};
	let bytes = signed.extrinsic.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &*metadata, metadata.types()).unwrap();
	let extensions = decoded.transaction_extension_payload().unwrap();
	let verify = extensions
		.iter()
		.find(|extension| extension.name() == "VerifyMultiSignature")
		.unwrap();
	assert!(bytes[verify.range()].ends_with(&registered.source.0));
}

/// The oracle proves a landing by the revision the live attempt signed,
/// so every build records it in the transfer's params.
#[test]
fn a_built_transfer_records_the_revision_it_signed() {
	let registered = registered_transfer(0);

	let prepared = prepare_one(&registered, holding(&registered, held_nft()));

	let Some(Preparation::Ready { params: Some(params), .. }) = prepared else {
		panic!("built without params: {prepared:?}")
	};
	let recorded = TransferParams::try_from(&params).unwrap().source_revision;
	let state_nonce = held_nft().state_nonce;
	assert_eq!(
		recorded,
		SourceRevision::Built(InstanceRevision { instance: INSTANCE, state_nonce })
	);
}

/// Products name items by key, so a first attempt moves whatever the key
/// holds, even when our records last saw another instance there.
#[test]
fn a_first_attempt_moves_whatever_instance_its_key_holds() {
	let registered = registered_transfer(0);
	let other = ScarcityNft { instance: INSTANCE + 1, ..held_nft() };

	let prepared = prepare_one(&registered, holding(&registered, other));

	let Some(Preparation::Ready { params: Some(params), .. }) = prepared else {
		panic!("built without params: {prepared:?}")
	};
	let recorded = TransferParams::try_from(&params).unwrap().source_revision;
	let state_nonce = other.state_nonce;
	assert_eq!(
		recorded,
		SourceRevision::Built(InstanceRevision { instance: INSTANCE + 1, state_nonce })
	);
}

/// A reorg can briefly show the source key without its NFT, and the oracle
/// proves a landing by the attempted instance, so a retry waits for that
/// instance to come back rather than moving another or failing.
#[test]
fn a_retry_waits_while_its_key_does_not_hold_the_attempted_instance() {
	let registered = retried_transfer();
	let moved_on = ScarcityNft { instance: INSTANCE + 1, ..held_nft() };

	let gone = prepare_one(&registered, ScriptedScarcity::default());
	let replaced = prepare_one(&registered, holding(&registered, moved_on));

	assert_eq!(gone, waiting_for_source(&registered));
	assert_eq!(replaced, waiting_for_source(&registered));
}

/// Every attempt of the retry has a final verdict, so none of them moved
/// the instance past the revision it signed. Someone else took it, such as
/// the recipient depositing first. Waiting cannot bring it back.
#[test]
fn a_retry_gives_up_once_someone_else_moved_its_instance_on() {
	let registered = retried_transfer();
	let moved_on = held_elsewhere_at(held_nft().state_nonce + 1);

	assert_eq!(
		prepare_one(&registered, moved_on),
		Some(give_up(TransferFailure::MovedByOtherParty))
	);
}

/// A revoke registered after the recipient's deposit landed finds the
/// cheque key empty. The revision recorded at handoff shows the NFT has
/// moved on, so it gives up at once instead of waiting out its limit.
#[test]
fn a_handed_off_key_emptied_by_someone_else_gives_up_before_its_first_attempt() {
	let registered = handed_off_transfer();
	let moved_on = held_elsewhere_at(held_nft().state_nonce + 1);

	assert_eq!(
		prepare_one(&registered, moved_on),
		Some(give_up(TransferFailure::MovedByOtherParty))
	);
}

/// The NFT stands at a revision before the one the key held, so it has not
/// reached the key yet, as after a reorg that dropped its arrival.
#[test]
fn a_handed_off_key_waits_while_its_nft_has_not_reached_it() {
	let registered = handed_off_transfer();
	let not_arrived = held_elsewhere_at(held_nft().state_nonce - 1);

	assert_eq!(prepare_one(&registered, not_arrived), waiting_for_source(&registered));
}

/// Anyone can send another instance to a cheque key. The key is the
/// sender's, so a revoke still brings home whatever it holds.
#[test]
fn a_first_attempt_moves_another_instance_its_handed_off_key_holds() {
	let registered = handed_off_transfer();
	let other_instance = ScarcityNft { instance: INSTANCE + 1, ..held_nft() };

	let prepared = prepare_one(&registered, holding(&registered, other_instance));

	std::assert_matches!(prepared, Some(Preparation::Ready { .. }));
}

/// Waiting is bounded, so an NFT that is gone for good does not keep its
/// item in use forever.
#[test]
fn a_transfer_still_waiting_past_its_limit_is_given_up() {
	let expired = registered_transfer_until(0, current_unix_secs() - 1);
	let mut locked = holding(&expired, held_nft());
	locked.locked_until.insert(expired.source, NOW + 1);

	let without_nft = prepare_one(&expired, ScriptedScarcity::default());
	let while_locked = prepare_one(&expired, locked);

	assert_eq!(without_nft, Some(give_up(TransferFailure::TimedOut)));
	assert_eq!(while_locked, Some(give_up(TransferFailure::TimedOut)));
}

/// The limit only bounds waiting: a transfer the chain allows is still built.
#[test]
fn a_transfer_past_its_limit_is_still_built_when_nothing_holds_it_back() {
	let expired = registered_transfer_until(0, current_unix_secs() - 1);

	let prepared = prepare_one(&expired, holding(&expired, held_nft()));

	std::assert_matches!(prepared, Some(Preparation::Ready { .. }));
}

#[test]
fn an_occupied_destination_is_given_up() {
	let registered = registered_transfer(0);
	let mut chain = holding(&registered, held_nft());
	chain.held.insert(DESTINATION, held_nft());

	let prepared = prepare_one(&registered, chain);

	assert_eq!(prepared, Some(give_up(TransferFailure::Other)));
}

#[test]
fn a_locked_key_waits_until_its_lock_ends() {
	let registered = registered_transfer(0);
	let locked = |until| {
		let mut chain = holding(&registered, held_nft());
		chain.locked_until.insert(registered.source, until);
		chain
	};

	let while_locked = prepare_one(&registered, locked(NOW + 1));
	let after_lock = prepare_one(&registered, locked(NOW));

	assert_eq!(while_locked, still_waiting());
	std::assert_matches!(after_lock, Some(Preparation::Ready { .. }));
}

#[test]
fn a_transfer_is_given_up_after_its_last_attempt() {
	let registered = registered_transfer(MAX_ATTEMPTS);

	let prepared = prepare_one(&registered, holding(&registered, held_nft()));

	assert_eq!(prepared, Some(give_up(TransferFailure::Other)));
}

/// Without a session nothing can be signed, so the transfer waits like any
/// other, and its wait limit still frees the item if the user never returns.
#[test]
fn without_a_session_a_transfer_waits_until_its_limit() {
	let waiting = registered_transfer(0);
	let expired = registered_transfer_until(0, current_unix_secs() - 1);
	let signed_out = |registered: &RegisteredTransfer| {
		ScarcityTransferPolicy::new(ScarcityTransferPolicyDeps {
			chain: Arc::new(holding(registered, held_nft())),
			signer: Arc::new(SignedOut),
			imported: ImportedSecretStore::new(Arc::new(MemoryEncryptedStorage::default())),
			extrinsics: transfer_extrinsics(),
			genesis: GENESIS,
			budget: Arc::new(FixedMoveBudget(MoveBudget::new(16))),
		})
	};
	let prepare = |registered: &RegisteredTransfer| {
		let batch = core::slice::from_ref(&registered.deferred);
		block_on(signed_out(registered).prepare(batch))
			.unwrap()
			.remove(&registered.deferred.id)
	};

	assert_eq!(prepare(&waiting), still_waiting());
	assert_eq!(prepare(&expired), Some(give_up(TransferFailure::TimedOut)));
}

/// A cheque's sender may still be minting or moving the NFT, so an import
/// waits for its key to hold one, takes whichever instance it finds, and
/// records it so the oracle can prove the landing.
#[test]
fn an_import_waits_for_its_key_to_fill_and_records_the_instance_it_signed() {
	let import = registered_import_until(current_unix_secs() + 60);

	let empty =
		prepare_import(&import, ScriptedScarcity::default(), storage_with_imported_secret());
	let filled =
		prepare_import(&import, holding(&import, held_nft()), storage_with_imported_secret());

	assert_eq!(empty, waiting_for_source(&import));
	let Some(Preparation::Ready { params: Some(params), .. }) = filled else {
		panic!("built without params: {filled:?}")
	};
	let registered = TransferParams::try_from(&import.deferred.plan.params).unwrap();
	let state_nonce = held_nft().state_nonce;
	let source_revision =
		SourceRevision::Built(InstanceRevision { instance: INSTANCE, state_nonce });
	let expected = TransferParams { source_revision, ..registered };
	assert_eq!(TransferParams::try_from(&params).unwrap(), expected);
}

/// The chain only accepts a transfer signed by the key that holds the NFT,
/// so an import signs with the stored secret of its source key.
#[test]
fn an_import_is_signed_with_the_stored_secret_of_its_key() {
	let import = registered_import_until(current_unix_secs() + 60);
	let metadata = asset_hub_metadata();

	let prepared =
		prepare_import(&import, holding(&import, held_nft()), storage_with_imported_secret());

	let Some(Preparation::Ready { extrinsic: signed, .. }) = prepared else {
		panic!("built: {prepared:?}")
	};
	let bytes = signed.extrinsic.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &*metadata, metadata.types()).unwrap();
	let extensions = decoded.transaction_extension_payload().unwrap();
	let verify = extensions
		.iter()
		.find(|extension| extension.name() == "VerifyMultiSignature")
		.unwrap();
	assert!(bytes[verify.range()].ends_with(&import.source.0));
}

/// A secret that is not stored never will be, so waiting for it would only
/// hold the operation open for an hour.
#[test]
fn an_import_without_a_stored_secret_is_given_up() {
	let import = registered_import_until(current_unix_secs() + 60);
	let nothing_stored = Arc::new(MemoryEncryptedStorage::default());

	let prepared = prepare_import(&import, holding(&import, held_nft()), nothing_stored);

	assert_eq!(prepared, Some(give_up(TransferFailure::Other)));
}

/// A store that failed to answer may answer next time, so the import
/// waits, and its wait limit still ends it.
#[test]
fn an_import_whose_secret_cannot_be_read_waits_until_its_limit() {
	let waiting = registered_import_until(current_unix_secs() + 60);
	let expired = registered_import_until(current_unix_secs() - 1);

	let before_limit =
		prepare_import(&waiting, holding(&waiting, held_nft()), Arc::new(UnreadableStorage));
	let after_limit =
		prepare_import(&expired, holding(&expired, held_nft()), Arc::new(UnreadableStorage));

	assert_eq!(before_limit, still_waiting());
	assert_eq!(after_limit, Some(give_up(TransferFailure::TimedOut)));
}

/// Encrypted storage that fails every read.
struct UnreadableStorage;

#[async_trait::async_trait]
impl EncryptedStorage for UnreadableStorage {
	async fn read_encrypted(
		&self,
		_: &[u8],
	) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, GenericError> {
		Err(GenericError { reason: "the store is locked".into() })
	}

	async fn write_encrypted(&self, _: &[u8], _: &[u8]) -> Result<(), GenericError> {
		Err(GenericError { reason: "the store is locked".into() })
	}

	async fn delete_encrypted(&self, _: &[u8]) -> Result<(), GenericError> {
		Err(GenericError { reason: "the store is locked".into() })
	}
}

/// A signer with no session.
struct SignedOut;

impl ItemSigner for SignedOut {
	fn item_signer(
		&self,
		_: ItemSlot,
	) -> Result<crate::host_internal::extrinsic::Sr25519Signer, AuthorityError> {
		Err(AuthorityError::Disconnected)
	}
}

/// An exhausted NFT moves only through the paid call, so a paid move is
/// built as `transfer_by_holder`, which names the instance it moves.
#[test]
fn a_paid_transfer_is_built_as_transfer_by_holder() {
	let registered = paid_with_claim(registered_transfer(0), DependencyStatus::Success);
	let metadata = asset_hub_metadata();

	let prepared = prepare_one(&registered, holding(&registered, held_after_moves(16)));

	let Some(Preparation::Ready { extrinsic: signed, .. }) = prepared else {
		panic!("built: {prepared:?}")
	};
	let bytes = signed.extrinsic.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &*metadata, metadata.types()).unwrap();
	assert_eq!(decoded.call_name(), "transfer_by_holder");
}

/// The node refuses a fee-less move of an exhausted NFT, so building it
/// would only spend the transfer's attempts.
#[test]
fn a_fee_less_transfer_of_an_exhausted_nft_is_given_up() {
	let registered = registered_transfer(0);

	let exhausted = prepare_one(&registered, holding(&registered, held_after_moves(16)));
	let last_move = prepare_one(&registered, holding(&registered, held_after_moves(15)));

	assert_eq!(exhausted, Some(give_up(TransferFailure::MovesExhausted)));
	std::assert_matches!(last_move, Some(Preparation::Ready { .. }));
}

/// An item key has no PGAS of its own, so a paid move whose claim failed
/// can never pay its fee.
#[test]
fn a_paid_transfer_whose_claim_failed_is_given_up() {
	let registered = paid_with_claim(registered_transfer(0), DependencyStatus::IgnoredFailure);

	let prepared = prepare_one(&registered, holding(&registered, held_after_moves(16)));

	assert_eq!(prepared, Some(give_up(TransferFailure::Unfunded)));
}

/// `transfer_by_holder` clears the key's lock rather than being refused by
/// it, so a lock holds back only a fee-less move.
#[test]
fn a_paid_transfer_from_a_locked_key_is_built() {
	let registered = paid_with_claim(registered_transfer(0), DependencyStatus::Success);
	let mut locked = holding(&registered, held_after_moves(16));
	locked.locked_until.insert(registered.source, NOW + 1);

	let prepared = prepare_one(&registered, locked);

	std::assert_matches!(prepared, Some(Preparation::Ready { .. }));
}

/// A paid attempt that failed at dispatch already cost a fee, so it is not
/// paid again. Refused or expired attempts cost nothing and are rebuilt.
#[test]
fn only_a_paid_attempt_that_failed_at_dispatch_is_not_rebuilt() {
	let fee_less = TransferParams::try_from(&registered_transfer(0).deferred.plan.params).unwrap();
	let paid = TransferParams { mode: TransferMode::Paid, ..fee_less.clone() };

	assert!(!retries(&paid, VerdictFailureKind::DispatchFailed));
	assert!(retries(&paid, VerdictFailureKind::Rejected));
	assert!(retries(&paid, VerdictFailureKind::Expired));
	assert!(retries(&fee_less, VerdictFailureKind::DispatchFailed));
}

/// A transfer registered before the move budget existed keeps building after
/// the update: schema version 20 appends the fee-less mode its params lack.
#[test]
fn a_transfer_stored_before_its_mode_decodes_as_fee_less() {
	let fee_less = TransferParams::try_from(&registered_transfer(0).deferred.plan.params).unwrap();
	let encoded = PolicyParams::from(fee_less.clone()).0;
	let stored_before = &encoded[..encoded.len() - 1];
	let mut connection = rusqlite::Connection::open_in_memory().unwrap();
	crate::store::core_migrations().to_version(&mut connection, 19).unwrap();
	connection
		.execute(
			"INSERT INTO durable_tx (domain, status, policy_params) VALUES ('nft', 'PENDING_SUBMISSION', ?1)",
			[stored_before],
		)
		.unwrap();

	crate::store::core_migrations().to_latest(&mut connection).unwrap();
	let migrated: Vec<u8> = connection
		.query_row("SELECT policy_params FROM durable_tx", [], |row| row.get(0))
		.unwrap();

	assert_eq!(TransferParams::try_from(&PolicyParams(migrated)).unwrap(), fee_less);
}

/// Only registration writes a transfer's params, so params that do not
/// decode can never be built. Waiting on them would keep the transfer
/// pending forever.
#[test]
fn a_transfer_whose_params_do_not_decode_is_given_up() {
	let mut registered = registered_transfer(0);
	registered.deferred.plan.params = PolicyParams(vec![0xff]);

	let prepared = prepare_one(&registered, ScriptedScarcity::default());

	assert_eq!(prepared, Some(give_up(TransferFailure::Other)));
}
