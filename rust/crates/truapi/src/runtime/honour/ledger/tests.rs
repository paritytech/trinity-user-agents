use std::sync::Arc;

use futures::executor::block_on;
use subxt::tx::{TransactionInvalid, ValidationResult};
use tempfile::TempDir;
use truapi::latest::{
	HonourAction, HonourDirection, HonourFailure, HostHonourStatusSubscribeItem as Status,
};

use super::{HonourLedger, HonourRecord, RegisterError, with_honour};
use crate::{
	ProductId,
	chain::{DispatchOutcome, WatchEvent},
	durable::{DurableRegistry, FakeChain, GENESIS, block_hash, engine_on, engine_with, extrinsic},
	runtime::honour::Reservation,
	store::open_temporary_core_db,
	test_support::wait_until,
};

const VOTE: HonourAction = HonourAction::Vote(HonourDirection::Up);

struct Harness {
	_dir: TempDir,
	chain: Arc<FakeChain>,
	ledger: HonourLedger,
}

impl Harness {
	fn new() -> Self {
		let chain = FakeChain::new(120, 130);
		let (dir, engine, _timer) =
			engine_with(&chain, with_honour(DurableRegistry::new(), GENESIS));
		Self { _dir: dir, chain, ledger: HonourLedger::new(engine) }
	}

	/// Registers a vote of `product` with point and subject aliases filled
	/// with `point` and `subject`, as an extrinsic tagged `tag`.
	fn register(
		&self,
		product: &str,
		point: u8,
		subject: u8,
		tag: u8,
	) -> Result<(), RegisterError> {
		let record =
			HonourRecord { action: VOTE, point_alias: [point; 32], subject_alias: [subject; 32] };
		block_on(self.ledger.register(
			&ProductId::for_test(product),
			record,
			extrinsic(tag, 120, 64),
		))
	}

	fn status(&self, product: &str, subject: u8) -> Status {
		block_on(self.ledger.read_status(&ProductId::for_test(product), &[subject; 32])).unwrap()
	}

	fn wait_for(&self, product: &str, subject: u8, status: Status) {
		wait_until(|| self.status(product, subject) == status, "the vote has the expected status");
	}

	/// Includes the last submitted extrinsic at block 125 with `outcome` and
	/// reports it on `events` as `event` builds from that block.
	fn include(
		&self,
		events: &futures::channel::mpsc::UnboundedSender<WatchEvent>,
		outcome: DispatchOutcome,
		event: fn(subxt::utils::H256) -> WatchEvent,
	) {
		wait_until(|| !self.chain.state().submitted.is_empty(), "the vote is submitted");
		let submitted = self.chain.state().submitted.last().unwrap().hash();
		self.chain.include(125, submitted, outcome);
		events.unbounded_send(event(block_hash(125))).unwrap();
	}
}

/// A product finds its vote by the subject alone and follows it to
/// finality, with the block that includes it. A block that the chain
/// retracts moves it back to `Pending`.
#[test]
fn vote_status_through_finality() {
	let harness = Harness::new();
	assert_eq!(harness.status("game.dot", 1), Status::None);
	let events = harness.chain.script_watch();

	harness.register("game.dot", 0, 1, 1).unwrap();
	harness.wait_for("game.dot", 1, Status::Pending { action: VOTE });
	harness.include(&events, DispatchOutcome::Succeeded, WatchEvent::InBestBlock);
	harness.wait_for("game.dot", 1, in_block_125());
	events.unbounded_send(WatchEvent::NoLongerInBestBlock).unwrap();
	harness.wait_for("game.dot", 1, Status::Pending { action: VOTE });
	harness.include(&events, DispatchOutcome::Succeeded, WatchEvent::InBestBlock);
	harness.wait_for("game.dot", 1, in_block_125());
	harness.include(&events, DispatchOutcome::Succeeded, WatchEvent::InFinalizedBlock);

	harness.wait_for("game.dot", 1, Status::Done { action: VOTE });
}

