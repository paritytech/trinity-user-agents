use core::time::Duration;

use futures::executor::block_on;
use tempfile::TempDir;

use super::*;
use crate::{
	BackgroundTask, Spawner,
	chain::{ChainHeads, MortalExtrinsic, Node, legacy_requests, method_count, serve},
	chain_runtime::Hold,
	durable::{
		model::{DomainId, DurableTxId, Verdict, VerdictStatus},
		oracle::Unobservable,
		testing::{FakeChain, GENESIS, ServesTestDomains, extrinsic, insert, open_db},
	},
	test_support::wait_until,
};

/// Genesis hash of a second chain a fixture's domain lives on.
const OTHER_GENESIS: H256 = H256([0xcd; 32]);

fn domain() -> DomainId {
	DomainId::new("test")
}

fn domain_elsewhere() -> DomainId {
	DomainId::new("elsewhere")
}

/// A keeper running over a ledger and a chain finalized at block 100, with
/// one domain on each of two chains.
struct Fixture {
	_dir: TempDir,
	db: Db,
	chain: Arc<FakeChain>,
	keeper: Arc<BlockKeeper>,
	_keeping: BackgroundTask,
}

fn fixture() -> Fixture {
	let (dir, db) = open_db();
	let chain = FakeChain::new(100, 100);
	let registry = DurableRegistry::new().serving(domain(), Arc::new(Unobservable)).serving_on(
		domain_elsewhere(),
		OTHER_GENESIS,
		Arc::new(Unobservable),
	);
	let (keeper, guard_drops) = BlockKeeper::new(db.clone(), Arc::new(registry), chain.clone());
	let keeping = Spawner::for_test().create_task(keeper.clone().run(guard_drops));
	Fixture { _dir: dir, db, chain, keeper, _keeping: keeping }
}

/// A hold open from block `opened_at`, with the floor `from`.
fn open(from: Option<u64>, opened_at: u64) -> Hold {
	Hold { from, until: None, opened_at: Some(opened_at) }
}

/// A hold over the blocks `from..=until`.
fn closed(from: u64, until: u64) -> Hold {
	Hold { from: Some(from), until: Some(until), opened_at: None }
}

impl Fixture {
	/// A row awaiting a verdict, born at `birth` with a period of 64.
	fn awaiting(&self, tag: u8, birth: u64) -> (DurableTxId, MortalExtrinsic) {
		let attempt = extrinsic(tag, birth, 64);
		(insert(&self.db, &domain(), attempt.clone()), attempt)
	}

	/// Writes `verdict` onto row `id`, as a pass or a watch does.
	fn decide(&self, id: DurableTxId, verdict: Verdict) {
		let write = self.db.write(move |tx| {
			let observed = dao::entry(tx, id)?.expect("the row has an attempt");
			dao::compare_and_set(tx, &observed, verdict.status.into(), verdict.scanned_to)
		});
		assert!(block_on(write).unwrap(), "the verdict was written");
	}

	fn settle(&self, id: DurableTxId) {
		self.decide(id, VerdictStatus::FinalizedSuccess { at: None }.into());
	}

	fn live(&self) -> Vec<Hold> {
		self.chain.holds().live()
	}

	/// Waits until the chain's holds are exactly `holds`.
	fn wait_for_holds(&self, holds: &[Hold]) {
		wait_until(|| self.live() == holds, "the keeper gives the chain its holds");
	}

	/// Lets the keeper take everything committed so far, so a test can check
	/// that something did not change.
	fn settle_keeper(&self) {
		std::thread::sleep(Duration::from_millis(50));
	}
}

#[test]
fn a_guard_holds_its_chain_open_by_the_time_it_is_returned() {
	let fixture = fixture();
	assert_eq!(fixture.live(), vec![]);

	let guard = block_on(fixture.keeper.guard(GENESIS));

	assert_eq!(fixture.live(), vec![open(None, 100)]);
	assert!(fixture.chain.holds().keeps(100));
	drop(guard);
	fixture.wait_for_holds(&[]);
}

#[test]
fn a_row_awaiting_a_verdict_holds_its_window() {
	let fixture = fixture();

	let (id, _) = fixture.awaiting(1, 100);
	fixture.wait_for_holds(&[closed(100, 164)]);
	fixture.settle(id);

	fixture.wait_for_holds(&[]);
	assert_eq!(fixture.chain.holds().registered, 1);
}

/// The hold reaches from the lowest block any row still has to search to the
/// highest death.
#[test]
fn rows_of_one_chain_share_one_hold_over_all_their_windows() {
	let fixture = fixture();

	let (first, _) = fixture.awaiting(1, 100);
	fixture.awaiting(2, 120);
	fixture.wait_for_holds(&[closed(100, 184)]);
	fixture.settle(first);

	fixture.wait_for_holds(&[closed(120, 184)]);
	assert_eq!(fixture.chain.holds().registered, 1);
}

#[test]
fn a_cursor_that_moves_raises_the_floor() {
	let fixture = fixture();
	let (id, _) = fixture.awaiting(1, 100);
	fixture.wait_for_holds(&[closed(100, 164)]);
	fixture.chain.finalize_to(110);

	fixture.decide(id, Verdict { status: VerdictStatus::Pending, scanned_to: Some(110) });

	fixture.wait_for_holds(&[closed(111, 164)]);
	let holds = fixture.chain.holds();
	assert!(!holds.keeps(110) && holds.registered == 1);
}

