//! Versioned wrappers for [`ResourceAllocation`](crate::api::ResourceAllocation) methods.
//!
//! v0.2 lets a `BulletinAllowance` request carry a target, and makes
//! `Allocated` carry the data of the allocated resource. A v0.1 caller requests
//! one Bulletin allocation, which is exactly `BulletinAllowance(None)`, and
//! reads `Allocated` without data.

use crate::{
	v01, v02,
	versioned::{FromLatest, IntoLatest},
};

truapi_macros::versioned_type! {
	pub enum HostRequestResourceAllocationRequest {
		V1 => v01::HostRequestResourceAllocationRequest,
		V2 => v02::HostRequestResourceAllocationRequest,
	}
	pub enum HostRequestResourceAllocationResponse {
		V1 => v01::HostRequestResourceAllocationResponse,
		V2 => v02::HostRequestResourceAllocationResponse,
	}
	pub enum HostRequestResourceAllocationError {
		V1 => v01::ResourceAllocationError,
		V2 => v01::ResourceAllocationError,
	}
	pub enum HostResourceAllocationStateRequest { V1 => v01::HostResourceAllocationStateRequest }
	pub enum HostResourceAllocationStateResponse { V1 => v01::HostResourceAllocationStateResponse }
	pub enum HostResourceAllocationStateError { V1 => v01::ResourceAllocationError }
}

impl IntoLatest for HostRequestResourceAllocationRequest {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(v01::HostRequestResourceAllocationRequest { resources }) => {
				let resources: Vec<v02::AllocatableResource> =
					resources.into_iter().map(v02::AllocatableResource::from).collect();
				v02::HostRequestResourceAllocationRequest { resources }
			},
			Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostRequestResourceAllocationRequest {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 {
			return Self::V2(latest);
		}
		let resources: Option<Vec<v01::AllocatableResource>> =
			latest.resources.iter().map(v01_resource).collect();
		match resources {
			Some(resources) => Self::V1(v01::HostRequestResourceAllocationRequest { resources }),
			None => Self::V2(latest),
		}
	}
}

/// The v0.1 form of `resource`. A Bulletin allowance target has none.
fn v01_resource(resource: &v02::AllocatableResource) -> Option<v01::AllocatableResource> {
	Some(match resource {
		v02::AllocatableResource::StatementStoreAllowance => {
			v01::AllocatableResource::StatementStoreAllowance
		},
		v02::AllocatableResource::BulletinAllowance(None) => {
			v01::AllocatableResource::BulletinAllowance
		},
		v02::AllocatableResource::BulletinAllowance(Some(_)) => return None,
		v02::AllocatableResource::SmartContractAllowance(index) => {
			v01::AllocatableResource::SmartContractAllowance(index.clone())
		},
		v02::AllocatableResource::AutoSigning => v01::AllocatableResource::AutoSigning,
	})
}

impl From<v01::AllocatableResource> for v02::AllocatableResource {
	fn from(resource: v01::AllocatableResource) -> Self {
		match resource {
			v01::AllocatableResource::StatementStoreAllowance => Self::StatementStoreAllowance,
			v01::AllocatableResource::BulletinAllowance => Self::BulletinAllowance(None),
			v01::AllocatableResource::SmartContractAllowance(index) => {
				Self::SmartContractAllowance(index)
			},
			v01::AllocatableResource::AutoSigning => Self::AutoSigning,
		}
	}
}

// A v0.1 answer does not say which resource an `Allocated` is for. The
// dispatcher upgrades an answer only to downgrade it again for the same
// caller, so the placeholder never reaches a product.
impl IntoLatest for HostRequestResourceAllocationResponse {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(v01::HostRequestResourceAllocationResponse { outcomes }) => {
				let outcomes: Vec<v02::AllocationOutcome> = outcomes
					.into_iter()
					.map(|outcome| match outcome {
						v01::AllocationOutcome::Allocated => v02::AllocationOutcome::Allocated(
							v02::AllocatedResource::StatementStoreAllowance,
						),
						v01::AllocationOutcome::Rejected => v02::AllocationOutcome::Rejected,
						v01::AllocationOutcome::NotAvailable => {
							v02::AllocationOutcome::NotAvailable
						},
					})
					.collect();
				v02::HostRequestResourceAllocationResponse { outcomes }
			},
			Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostRequestResourceAllocationResponse {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 {
			return Self::V2(latest);
		}
		let outcomes: Vec<v01::AllocationOutcome> = latest
			.outcomes
			.into_iter()
			.map(|outcome| match outcome {
				v02::AllocationOutcome::Allocated(_) => v01::AllocationOutcome::Allocated,
				v02::AllocationOutcome::Rejected => v01::AllocationOutcome::Rejected,
				v02::AllocationOutcome::NotAvailable => v01::AllocationOutcome::NotAvailable,
			})
			.collect();
		Self::V1(v01::HostRequestResourceAllocationResponse { outcomes })
	}
}

impl IntoLatest for HostRequestResourceAllocationError {
	fn into_latest(self) -> Self::Latest {
		match self {
			Self::V1(latest) | Self::V2(latest) => latest,
		}
	}
}

impl FromLatest for HostRequestResourceAllocationError {
	fn from_latest(latest: Self::Latest, target: u8) -> Self {
		if target >= 2 { Self::V2(latest) } else { Self::V1(latest) }
	}
}

#[cfg(test)]
mod tests;