fn in_block_125() -> Status {
	Status::InBlock { action: VOTE, block_hash: block_hash(125).0, block_number: 125 }
}

/// The ledger lives in the core database, so a vote registered before a
/// crash has the same status and point after the host starts again.
#[test]
fn vote_status_and_point_after_restart() {
	let (_dir, db) = open_temporary_core_db();
	let product = ProductId::for_test("game.dot");
	let record = HonourRecord { action: VOTE, point_alias: [0; 32], subject_alias: [1; 32] };
	let before =
		HonourLedger::new(engine_on(db.clone(), with_honour(DurableRegistry::new(), GENESIS)));
	block_on(before.register(&product, record, extrinsic(1, 120, 64))).unwrap();
	drop(before);

	let after = HonourLedger::new(engine_on(db, with_honour(DurableRegistry::new(), GENESIS)));

	assert_eq!(
		block_on(after.read_status(&product, &[1; 32])).unwrap(),
		Status::Pending { action: VOTE }
	);
	assert_eq!(
		block_on(after.read_in_progress()).unwrap(),
		[Reservation { point_alias: [0; 32], subject_alias: [1; 32] }],
	);
}

/// A status reports only what the asking product started.
#[test]
fn vote_status_per_product() {
	let harness = Harness::new();

	harness.register("game.dot", 0, 1, 1).unwrap();

	assert_eq!(harness.status("game.dot", 1), Status::Pending { action: VOTE });
	assert_eq!(harness.status("other.dot", 1), Status::None);
	assert_eq!(harness.status("game.dot", 2), Status::None);
}

/// The chain rejects the second transaction through one point or on one
/// subject after the user confirmed it, so the ledger rejects it first.
#[test]
fn registration_conflict_on_point_or_subject() {
	let harness = Harness::new();
	harness.register("game.dot", 0, 1, 1).unwrap();

	assert!(matches!(harness.register("other.dot", 5, 1, 2), Err(RegisterError::InProgress)));
	assert!(matches!(harness.register("other.dot", 0, 6, 3), Err(RegisterError::InProgress)));
	assert!(harness.register("other.dot", 5, 6, 4).is_ok());
	assert_eq!(
		block_on(harness.ledger.read_in_progress()).unwrap(),
		[
			Reservation { point_alias: [0; 32], subject_alias: [1; 32] },
			Reservation { point_alias: [5; 32], subject_alias: [6; 32] },
		],
	);
}

/// A vote the node rejected is never included, so it frees its point and
/// subject for the next one.
#[test]
fn rejected_vote_failure_and_point_release() {
	let harness = Harness::new();
	harness.chain.state().validation = Ok(ValidationResult::Invalid(TransactionInvalid::Stale));

	harness.register("game.dot", 0, 1, 1).unwrap();

	let failed = Status::Failed { action: VOTE, reason: HonourFailure::Rejected };
	harness.wait_for("game.dot", 1, failed);
	assert_eq!(block_on(harness.ledger.read_in_progress()).unwrap(), []);
	assert!(harness.register("game.dot", 0, 1, 2).is_ok());
}

/// A vote that fails in its block, as when its point froze on chain after
/// the sheet, frees its point and subject.
#[test]
fn dispatch_failed_vote_status() {
	let harness = Harness::new();
	let events = harness.chain.script_watch();
	harness.register("game.dot", 0, 1, 1).unwrap();

	let outcome = DispatchOutcome::Failed("Honour.PointFrozen".to_owned());
	harness.include(&events, outcome, WatchEvent::InFinalizedBlock);

	let failed = Status::Failed { action: VOTE, reason: HonourFailure::DispatchFailed };
	harness.wait_for("game.dot", 1, failed);
	assert_eq!(block_on(harness.ledger.read_in_progress()).unwrap(), []);
}