/// While a domain builds, its chain stays open whatever the rows say: the
/// birth block it picked is in no row yet.
#[test]
fn a_guard_keeps_the_hold_open_over_the_rows_until_it_is_dropped() {
	let fixture = fixture();
	fixture.awaiting(1, 100);
	fixture.wait_for_holds(&[closed(100, 164)]);
	fixture.chain.finalize_to(105);

	let guard = block_on(fixture.keeper.guard(GENESIS));
	assert_eq!(fixture.live(), vec![open(Some(100), 105)]);
	fixture.awaiting(2, 105);
	fixture.settle_keeper();
	assert_eq!(fixture.live(), vec![open(Some(100), 105)]);
	drop(guard);

	fixture.wait_for_holds(&[closed(100, 169)]);
}

/// A row settles while another domain is still building. The hold the build
/// needs is neither dropped nor closed, and it closes over what the build
/// committed once its guard is gone.
#[test]
fn a_row_settling_under_a_guard_leaves_the_hold_open() {
	let fixture = fixture();
	let (settling, _) = fixture.awaiting(1, 100);
	fixture.wait_for_holds(&[closed(100, 164)]);
	let guard = block_on(fixture.keeper.guard(GENESIS));

	fixture.settle(settling);
	fixture.wait_for_holds(&[open(None, 100)]);
	fixture.chain.finalize_to(103);
	fixture.awaiting(2, 102);
	drop(guard);

	fixture.wait_for_holds(&[closed(102, 166)]);
	let holds = fixture.chain.holds();
	assert!(holds.keeps(102) && holds.registered == 1);
}

/// Two domains build at once. The first to finish commits a later birth,
/// which must not move the floor above the block the other already picked.
#[test]
fn a_finished_build_does_not_raise_the_floor_under_one_still_running() {
	let fixture = fixture();
	let slow = block_on(fixture.keeper.guard(GENESIS));
	fixture.chain.finalize_to(110);
	let fast = block_on(fixture.keeper.guard(GENESIS));

	fixture.awaiting(1, 110);
	drop(fast);
	fixture.wait_for_holds(&[open(Some(110), 100)]);
	assert_eq!(fixture.live()[0].floor(), Some(100));
	assert!(fixture.chain.holds().keeps(100));
	fixture.awaiting(2, 100);
	drop(slow);

	fixture.wait_for_holds(&[closed(100, 174)]);
}

#[test]
fn each_chain_has_its_own_hold() {
	let fixture = fixture();
	insert(&fixture.db, &domain_elsewhere(), extrinsic(1, 100, 64));
	fixture.wait_for_holds(&[closed(100, 164)]);

	let guard = block_on(fixture.keeper.guard(GENESIS));

	assert_eq!(fixture.live(), vec![closed(100, 164), open(None, 100)]);
	drop(guard);
	fixture.wait_for_holds(&[closed(100, 164)]);
}

/// No pass decides a row whose domain is not registered, so it holds
/// nothing.
#[test]
fn a_row_of_an_unregistered_domain_holds_nothing() {
	let fixture = fixture();

	insert(&fixture.db, &DomainId::new("removed"), extrinsic(1, 100, 64));
	fixture.awaiting(2, 120);

	fixture.wait_for_holds(&[closed(120, 184)]);
}

/// Dropping a hold drops every block it kept, so a ledger that cannot be
/// read must not look like one with no rows.
#[test]
fn a_ledger_that_cannot_be_read_keeps_the_hold() {
	let fixture = fixture();
	fixture.awaiting(1, 100);
	fixture.wait_for_holds(&[closed(100, 164)]);
	let guard = block_on(fixture.keeper.guard(GENESIS));
	assert_eq!(fixture.live(), vec![open(Some(100), 100)]);

	block_on(fixture.db.close()).unwrap();
	drop(guard);
	fixture.settle_keeper();

	assert_eq!(fixture.live(), vec![open(Some(100), 100)]);
	assert_eq!(fixture.chain.holds().registered, 1);
}

#[test]
fn a_hold_the_chain_cannot_register_is_asked_for_again() {
	let fixture = fixture();
	fixture.chain.state().holds_unavailable = true;
	let guard = block_on(fixture.keeper.guard(GENESIS));
	assert_eq!(fixture.live(), vec![]);

	fixture.chain.state().holds_unavailable = false;
	fixture.awaiting(1, 100);

	fixture.wait_for_holds(&[open(Some(100), 100)]);
	drop(guard);
	fixture.wait_for_holds(&[closed(100, 164)]);
}

/// A build takes its guard before anything has read the chain, so its hold
/// is registered on a hub with no follow yet. The hold opens at the first
/// block that follow reports, which is the block the build is then born at,
/// and the hub reads it.
#[test]
fn a_guard_taken_before_the_chain_is_followed_covers_the_birth_block() {
	let (_dir, db) = open_db();
	let mut node = Node::new(3, 5);
	node.fill_block(3, vec![vec![1, 2, 3]], Vec::new());
	let (_node, provider, chain) = serve(node);
	let registry = DurableRegistry::new().serving(domain(), Arc::new(Unobservable));
	let (keeper, _guard_drops) = BlockKeeper::new(db, Arc::new(registry), Arc::new(chain.clone()));

	let _guard = block_on(keeper.guard(GENESIS));
	let birth = block_on(chain.finalized_block(GENESIS)).unwrap();
	let hub = chain.follow_hub(GENESIS).unwrap();
	let scanned = block_on(hub.scanned(birth.hash))
		.unwrap()
		.expect("the hub read the birth block");

	assert_eq!((birth.number, scanned.block), (3, birth));
	assert_eq!(scanned.extrinsics.len(), 1);
	assert_eq!(method_count(&provider, "chainHead_v1_follow"), 1);
	assert_eq!(legacy_requests(&provider), Vec::<String>::new());
}
