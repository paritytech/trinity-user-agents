use super::*;
use crate::{
	coinage::{
		PrivacyPolicy, PurseId,
		ledger::{AssetKind, CoinRead, ReadOutcome},
		registration::RecordAssets,
		testing::{NOW, TestWallet, coin_read, register_with_status},
	},
	durable::DurableTxId,
};

const FIVE_MINUTES: u64 = 300;

/// A failure that would repeat on the same inputs must end once the
/// deadline has passed, or the record is built again without end; an expiry
/// says nothing about the inputs, so it is built again while they last.
#[test]
fn past_its_deadline_a_record_is_built_again_only_after_an_expiry() {
	let retried = |failure, now| is_retried(Retry::Until(NOW), failure, now);
	assert!(retried(VerdictFailureKind::DispatchFailed, NOW));
	assert!(retried(VerdictFailureKind::Rejected, NOW));
	assert!(!retried(VerdictFailureKind::DispatchFailed, NOW + 1));
	assert!(!retried(VerdictFailureKind::Rejected, NOW + 1));
	assert!(retried(VerdictFailureKind::Expired, NOW + 1));
}

/// The deadline of a rescue is days away. One that fails on chain each time
/// would use up the free tokens of every day until then.
#[test]
fn a_failed_dispatch_ends_a_rescue_before_its_deadline() {
	let retried = |failure| is_retried(Retry::UntilDispatched(NOW + 100), failure, NOW);
	assert!(!retried(VerdictFailureKind::DispatchFailed));
	assert!(retried(VerdictFailureKind::Rejected));
	assert!(retried(VerdictFailureKind::Expired));
}

#[test]
fn a_record_that_never_retries_is_not_built_again_after_an_expiry() {
	assert!(!is_retried(Retry::Never, VerdictFailureKind::Expired, NOW));
}

/// The clock of a wallet whose finalized block is 1000.
fn clock() -> ChainClock {
	ChainClock { now: NOW, finalized: 1_000, block_time: Duration::from_secs(2) }
}

/// A reclaim, requested at `from`, of a coin whose mint has `status`. `coin` is
/// what a block showed 100 seconds before [`NOW`].
fn reclaim_term_after_mint(
	from: u64,
	coin: ReadOutcome,
	status: &'static str,
	failure: Option<&'static str>,
) -> Term {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.hold(PurseId::MAIN, AssetKind::Coin, 2, coin);
	let mint = RecordAssets { inputs: Vec::new(), outputs: vec![coin] };
	register_with_status(&wallet.db, 1, mint, status, failure);
	waiting_reclaim_term(&wallet, from, RecordAssets { inputs: vec![coin], outputs: Vec::new() })
}

fn waiting_reclaim_term(wallet: &TestWallet, from: u64, reclaim: RecordAssets) -> Term {
	let reclaim: DurableTxId =
		register_with_status(&wallet.db, 2, reclaim, "PENDING_SUBMISSION", None);
	let view = wallet.view();
	let facts = view.registrations().record(reclaim).unwrap();
	waiting_term(Retry::AfterMint { from }, facts, &view, clock())
}

fn absent() -> ReadOutcome {
	ReadOutcome::Coin(CoinRead::Absent)
}

/// The mint can still land after the 5 minutes. If they ran meanwhile, the coin
/// would then be left to the payee.
#[test]
fn the_minutes_of_a_reclaim_do_not_run_while_its_mint_is_open() {
	let term = |status| reclaim_term_after_mint(NOW - 5_000, absent(), status, None);
	assert_eq!(term("PENDING_SUBMISSION"), Term::NotStarted);
	assert_eq!(term("PENDING"), Term::NotStarted);
	assert_eq!(term("PENDING_SUCCESS"), Term::NotStarted);
}

#[test]
fn a_reclaim_whose_mint_failed_has_no_coin_to_wait_for() {
	let term = reclaim_term_after_mint(NOW, absent(), "FAILURE", Some("EXPIRED"));
	assert_eq!(term, Term::MintFailed);
}

/// A block first showed the coin 100 seconds ago, and the user asked for it
/// earlier or later.
#[test]
fn the_minutes_of_a_reclaim_start_with_its_coin_or_with_a_later_request() {
	let term = |from| reclaim_term_after_mint(from, coin_read(2), "FINALIZED_SUCCESS", None);
	assert_eq!(term(NOW - 5_000), Term::Until(NOW - 100 + FIVE_MINUTES));
	assert_eq!(term(NOW - 40), Term::Until(NOW - 40 + FIVE_MINUTES));
}

/// The payee took the coin before the app read a block that shows it. The mint
/// is final in block 1, so the coin existed 1998 seconds ago, and the reclaim
/// does not wait for it for ever.
#[test]
fn a_reclaim_of_a_coin_no_block_showed_counts_from_the_block_of_its_mint() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.hold(PurseId::MAIN, AssetKind::Coin, 2, ReadOutcome::Failed);
	let mint = RecordAssets { inputs: Vec::new(), outputs: vec![coin] };
	register_with_status(&wallet.db, 1, mint, "FINALIZED_SUCCESS", None);
	let reclaim = RecordAssets { inputs: vec![coin], outputs: Vec::new() };
	assert_eq!(waiting_reclaim_term(&wallet, 0, reclaim), Term::Until(NOW - 1_998 + FIVE_MINUTES));
}

/// A coin that an import or a scan found has no known mint.
#[test]
fn the_minutes_of_a_reclaim_start_at_once_without_a_known_mint() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.coin(2);
	let reclaim = RecordAssets { inputs: vec![coin], outputs: Vec::new() };
	assert_eq!(waiting_reclaim_term(&wallet, NOW, reclaim), Term::Until(NOW + FIVE_MINUTES));
}

/// The verdict on an attempt is written without a look at the ledger, so the
/// attempt carries when the minutes of its reclaim started.
#[test]
fn an_attempt_of_a_reclaim_stores_when_its_minutes_started() {
	let requested = Retry::AfterMint { from: NOW - 5_000 };
	let started = Term::Until(NOW - 100 + FIVE_MINUTES);

	let after_the_mint = retry_for_attempt(requested, started, NOW);
	let while_the_mint_is_open = retry_for_attempt(requested, Term::NotStarted, NOW);

	assert_eq!(after_the_mint, Retry::AfterMint { from: NOW - 100 });
	assert_eq!(while_the_mint_is_open, Retry::AfterMint { from: NOW });
	let failed = VerdictFailureKind::DispatchFailed;
	assert!(!is_retried(requested, failed, NOW));
	assert!(is_retried(after_the_mint, failed, NOW + 200));
	assert!(!is_retried(after_the_mint, failed, NOW + 201));
}
