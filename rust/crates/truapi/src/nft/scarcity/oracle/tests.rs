use futures::executor::block_on;
use subxt::utils::H256;

use super::*;
use crate::{
	durable::{DomainId, DurableTxStatus, SubmissionPlan, Window},
	nft::{
		ItemSlot, PurseId, TEST_INSTALLATION,
		keys::ItemIndex,
		scarcity::{
			chain::{KeyLocks, TransferContext},
			transfer_params::{SourceRevision, TransferMode, TransferSigner},
		},
	},
};

const FINALIZED: HashAndNumber = HashAndNumber { hash: H256([0x0f; 32]), number: 130 };
const BEST: HashAndNumber = HashAndNumber { hash: H256([0x0b; 32]), number: 140 };
const SOURCE: ItemKey = ItemKey([0x05; 32]);
const DESTINATION: ItemKey = ItemKey([0x08; 32]);
const INSTANCE: u64 = 330;
/// The revision the transfer's attempt signed.
const SIGNED: u64 = 7;

/// What [`DESTINATION`] holds at each head.
struct DestinationHolds {
	at_finalized: Option<ScarcityNft>,
	at_best: Option<ScarcityNft>,
}

#[async_trait::async_trait]
impl ScarcityChain for DestinationHolds {
	async fn nfts_at(
		&self,
		at: H256,
		keys: &[ItemKey],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		let held = if at == FINALIZED.hash { self.at_finalized } else { self.at_best };
		Ok(keys.iter().map(|key| held.filter(|_| *key == DESTINATION)).collect())
	}

	async fn instances_at(
		&self,
		_: H256,
		instances: &[u64],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		Ok(vec![None; instances.len()])
	}

	async fn locks_at(&self, _: H256, _: &[ItemKey]) -> Result<KeyLocks, StorageWatchError> {
		unreachable!("the oracle only reads what destinations hold")
	}

	async fn transfer_context(&self) -> Result<TransferContext, StorageWatchError> {
		unreachable!("the oracle only reads what destinations hold")
	}
}

/// Where [`INSTANCE`] stands at the finalized head, at whichever key holds
/// it. No destination holds anything.
struct InstanceStands {
	at_finalized: Option<ScarcityNft>,
}

#[async_trait::async_trait]
impl ScarcityChain for InstanceStands {
	async fn nfts_at(
		&self,
		_: H256,
		keys: &[ItemKey],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		Ok(vec![None; keys.len()])
	}

	async fn instances_at(
		&self,
		at: H256,
		instances: &[u64],
	) -> Result<Vec<Option<ScarcityNft>>, StorageWatchError> {
		let stands = self.at_finalized.filter(|_| at == FINALIZED.hash);
		Ok(instances
			.iter()
			.map(|instance| stands.filter(|nft| nft.instance == *instance))
			.collect())
	}

	async fn locks_at(&self, _: H256, _: &[ItemKey]) -> Result<KeyLocks, StorageWatchError> {
		unreachable!("the oracle reads no locks")
	}

	async fn transfer_context(&self) -> Result<TransferContext, StorageWatchError> {
		unreachable!("the oracle reads no transfer context")
	}
}

/// [`INSTANCE`] at `state_nonce` after `moves` moves.
fn instance_at(state_nonce: u64, moves: u16) -> ScarcityNft {
	ScarcityNft {
		instance: INSTANCE,
		collection: 1,
		item: 1,
		minted_at: 0,
		last_moved: 0,
		state_nonce,
		moves,
	}
}

/// The instance as a landed transfer leaves it.
fn landed() -> Option<ScarcityNft> {
	Some(instance_at(SIGNED + 1, 1))
}

/// A transfer of [`INSTANCE`] to [`DESTINATION`] whose attempt signed
/// `signed_state_nonce`, or none was built yet.
fn transfer_entry(signed_state_nonce: Option<u64>) -> DurableTxEntry {
	let source_revision = signed_state_nonce.map_or(SourceRevision::Unknown, |state_nonce| {
		SourceRevision::Built(InstanceRevision { instance: INSTANCE, state_nonce })
	});
	let params = TransferParams {
		source: SOURCE,
		signer: TransferSigner::Derived(ItemSlot {
			purse: PurseId(0),
			installation: TEST_INSTALLATION,
			index: ItemIndex(0),
		}),
		destination: DESTINATION,
		source_revision,
		give_up_after: 0,
		mode: TransferMode::FeeLess,
	};
	DurableTxEntry {
		id: DurableTxId(1),
		domain: DomainId::new("nft"),
		group: None,
		tx_hash: H256([0x01; 32]),
		window: Window { birth: FINALIZED.number, period: 64 },
		status: DurableTxStatus::Pending,
		scanned_to: None,
		plan: Some(SubmissionPlan { params: params.into() }),
	}
}

/// Whether `entry` is proven at the finalized head and at the best head.
fn proven_at_both_heads(entry: DurableTxEntry, holds: DestinationHolds) -> (bool, bool) {
	let oracle = ScarcityTransferOracle::new(Arc::new(holds));
	let heads = Heads { finalized: FINALIZED, best: BEST };
	let scope = block_on(oracle.open_pass(core::slice::from_ref(&entry), &heads)).unwrap();
	let at_finalized = scope.proven_completed(&entry, HeadKind::Finalized);
	(at_finalized, scope.proven_completed(&entry, HeadKind::Best))
}

