use super::*;
use crate::{chain_runtime::RuntimeFailure, runtime::personhood::PersonhoodProofError};

fn people_read_error(failure: RuntimeFailure) -> HonourError {
	let read = MembersReadError::Chain(StorageWatchError::Chain(failure));
	PersonhoodProofError::from(MembershipProofError::Read(read)).into()
}

/// A People connection that drops while the transaction is built is the
/// same outage as one during the earlier reads.
#[test]
fn unavailable_chain_during_build_unreachable() {
	let failure = RuntimeFailure::unavailable("chain_getHeader");
	let error = StatementAllowanceError::Extrinsic(ExtrinsicBuildError::Chain(failure));

	assert_eq!(HonourError::from(error), HonourError::Unreachable);
}

/// A People connection that drops while the person's ring is looked up is
/// an outage the product can retry, as it is during every other read.
#[test]
fn unavailable_chain_during_membership_lookup_unreachable() {
	let error = people_read_error(RuntimeFailure::unavailable("storage_read_keys_at"));

	assert_eq!(error, HonourError::Unreachable);
}

/// A failed `Members.Members` read names the storage key, which ends in the
/// person's member key. The product must not learn it before the user
/// consents.
#[test]
fn a_failed_membership_read_keeps_storage_keys_from_the_product() {
	let leaky = "expected a value or null for key 0x0102 at 0x03, the node left it out";
	let error = people_read_error(RuntimeFailure::host_failure("storage_watch", leaky));

	let reason = PEOPLE_MEMBERS_UNREADABLE.to_owned();
	assert_eq!(error, HonourError::HostFailure { reason });
}
