use super::*;
use crate::{
	host_internal::sso_messages::RingVrfError,
	runtime::{membership::MembersReadError, personhood::PersonhoodCollection},
};

fn signer_failure(error: RingVrfSignerError) -> StatementAllowanceError {
	PersonhoodProofError::Membership(MembershipProofError::Signer(error)).into()
}

/// The durable PGAS policy reads a missing key as "no personhood" and stops
/// retrying, so it must arrive as the slot error that policy matches on.
#[test]
fn a_missing_key_reaches_callers_as_no_collection_membership() {
	let error: StatementAllowanceError =
		PersonhoodProofError::NoKey { collection: PersonhoodCollection::People }.into();

	assert!(
		matches!(error, StatementAllowanceError::Slot(SlotError::NoCollectionMembership)),
		"{error:?}"
	);
}

/// Callers wait for a new session on an authority error, rather than give up
/// on the person.
#[test]
fn an_ended_session_reaches_callers_as_a_disconnected_wallet() {
	let error = signer_failure(RingVrfSignerError::SessionEnded);

	assert!(
		matches!(error, StatementAllowanceError::Authority(AuthorityError::Disconnected)),
		"{error:?}"
	);
}

/// A failed proof is the host's fault, not a sign the person lacks a ring.
#[test]
fn proof_failures_keep_their_proof_variant() {
	let failed = signer_failure(RingVrfSignerError::Vrf(RingVrfError::Unknown {
		reason: "the module did not load".to_string(),
	}));
	let too_short =
		signer_failure(RingVrfSignerError::InvalidProofLength { actual: 1, expected: 785 });

	assert!(
		matches!(
			failed,
			StatementAllowanceError::Proof(RingVrfSignerError::Vrf(RingVrfError::Unknown { .. }))
		),
		"{failed:?}"
	);
	assert!(
		matches!(
			too_short,
			StatementAllowanceError::Proof(RingVrfSignerError::InvalidProofLength {
				actual: 1,
				expected: 785
			})
		),
		"{too_short:?}"
	);
}

/// A ring that cannot be read is an outage the claim policy retries.
#[test]
fn a_ring_read_failure_stays_a_membership_error() {
	let ring_missing = MembersReadError::RingNotFound {
		collection: PersonhoodCollection::People.ring_collection(),
		ring_index: 3,
	};
	let error: StatementAllowanceError =
		PersonhoodProofError::Membership(MembershipProofError::Read(ring_missing)).into();

	assert!(
		matches!(
			error,
			StatementAllowanceError::Membership(MembershipProofError::Read(
				MembersReadError::RingNotFound { ring_index: 3, .. }
			))
		),
		"{error:?}"
	);
}
