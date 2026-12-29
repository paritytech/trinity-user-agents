use std::sync::Arc;

use futures::{StreamExt, executor::block_on};
use subxt::{
	tx::{TransactionInvalid, ValidationResult},
	utils::H256,
};
use tempfile::TempDir;
use truapi::latest::{
	DurableGroup, DurableTransactionName, DurableTransactionState, DurableTransactionStatus,
	HostCreateAndSubmitTransactionError, HostCreateAndSubmitTransactionRequest,
	HostDurableGroupError, HostSubmitTransactionError, HostSubmitTransactionRequest, RetryRules,
	RetryableFailures, TransactionOrigin,
};

use super::{
	group::ProductTransactionGroupId,
	service::PreparedCall,
	testing::{Session, SwitchableSigner, offline_asset_hub, wallet_signer},
	*,
};
use crate::{
	ProductId,
	chain::{DecodedCall, MortalExtrinsic},
	durable::{DurableRegistry, FakeChain, GENESIS, engine_on_chain},
	store::{Db, open_temporary_core_db},
	test_support::{REMARK_HI_CALL, account_id, wait_until},
};

mod live;

const PEOPLE: H256 = H256([0xcd; 32]);

struct Harness {
	_dir: TempDir,
	db: Db,
	signer: Arc<SwitchableSigner>,
	transactions: ProductTransactions,
}

impl Harness {
	fn new() -> Self {
		Self::on_chain(FakeChain::new(130, 140))
	}

	fn on_chain(chain: Arc<FakeChain>) -> Self {
		let (dir, db) = open_temporary_core_db();
		let signer = SwitchableSigner::new(Session::Wallet(1));
		let extrinsics = offline_asset_hub();
		let domains = ProductDomains { asset_hub: GENESIS, people: PEOPLE };
		let registry = with_product_transactions(
			DurableRegistry::new(),
			&domains,
			signer.clone(),
			extrinsics.clone(),
		);
		let engine = engine_on_chain(chain.clone(), db.clone(), registry);
		let deps = ProductTransactionsDeps {
			db: db.clone(),
			engine,
			domains,
			signer: signer.clone(),
			extrinsics,
			heads: chain.clone(),
			blocks: chain,
		};
		Self { _dir: dir, db, signer, transactions: ProductTransactions::new(deps) }
	}

	fn prepare(
		&self,
		product: &str,
		request: HostCreateAndSubmitTransactionRequest,
	) -> Result<PreparedCall, HostCreateAndSubmitTransactionError> {
		block_on(self.transactions.prepare_call(&ProductId::for_test(product), request))
	}

	/// Prepares and registers `request` for `product`, as an approved call.
	fn hand_over(
		&self,
		product: &str,
		request: HostCreateAndSubmitTransactionRequest,
	) -> Result<(), HostCreateAndSubmitTransactionError> {
		let prepared = self.prepare(product, request)?;
		block_on(self.transactions.register_call(prepared))
	}

	fn submit(
		&self,
		product: &str,
		request: HostSubmitTransactionRequest,
	) -> Result<(), HostSubmitTransactionError> {
		block_on(self.transactions.register_signed(&ProductId::for_test(product), request))
	}

	fn group(&self, product: &str, group: &str) -> Result<DurableGroup, HostDurableGroupError> {
		block_on(self.transactions.query_group(&ProductId::for_test(product), group))
	}

	fn groups(&self, product: &str) -> Vec<ProductTransactionGroupId> {
		block_on(self.transactions.list_groups(&ProductId::for_test(product))).expect("listed")
	}

