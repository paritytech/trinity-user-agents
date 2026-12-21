//! The statement-store and PGAS budgets of each personhood collection.
//!
//! A person can hold membership in more than one collection, and each one is a
//! separate alias space with its own slot budget: aliases are derived from
//! collection-specific entropy, so the same `(period, seq)` in two collections
//! is two distinct storage entries. Capacity is therefore the sum over the
//! collections a device can prove membership in, which is why the allowance
//! path takes a collection rather than assuming one.

use super::{StatementAllowanceError, extension::Metadata, rpc::RpcClient, view};
use crate::runtime::personhood::PersonhoodCollection;

impl PersonhoodCollection {
	/// The `Resources` view function returning StatementStore slots per period
	/// for this collection.
	pub fn slots_per_period_view(self) -> &'static str {
		match self {
			Self::People => "get_stmt_store_slots_per_period",
			Self::LitePeople => "get_lite_stmt_store_slots_per_period",
		}
	}

	/// The `Pgas` constant bounding claims per period for this collection.
	pub fn pgas_claims_per_period_constant(self) -> &'static str {
		match self {
			Self::People => "MaxClaimsPerPeriodPerPerson",
			Self::LitePeople => "MaxClaimsPerPeriodPerLitePerson",
		}
	}

	/// Whether this chain exposes a StatementStore slot budget for this collection.
	pub fn is_supported(self, metadata: &Metadata) -> bool {
		view::supports_resource_u32(metadata, self.slots_per_period_view())
	}

	/// Max StatementStore slots per period for this collection.
	pub async fn slots_per_period(
		self,
		rpc: &RpcClient,
		metadata: &Metadata,
	) -> Result<u32, StatementAllowanceError> {
		view::read_resource_u32(rpc, metadata, self.slots_per_period_view()).await
	}
}

#[cfg(test)]
mod tests;
