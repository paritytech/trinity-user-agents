//! Fixtures shared by the pallet's tests.

use super::move_budget::{MoveBudget, MoveBudgetSource};
use crate::chain::StorageWatchError;

/// A move budget that never reads the chain.
pub struct FixedMoveBudget(pub MoveBudget);

#[async_trait::async_trait]
impl MoveBudgetSource for FixedMoveBudget {
	async fn current_budget(&self) -> Result<MoveBudget, StorageWatchError> {
		Ok(self.0)
	}
}