	/// How the ledger stores the only transaction: its status, why it failed and how many
	/// attempts were built.
	fn stored_transaction(&self) -> (String, Option<String>, u32) {
		let query = "SELECT status, failure_kind, attempts FROM durable_tx";
		let read = self.db.read(move |conn| {
			Ok(conn.query_row(query, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?)
		});
		block_on(read).expect("one transaction is stored")
	}

	/// Ends the ledger row of `product`'s `key` in `group` as abandoned.
	fn abandon(&self, product: &str, group: &str, key: &str) {
		let (product, group, key) = (product.to_owned(), group.to_owned(), key.to_owned());
		block_on(self.db.write(move |tx| {
			tx.execute(
				"UPDATE durable_tx SET status = 'FAILURE', failure_kind = 'ABANDONED'
				WHERE id = (SELECT tx FROM product_durable_tx
					WHERE product = ?1 AND group_id = ?2 AND key = ?3)",
				[product, group, key],
			)?;
			Ok(())
		}))
		.expect("the row is written");
	}
}

fn remark_call(group: &str, key: &str) -> HostCreateAndSubmitTransactionRequest {
	HostCreateAndSubmitTransactionRequest {
		name: DurableTransactionName { group: group.into(), key: key.into() },
		origin: TransactionOrigin::ProductAccount(account_id("myapp.dot", 0)),
		genesis_hash: GENESIS.0,
		call_data: REMARK_HI_CALL.to_vec(),
		retry_rules: RetryRules {
			max_retries: 1,
			deadline: None,
			retry_on: RetryableFailures { expired: true, rejected: true },
		},
	}
}

/// A remark signed by wallet 1's product account on the offline Asset Hub.
fn signed_remark() -> MortalExtrinsic {
	let extrinsics = offline_asset_hub();
	let signer = wallet_signer(1);
	let metadata = block_on(extrinsics.build_metadata(GENESIS)).expect("the metadata reads");
	let remark = DecodedCall::decode(&metadata, &REMARK_HI_CALL).expect("the remark decodes");
	let builder = extrinsics
		.build_mortal_extrinsic(GENESIS)
		.with_decoded_call(remark)
		.with_origin(&signer);
	block_on(builder.build()).expect("the remark builds")
}

fn signed_submission(group: &str, key: &str, transaction: Vec<u8>) -> HostSubmitTransactionRequest {
	HostSubmitTransactionRequest {
		name: DurableTransactionName { group: group.into(), key: key.into() },
		genesis_hash: GENESIS.0,
		transaction,
	}
}

/// The name is the product's idempotency key. A product that calls again
/// after a reload must not get a second transaction.
#[test]
fn a_name_used_twice_is_already_submitted() {
	let harness = Harness::new();
	harness
		.hand_over("myapp.dot", remark_call("group", "key"))
		.expect("the first is taken");

	let refused = harness.hand_over("myapp.dot", remark_call("group", "key"));

	assert_eq!(refused, Err(HostCreateAndSubmitTransactionError::AlreadySubmitted));
}

/// Two calls that both passed the checks before their confirmations register
/// one transaction, because the write checks the name again.
#[test]
fn of_two_racing_registrations_of_one_name_the_second_is_already_submitted() {
	let harness = Harness::new();
	let first = harness.prepare("myapp.dot", remark_call("group", "key")).expect("prepared");
	let second = harness.prepare("myapp.dot", remark_call("group", "key")).expect("prepared");
	block_on(harness.transactions.register_call(first)).expect("the first registers");

	let refused = block_on(harness.transactions.register_call(second));

	assert_eq!(refused, Err(HostCreateAndSubmitTransactionError::AlreadySubmitted));
}

/// The limit protects the user's fees and battery, and a terminal
/// transaction no longer counts against it.
#[test]
fn the_17th_live_transaction_is_refused_until_one_ends() {
	let harness = Harness::new();
	for key in 0..16 {
		harness
			.hand_over("myapp.dot", remark_call("group", &key.to_string()))
			.expect("taken");
	}

	let refused = harness.hand_over("myapp.dot", remark_call("group", "16"));
	harness.abandon("myapp.dot", "group", "0");
	let taken = harness.hand_over("myapp.dot", remark_call("group", "16"));

	assert_eq!(
		refused,
		Err(HostCreateAndSubmitTransactionError::TooManyLiveTransactions { limit: 16 })
	);
	assert_eq!(taken, Ok(()));
}

/// Another product's live transactions do not count against this one's
/// limit, and its names do not collide with this one's.
#[test]
fn products_do_not_share_names_or_limits() {
	let harness = Harness::new();
	for key in 0..16 {
		harness
			.hand_over("myapp.dot", remark_call("group", &key.to_string()))
			.expect("taken");
	}

	let taken = harness.hand_over("other.dot", remark_call("group", "0"));

	assert_eq!(taken, Ok(()));
}

/// The RFC requires that a product sees only its own groups.
#[test]
fn a_product_reads_none_of_another_products_groups() {
	let harness = Harness::new();
	harness.hand_over("myapp.dot", remark_call("group", "key")).expect("taken");

	assert_eq!(harness.group("other.dot", "group"), Err(HostDurableGroupError::GroupNotFound));
	assert_eq!(harness.groups("other.dot"), Vec::<ProductTransactionGroupId>::new());
}

/// A product lists its groups in the order it started them.
#[test]
fn groups_are_listed_by_their_first_transaction() {
	let harness = Harness::new();
	for (group, key) in [("second", "a"), ("first", "a"), ("second", "b")] {
		harness.hand_over("myapp.dot", remark_call(group, key)).expect("taken");
	}

	let expected = ["second", "first"].map(String::from);
	assert_eq!(harness.groups("myapp.dot"), expected);
}

/// The checks run in the RFC's order, so a taken name is reported before
/// the call is decoded.
#[test]
fn a_taken_name_is_refused_before_the_call_is_decoded() {
	let harness = Harness::new();
	harness.hand_over("myapp.dot", remark_call("group", "key")).expect("taken");
	let undecodable = HostCreateAndSubmitTransactionRequest {
		call_data: vec![0xff],
		..remark_call("group", "key")
	};

	let refused = harness.prepare("myapp.dot", undecodable).map(|_| ());

	assert_eq!(refused, Err(HostCreateAndSubmitTransactionError::AlreadySubmitted));
}

/// The chain is checked first, so a name is taken only on a chain the host
/// keeps calls on.
#[test]
fn the_chain_is_checked_before_the_name() {
	let harness = Harness::new();
	harness.hand_over("myapp.dot", remark_call("group", "key")).expect("taken");
	let elsewhere = HostCreateAndSubmitTransactionRequest {
		genesis_hash: [0x01; 32],
		..remark_call("group", "key")
	};

	let refused = harness.prepare("myapp.dot", elsewhere).map(|_| ());

	assert_eq!(refused, Err(HostCreateAndSubmitTransactionError::UnsupportedChain));
}

/// A product at its limit gets `TooManyLiveTransactions` before the call is
/// decoded.
#[test]
fn the_live_limit_is_checked_before_the_call_is_decoded() {
	let harness = Harness::new();
	for key in 0..16 {
		harness
			.hand_over("myapp.dot", remark_call("group", &key.to_string()))
			.expect("taken");
	}
	let undecodable = HostCreateAndSubmitTransactionRequest {
		call_data: vec![0xff],
		..remark_call("group", "16")
	};

	let refused = harness.prepare("myapp.dot", undecodable).map(|_| ());

	assert_eq!(
		refused,
		Err(HostCreateAndSubmitTransactionError::TooManyLiveTransactions { limit: 16 })
	);
}

/// The call is decoded before the request's fields are checked.
#[test]
fn the_call_is_decoded_before_the_name_is_checked() {
	let harness = Harness::new();
	let undecodable = HostCreateAndSubmitTransactionRequest {
		call_data: vec![0xff],
		..remark_call("a/b", "key")
	};

	let refused = harness.prepare("myapp.dot", undecodable).map(|_| ());

	assert_eq!(refused, Err(HostCreateAndSubmitTransactionError::FailedToDecode));
}

/// The core must not confirm or register bytes that are not a call.
#[test]
fn a_call_that_does_not_decode_is_refused() {
	let harness = Harness::new();
	let undecodable = HostCreateAndSubmitTransactionRequest {
		call_data: vec![0xff],
		..remark_call("group", "key")
	};

	let refused = harness.prepare("myapp.dot", undecodable).map(|_| ());

	assert_eq!(refused, Err(HostCreateAndSubmitTransactionError::FailedToDecode));
}

/// Without a signed-in wallet the origin has no account to sign with.
#[test]
fn a_call_without_a_session_is_denied() {
	let harness = Harness::new();
	harness.signer.switch_to(Session::SignedOut);

	let refused = harness.prepare("myapp.dot", remark_call("group", "key")).map(|_| ());

	assert_eq!(refused, Err(HostCreateAndSubmitTransactionError::PermissionDenied));
}

/// The era of the call had ended when the node saw it, for example because the device slept.
/// New bytes would be accepted, so this is an expiry and not a refusal. The retry rules of
/// the product tell the two apart.
#[test]
fn a_call_that_is_refused_after_its_era_counts_as_expired() {
	let hand_over_late = |retry_on: RetryableFailures| {
		// The call is born at block 4 and valid for 64 blocks.
		let chain = FakeChain::new(130, 140);
		let refusal = ValidationResult::Invalid(TransactionInvalid::BadProof);
		chain.state().validation = Ok(refusal);
		let harness = Harness::on_chain(chain);
		let mut call = remark_call("group", "key");
		call.retry_rules.retry_on = retry_on;
		harness.hand_over("myapp.dot", call).expect("the call is taken");
		harness
	};

	let retried = hand_over_late(RetryableFailures { expired: true, rejected: false });
	let waits_for_second_attempt = ("PENDING_SUBMISSION".to_owned(), None, 1);
	wait_until(
		|| retried.stored_transaction() == waits_for_second_attempt,
		"the call waits to be built again",
	);

	let not_retried = hand_over_late(RetryableFailures { expired: false, rejected: true });
	let expired = ("FAILURE".to_owned(), Some("EXPIRED".to_owned()), 1);
	wait_until(|| not_retried.stored_transaction() == expired, "the call has expired");
}

/// A signed transaction is one attempt the host tracks and never rebuilds.
#[test]
fn a_signed_transaction_reads_as_one_attempt() {
	let harness = Harness::new();
	let remark = signed_remark();

	harness
		.submit("myapp.dot", signed_submission("group", "key", remark.extrinsic.bytes().to_vec()))
		.expect("the transaction is taken");

	let expected = DurableTransactionState {
		key: "key".into(),
		status: DurableTransactionStatus::Pending,
		attempts: 1,
		tx_hash: Some(remark.extrinsic.hash().0),
	};
	let group = harness.group("myapp.dot", "group").expect("the group exists");
	assert_eq!(group.transactions, vec![expected]);
}

/// Bytes that are no transaction of the chain are never tracked.
#[test]
fn a_signed_transaction_that_does_not_decode_is_refused() {
	let harness = Harness::new();

	let refused = harness.submit("myapp.dot", signed_submission("group", "key", vec![0x04, 0x00]));

	assert_eq!(refused, Err(HostSubmitTransactionError::FailedToDecode));
}

/// A group that does not exist ends the subscription with its error.
#[test]
fn observing_a_missing_group_ends_with_group_not_found() {
	let harness = Harness::new();
	let product = ProductId::for_test("myapp.dot");
	let group_id = "group".to_owned();

	let items: Vec<_> = block_on(harness.transactions.observe_group(product, group_id).collect());

	assert_eq!(items, vec![Err(HostDurableGroupError::GroupNotFound)]);
}
