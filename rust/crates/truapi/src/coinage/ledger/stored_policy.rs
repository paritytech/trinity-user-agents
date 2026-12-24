//! The user's privacy policy as the ledger stores it.

use core::time::Duration;

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, Transaction};

use super::settings::{read_setting, write_setting};
use crate::{
	coinage::{HeldBackSpend, PrivacyPolicy, ReadyRule, RecycleAge},
	store::DbError,
};

/// The setting that holds the policy.
const POLICY: &str = "policy";

/// Replaces the stored policy. Nothing else stored changes with it
/// (invariant 1).
pub fn set_policy(tx: &Transaction<'_>, policy: &PrivacyPolicy) -> Result<(), DbError> {
	write_setting(tx, POLICY, &StoredPolicy::from(policy))
}

/// The policy as stored: durations in seconds.
#[derive(Encode, Decode)]
struct StoredPolicy {
	ready_when: Vec<StoredReadyRule>,
	recycle_at: StoredRecycleAge,
	max_unavailable_share: u8,
	held_back_for_user: u8,
	held_back_for_products: u8,
	move_through_recycler: bool,
}

#[derive(Encode, Decode)]
enum StoredReadyRule {
	RingFill(u8),
	SharedTime { seconds: u64, members: u32 },
}

#[derive(Encode, Decode)]
enum StoredRecycleAge {
	Age(u32),
	CutoffDividedBy(u32),
}

impl From<&ReadyRule> for StoredReadyRule {
	fn from(rule: &ReadyRule) -> Self {
		match *rule {
			ReadyRule::RingFill(percent) => Self::RingFill(percent),
			ReadyRule::SharedTime { time, members } => {
				Self::SharedTime { seconds: time.as_secs(), members }
			},
		}
	}
}

impl From<StoredReadyRule> for ReadyRule {
	fn from(stored: StoredReadyRule) -> Self {
		match stored {
			StoredReadyRule::RingFill(percent) => Self::RingFill(percent),
			StoredReadyRule::SharedTime { seconds, members } => {
				Self::SharedTime { time: Duration::from_secs(seconds), members }
			},
		}
	}
}

impl From<&PrivacyPolicy> for StoredPolicy {
	fn from(policy: &PrivacyPolicy) -> Self {
		let held_back = |setting: HeldBackSpend| match setting {
			HeldBackSpend::Never => 0,
			HeldBackSpend::AfterConfirmation => 1,
			HeldBackSpend::Always => 2,
		};
		Self {
			ready_when: policy.ready_when.iter().map(StoredReadyRule::from).collect(),
			recycle_at: match policy.recycle_at {
				RecycleAge::Age(age) => StoredRecycleAge::Age(age),
				RecycleAge::CutoffDividedBy(divisor) => StoredRecycleAge::CutoffDividedBy(divisor),
			},
			max_unavailable_share: policy.max_unavailable_share,
			held_back_for_user: held_back(policy.held_back_for_user),
			held_back_for_products: held_back(policy.held_back_for_products),
			move_through_recycler: policy.move_through_recycler,
		}
	}
}

impl From<StoredPolicy> for PrivacyPolicy {
	fn from(stored: StoredPolicy) -> Self {
		let held_back = |code: u8| match code {
			0 => HeldBackSpend::Never,
			1 => HeldBackSpend::AfterConfirmation,
			_ => HeldBackSpend::Always,
		};
		Self {
			ready_when: stored.ready_when.into_iter().map(ReadyRule::from).collect(),
			recycle_at: match stored.recycle_at {
				StoredRecycleAge::Age(age) => RecycleAge::Age(age),
				StoredRecycleAge::CutoffDividedBy(divisor) => RecycleAge::CutoffDividedBy(divisor),
			},
			max_unavailable_share: stored.max_unavailable_share,
			held_back_for_user: held_back(stored.held_back_for_user),
			held_back_for_products: held_back(stored.held_back_for_products),
			move_through_recycler: stored.move_through_recycler,
		}
	}
}

/// The stored policy; the *Fastest* preset until the first start stores one.
pub fn read_policy(conn: &Connection) -> Result<PrivacyPolicy, DbError> {
	let stored: Option<StoredPolicy> = read_setting(conn, POLICY)?;
	Ok(stored.map_or_else(PrivacyPolicy::fastest, PrivacyPolicy::from))
}
