use std::sync::Arc;

use futures::{StreamExt, executor::block_on};
use subxt::tx::{TransactionInvalid, ValidationResult};
use tempfile::TempDir;
use truapi::latest::{
	HonourAction, HonourDirection, HonourFailure, HostHonourStatusSubscribeItem as Status,
};

use super::{HonourLedger, HonourRecord, RegisterError, with_honour};
use crate::{
	ProductId,
	chain::{DispatchOutcome, WatchEvent},
	durable::{DurableRegistry, FakeChain, GENESIS, block_hash, engine_with, extrinsic},
	runtime::honour::Reservation,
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
		let mut statuses = self.ledger.observe(&ProductId::for_test(product), &[subject; 32]);
		block_on(statuses.next()).unwrap().unwrap()
	}

	fn wait_for(&self, product: &str, subject: u8, status: Status) {
		wait_until(|| self.status(product, subject) == status, "the vote reaches its status");
	}

	/// Includes the last submitted extrinsic at block 125 and reports it on
	/// `events` as `event` builds from that block.
	fn include(
		&self,
		events: &futures::channel::mpsc::UnboundedSender<WatchEvent>,
		event: fn(subxt::utils::H256) -> WatchEvent,
	) {
		wait_until(|| !self.chain.state().submitted.is_empty(), "the vote is submitted");
		let submitted = self.chain.state().submitted.last().unwrap().hash();
		self.chain.include(125, submitted, DispatchOutcome::Succeeded);
		events.unbounded_send(event(block_hash(125))).unwrap();
	}
}

/// A product finds its vote again by the subject alone, after a crash too,
/// and follows it to finality.
#[test]
fn a_vote_reports_its_status_until_it_is_finalized() {
	let harness = Harness::new();
	assert_eq!(harness.status("game.dot", 1), Status::None);
	let events = harness.chain.script_watch();

	harness.register("game.dot", 0, 1, 1).unwrap();
	harness.wait_for("game.dot", 1, Status::Pending { action: VOTE });
	harness.include(&events, WatchEvent::InBestBlock);
	harness.wait_for("game.dot", 1, Status::InBlock { action: VOTE });
	harness.include(&events, WatchEvent::InFinalizedBlock);

	harness.wait_for("game.dot", 1, Status::Done { action: VOTE });
}

/// A status reports only what the asking product started.
#[test]
fn a_vote_shows_only_to_the_product_that_started_it() {
	let harness = Harness::new();

	harness.register("game.dot", 0, 1, 1).unwrap();

	assert_eq!(harness.status("game.dot", 1), Status::Pending { action: VOTE });
	assert_eq!(harness.status("other.dot", 1), Status::None);
	assert_eq!(harness.status("game.dot", 2), Status::None);
}

/// The chain rejects the second transaction through one point or on one
/// subject after the user confirmed it, so the ledger refuses it first.
#[test]
fn a_vote_on_a_point_or_subject_in_progress_is_refused() {
	let harness = Harness::new();
	harness.register("game.dot", 0, 1, 1).unwrap();

	assert!(matches!(harness.register("other.dot", 5, 1, 2), Err(RegisterError::InProgress)));
	assert!(matches!(harness.register("other.dot", 0, 6, 3), Err(RegisterError::InProgress)));
	assert!(harness.register("other.dot", 5, 6, 4).is_ok());
	assert_eq!(
		block_on(harness.ledger.in_progress()).unwrap(),
		[
			Reservation { point_alias: [0; 32], subject_alias: [1; 32] },
			Reservation { point_alias: [5; 32], subject_alias: [6; 32] },
		],
	);
}

/// A vote the node refused can never land, so it frees its point and
/// subject for the next one.
#[test]
fn a_refused_vote_fails_and_no_longer_holds_its_point() {
	let harness = Harness::new();
	harness.chain.state().validation = Ok(ValidationResult::Invalid(TransactionInvalid::Stale));

	harness.register("game.dot", 0, 1, 1).unwrap();

	let failed = Status::Failed { action: VOTE, reason: HonourFailure::Rejected };
	harness.wait_for("game.dot", 1, failed);
	assert_eq!(block_on(harness.ledger.in_progress()).unwrap(), []);
	assert!(harness.register("game.dot", 0, 1, 2).is_ok());
}
