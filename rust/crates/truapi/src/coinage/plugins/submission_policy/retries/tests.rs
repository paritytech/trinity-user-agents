use super::*;
use crate::{
	coinage::{
		PrivacyPolicy,
		ledger::{AssetKind, CoinRead},
		registration::RecordAssets,
		testing::{
			NOW, TestWallet, allocate_asset, hold_coin, mint, observe_failed_coin_read,
			present_coin, register_with_status, spend,
		},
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
fn reclaim_limit_after_mint(
	from: u64,
	coin: CoinRead,
	status: &'static str,
	failure: Option<&'static str>,
) -> WaitLimit {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = hold_coin(&wallet.db, 2, coin, NOW - 100);
	register_with_status(&wallet.db, 1, mint(coin), status, failure);
	find_waiting_reclaim_limit(&wallet, from, spend(coin))
}

fn find_waiting_reclaim_limit(wallet: &TestWallet, from: u64, reclaim: RecordAssets) -> WaitLimit {
	let reclaim = register_waiting_reclaim(wallet, reclaim);
	let view = wallet.view();
	let facts = view.registrations().record(reclaim).unwrap();
	find_wait_limit(Retry::AfterMint { from }, facts, &view, clock())
}

fn register_waiting_reclaim(wallet: &TestWallet, reclaim: RecordAssets) -> DurableTxId {
	register_with_status(&wallet.db, 2, reclaim, "PENDING_SUBMISSION", None)
}

/// The mint can still land after the 5 minutes. If they ran meanwhile, the coin
/// would then be left to the payee.
#[test]
fn the_minutes_of_a_reclaim_do_not_run_while_its_mint_is_open() {
	let limit = |status| reclaim_limit_after_mint(NOW - 5_000, CoinRead::Absent, status, None);
	assert_eq!(limit("PENDING_SUBMISSION"), WaitLimit::MintOpen);
	assert_eq!(limit("PENDING"), WaitLimit::MintOpen);
	assert_eq!(limit("PENDING_SUCCESS"), WaitLimit::MintOpen);
}

#[test]
fn a_reclaim_whose_mint_failed_has_no_coin_to_wait_for() {
	let limit = reclaim_limit_after_mint(NOW, CoinRead::Absent, "FAILURE", Some("EXPIRED"));
	assert_eq!(limit, WaitLimit::MintFailed);
}

/// A block first showed the coin 100 seconds ago, and the user asked for it
/// earlier or later.
#[test]
fn the_minutes_of_a_reclaim_start_with_its_coin_or_with_a_later_request() {
	let limit =
		|from| reclaim_limit_after_mint(from, present_coin(2, 0, None), "FINALIZED_SUCCESS", None);
	assert_eq!(limit(NOW - 5_000), WaitLimit::Deadline(NOW - 100 + FIVE_MINUTES));
	assert_eq!(limit(NOW - 40), WaitLimit::Deadline(NOW - 40 + FIVE_MINUTES));
}

/// The payee took the coin before the app read a block that shows it. The mint
/// is final in block 1, so the coin existed 1998 seconds ago, and the reclaim
/// does not wait for it for ever.
#[test]
fn a_reclaim_of_a_coin_no_block_showed_counts_from_the_block_of_its_mint() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = allocate_asset(&wallet.db, AssetKind::Coin, 2);
	observe_failed_coin_read(&wallet.db, coin, NOW - 100);
	register_with_status(&wallet.db, 1, mint(coin), "FINALIZED_SUCCESS", None);
	let reclaim = spend(coin);
	assert_eq!(
		find_waiting_reclaim_limit(&wallet, 0, reclaim),
		WaitLimit::Deadline(NOW - 1_998 + FIVE_MINUTES)
	);
}

/// A coin that an import or a scan found has no known mint.
#[test]
fn the_minutes_of_a_reclaim_start_at_once_without_a_known_mint() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.add_coin(2);
	let reclaim = spend(coin);
	assert_eq!(
		find_waiting_reclaim_limit(&wallet, NOW, reclaim),
		WaitLimit::Deadline(NOW + FIVE_MINUTES)
	);
}

/// The verdict on an attempt is written without a look at the ledger, so the
/// attempt carries when the minutes of its reclaim started.
#[test]
fn an_attempt_of_a_reclaim_stores_when_its_minutes_started() {
	let requested = Retry::AfterMint { from: NOW - 5_000 };
	let stored_after_mint = |status| {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		let coin = wallet.add_coin(2);
		register_with_status(&wallet.db, 1, mint(coin), status, None);
		let reclaim = register_waiting_reclaim(&wallet, spend(coin));
		let view = wallet.view();
		let facts = view.registrations().record(reclaim).unwrap();
		retry_for_attempt(requested, facts, &view, clock())
	};

	let after_the_mint = stored_after_mint("FINALIZED_SUCCESS");
	let while_the_mint_is_open = stored_after_mint("PENDING_SUCCESS");

	assert_eq!(after_the_mint, Retry::AfterMint { from: NOW - 100 });
	assert_eq!(while_the_mint_is_open, Retry::AfterMint { from: NOW });
	let failed = VerdictFailureKind::DispatchFailed;
	assert!(!is_retried(requested, failed, NOW));
	assert!(is_retried(after_the_mint, failed, NOW + 200));
	assert!(!is_retried(after_the_mint, failed, NOW + 201));
}