/// A destination need not be fresh: its revision proves the transfer, so
/// a transfer to an outside key is decided at the best head too.
#[test]
fn a_transfer_is_proven_at_each_head_where_the_destination_holds_the_next_revision() {
	let landed_at_best = DestinationHolds { at_finalized: None, at_best: landed() };
	let finalized = DestinationHolds { at_finalized: landed(), at_best: landed() };

	assert_eq!(proven_at_both_heads(transfer_entry(Some(SIGNED)), landed_at_best), (false, true));
	assert_eq!(proven_at_both_heads(transfer_entry(Some(SIGNED)), finalized), (true, true));
}

/// The destination may have held the instance before, or got it back after
/// it moved on: any revision but the next one proves nothing.
#[test]
fn the_instance_at_another_revision_proves_nothing() {
	let held_before = Some(instance_at(SIGNED, 1));
	let moved_on_and_back = Some(instance_at(SIGNED + 3, 4));

	for held in [held_before, moved_on_and_back] {
		let holds = DestinationHolds { at_finalized: held, at_best: held };
		assert_eq!(proven_at_both_heads(transfer_entry(Some(SIGNED)), holds), (false, false));
	}
}

/// A paid move resets the moves to 0 where it lands, and it must still be
/// proven once a restart lost its watch.
#[test]
fn a_landing_with_its_moves_reset_is_proven() {
	let paid = Some(instance_at(SIGNED + 1, 0));
	let holds = DestinationHolds { at_finalized: paid, at_best: paid };

	assert_eq!(proven_at_both_heads(transfer_entry(Some(SIGNED)), holds), (true, true));
}

/// Until an attempt is built there is no revision to check against.
#[test]
fn a_transfer_never_built_proves_nothing() {
	let holds = DestinationHolds { at_finalized: landed(), at_best: landed() };

	assert_eq!(proven_at_both_heads(transfer_entry(None), holds), (false, false));
}

/// `entry` as a paid move, which signs no revision.
fn as_paid(entry: DurableTxEntry) -> DurableTxEntry {
	let plan = entry.plan.as_ref().expect("a transfer entry has a plan");
	let params = TransferParams::try_from(&plan.params).expect("transfer params decode");
	let paid = TransferParams { mode: TransferMode::Paid, ..params };
	DurableTxEntry { plan: Some(SubmissionPlan { params: paid.into() }), ..entry }
}

/// Whether the oracle proves at `head` that no later block can include
/// `entry`, while [`INSTANCE`] stands as `stands` says at the finalized head.
fn proven_unincludable_at(entry: DurableTxEntry, stands: InstanceStands, head: HeadKind) -> bool {
	let oracle = ScarcityTransferOracle::new(Arc::new(stands));
	let heads = Heads { finalized: FINALIZED, best: BEST };
	let scope = block_on(oracle.open_pass(core::slice::from_ref(&entry), &heads)).unwrap();
	scope.proven_unincludable(&entry, head)
}

/// Someone else moved the instance on at the revision the attempt signed,
/// so the pallet refuses the attempt in any later block.
#[test]
fn a_fee_less_attempt_whose_instance_moved_on_at_finalized_is_unincludable() {
	let stands = InstanceStands { at_finalized: Some(instance_at(SIGNED + 1, 1)) };

	let proven = proven_unincludable_at(transfer_entry(Some(SIGNED)), stands, HeadKind::Finalized);

	assert!(proven, "a fee-less attempt is only valid at the revision it signed");
}

/// The instance still stands at the signed revision, so the attempt can
/// still land.
#[test]
fn a_fee_less_attempt_at_its_revision_is_still_includable() {
	let stands = InstanceStands { at_finalized: Some(instance_at(SIGNED, 1)) };

	let proven = proven_unincludable_at(transfer_entry(Some(SIGNED)), stands, HeadKind::Finalized);

	assert!(!proven, "the instance still stands at the revision the attempt signed");
}

/// A paid move names no revision, so a newer revision does not stop a
/// later block from including it.
#[test]
fn a_paid_attempt_proves_nothing_about_inclusion() {
	let stands = InstanceStands { at_finalized: Some(instance_at(SIGNED + 1, 1)) };
	let paid = as_paid(transfer_entry(Some(SIGNED)));

	let proven = proven_unincludable_at(paid, stands, HeadKind::Finalized);

	assert!(!proven, "a paid attempt signs no revision");
}

/// A move seen only at the best head can be undone by a reorg, so it proves
/// nothing about later blocks.
#[test]
fn nothing_is_proven_unincludable_at_the_best_head() {
	let stands = InstanceStands { at_finalized: Some(instance_at(SIGNED + 1, 1)) };

	let proven = proven_unincludable_at(transfer_entry(Some(SIGNED)), stands, HeadKind::Best);

	assert!(!proven, "only finalized state can rule out later blocks");
}
