use super::*;
use crate::v01::{BulletinAmount, BulletinAuthorization, BulletinState, DerivationIndex};

fn allocated_bulletin_state() -> v02::HostRequestResourceAllocationResponse {
	let authorization = BulletinAuthorization {
		expires_at: 201_600,
		caps: BulletinAmount { bytes: 8 << 20, transactions: 100 },
		stored_bytes: 4,
		renewed_bytes: 0,
		transactions: 1,
	};
	v02::HostRequestResourceAllocationResponse {
		outcomes: vec![
			v02::AllocationOutcome::Allocated(v02::AllocatedResource::BulletinAllowance(
				BulletinState { authorization: Some(authorization) },
			)),
			v02::AllocationOutcome::Rejected,
			v02::AllocationOutcome::NotAvailable,
		],
	}
}

#[test]
fn a_v01_request_asks_for_one_bulletin_allocation_without_a_target() {
	// v0.1 had no targets, so the upgrade must not invent one.
	let upgraded =
		HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest {
			resources: vec![
				v01::AllocatableResource::StatementStoreAllowance,
				v01::AllocatableResource::BulletinAllowance,
				v01::AllocatableResource::SmartContractAllowance(DerivationIndex::Index(3)),
				v01::AllocatableResource::AutoSigning,
			],
		})
		.into_latest();
	assert_eq!(
		upgraded,
		v02::HostRequestResourceAllocationRequest {
			resources: vec![
				v02::AllocatableResource::StatementStoreAllowance,
				v02::AllocatableResource::BulletinAllowance(None),
				v02::AllocatableResource::SmartContractAllowance(DerivationIndex::Index(3)),
				v02::AllocatableResource::AutoSigning,
			],
		}
	);
}

#[test]
fn a_request_without_a_target_reaches_a_v01_host_in_v01() {
	// A host that predates targets still serves one allocation per resource,
	// so a caller does not lose those hosts by using the latest types.
	let request = v02::HostRequestResourceAllocationRequest {
		resources: vec![
			v02::AllocatableResource::BulletinAllowance(None),
			v02::AllocatableResource::SmartContractAllowance(DerivationIndex::Index(3)),
		],
	};

	assert_eq!(
		HostRequestResourceAllocationRequest::from_latest(request, 1),
		HostRequestResourceAllocationRequest::V1(v01::HostRequestResourceAllocationRequest {
			resources: vec![
				v01::AllocatableResource::BulletinAllowance,
				v01::AllocatableResource::SmartContractAllowance(DerivationIndex::Index(3)),
			],
		})
	);
}

#[test]
fn a_request_with_a_target_is_never_sent_as_v01() {
	// v0.1 cannot express a target. Sent as a plain Bulletin allowance, the
	// request would claim once and report `Allocated` for a target nobody set.
	let request = v02::HostRequestResourceAllocationRequest {
		resources: vec![
			v02::AllocatableResource::StatementStoreAllowance,
			v02::AllocatableResource::BulletinAllowance(Some(BulletinAmount {
				bytes: 1 << 20,
				transactions: 4,
			})),
		],
	};

	assert_eq!(
		HostRequestResourceAllocationRequest::from_latest(request.clone(), 1),
		HostRequestResourceAllocationRequest::V2(request)
	);
}

#[test]
fn a_v01_caller_reads_an_allocation_without_its_data() {
	// A v0.1 client decodes `Allocated` as a unit variant, so the state the
	// host read for it has to be dropped, not sent.
	assert_eq!(
		HostRequestResourceAllocationResponse::from_latest(allocated_bulletin_state(), 1),
		HostRequestResourceAllocationResponse::V1(v01::HostRequestResourceAllocationResponse {
			outcomes: vec![
				v01::AllocationOutcome::Allocated,
				v01::AllocationOutcome::Rejected,
				v01::AllocationOutcome::NotAvailable,
			],
		})
	);
}

#[test]
fn a_v02_caller_reads_the_state_of_its_bulletin_allocation() {
	assert_eq!(
		HostRequestResourceAllocationResponse::from_latest(allocated_bulletin_state(), 2),
		HostRequestResourceAllocationResponse::V2(allocated_bulletin_state())
	);
}
