use futures::executor::block_on;
use truapi::latest::RetryableFailures;

use super::*;
use crate::{
	durable::{DomainId, DurableTxStatus, GENESIS, SubmissionPlan, Window},
	product_transactions::testing::{Session, SwitchableSigner, offline_asset_hub, wallet_account},
	test_support::{REMARK_HI_CALL, account_id},
};

fn params(max_retries: u8, deadline: Option<u64>) -> ProductCallParams {
	let origin = ProductCallOriginParams::ProductAccount {
		requested: account_id("myapp.dot", 0),
		resolved_at_registration: wallet_account(1),
	};
	ProductCallParams {
		origin,
		call_data: REMARK_HI_CALL.to_vec(),
		max_retries,
		deadline,
		retry_on: RetryableFailures { expired: true, rejected: false },
	}
}

fn waiting_call(attempts: u32, params: ProductCallParams) -> DeferredDurableTx {
	DeferredDurableTx {
		id: DurableTxId(1),
		domain: DomainId::new("product"),
		group: None,
		plan: SubmissionPlan { params: params.into() },
		attempts,
		dependencies: Vec::new(),
	}
}

fn policy_in(session: Session) -> ProductCallPolicy {
	ProductCallPolicy::new(GENESIS, SwitchableSigner::new(session), offline_asset_hub())
}

/// What the policy answers for `call` alone, now.
fn answer(policy: &ProductCallPolicy, call: DeferredDurableTx) -> Option<Preparation> {
	let id = call.id;
	let mut answers = block_on(policy.prepare(&[call])).expect("a batch is always answered");
	answers.remove(&id)
}

/// The answer for a call that waits for its session or its signer.
fn still_waiting() -> Preparation {
	Preparation::Wait(WaitCondition::AskAgain)
}

fn entry() -> DurableTxEntry {
	DurableTxEntry {
		id: DurableTxId(1),
		domain: DomainId::new("product"),
		group: None,
		tx_hash: H256([1; 32]),
		window: Window { birth: 100, period: 64 },
		status: DurableTxStatus::Pending,
		scanned_to: None,
		plan: None,
	}
}

fn retries(failure: VerdictFailureKind) -> bool {
	let policy = policy_in(Session::Wallet(1));
	policy.can_retry(&entry(), &params(4, None).into(), failure)
}

/// A dispatched call already paid its fee and ran, so the product's rules
/// never send it again; the other failures follow the rules.
#[test]
fn a_call_retries_only_the_failures_its_rules_name() {
	let decisions = [
		VerdictFailureKind::Expired,
		VerdictFailureKind::Rejected,
		VerdictFailureKind::DispatchFailed,
	]
	.map(retries);

	assert_eq!(decisions, [true, false, false]);
}

/// The first attempt and every retry up to the product's maximum are built.
#[test]
fn the_last_retry_is_built() {
	let policy = policy_in(Session::Wallet(1));

	let answer = answer(&policy, waiting_call(2, params(2, None)));

	std::assert_matches!(answer, Some(Preparation::Ready { params: None, .. }));
}

/// A call never takes more attempts than the product allowed.
#[test]
fn a_call_past_its_retries_gives_up() {
	let policy = policy_in(Session::Wallet(1));

	assert_eq!(
		answer(&policy, waiting_call(3, params(2, None))),
		Some(Preparation::GiveUp(GiveUpReason::default()))
	);
}

/// The host builds no attempt after the product's deadline.
#[test]
fn a_call_past_its_deadline_gives_up() {
	let policy = policy_in(Session::Wallet(1));
	let deadline = crate::unix_time::current_unix_millis() - 1;

	assert_eq!(
		answer(&policy, waiting_call(1, params(4, Some(deadline)))),
		Some(Preparation::GiveUp(GiveUpReason::default()))
	);
}

/// The engine starts before the session does, so a call still waiting at
/// startup must survive until the wallet signs in.
#[test]
fn a_call_without_a_session_waits() {
	let policy = policy_in(Session::SignedOut);

	assert_eq!(answer(&policy, waiting_call(1, params(4, None))), Some(still_waiting()));
}

/// Another wallet's product account never signs a call the user confirmed
/// for the first one.
#[test]
fn a_call_after_a_wallet_switch_gives_up() {
	let policy = policy_in(Session::Wallet(2));

	assert_eq!(
		answer(&policy, waiting_call(1, params(4, None))),
		Some(Preparation::GiveUp(GiveUpReason::default()))
	);
}

/// A signing host that is gone can come back with the next process, so the
/// call waits.
#[test]
fn a_call_without_its_signer_waits() {
	let policy = policy_in(Session::Dropped);

	assert_eq!(answer(&policy, waiting_call(1, params(4, None))), Some(still_waiting()));
}

/// A call that stopped decoding, such as after a runtime upgrade, can never
/// be built.
#[test]
fn a_call_that_no_longer_decodes_gives_up() {
	let policy = policy_in(Session::Wallet(1));
	let undecodable = ProductCallParams { call_data: vec![0xff, 0x00], ..params(4, None) };

	assert_eq!(
		answer(&policy, waiting_call(1, undecodable)),
		Some(Preparation::GiveUp(GiveUpReason::default()))
	);
}
