//! Logging Game host for the CLI.
//!
//! Reminders are accepted and logged but never held or fired: this exists to
//! make a Game product runnable headlessly, not to ring anything.

use truapi::{
	latest::{GameReminderPermission, GenericError, HostRemindNextGameResponse},
	platform::{GamePlatform, ProductContext},
};

/// A Game host that accepts every reminder and cancel, and asks the OS for
/// nothing.
pub struct CliGameHost;

#[async_trait::async_trait]
impl GamePlatform for CliGameHost {
	async fn schedule_game_reminder(
		&self,
		product: &ProductContext,
		starts_at: u64,
	) -> Result<HostRemindNextGameResponse, GenericError> {
		tracing::info!(
			product = %product.product_id,
			starts_at,
			"game reminder accepted"
		);
		Ok(HostRemindNextGameResponse {
			alarm: GameReminderPermission::NotAsked,
			notifications: GameReminderPermission::NotAsked,
			calendar: GameReminderPermission::NotAsked,
		})
	}

	async fn cancel_game_reminder(&self, product: &ProductContext) -> Result<(), GenericError> {
		tracing::info!(product = %product.product_id, "game reminder cancelled");
		Ok(())
	}
}
