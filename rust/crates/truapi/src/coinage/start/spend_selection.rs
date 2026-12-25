//! The value a spend takes: value that is not held back, and held-back value
//! only when the rest does not cover the amount and the policy allows it (A4).

use super::SpendRequest;
use crate::coinage::{
	ChainParams, HeldBackSpend, Snapshot,
	selection::{Forms, SelectError, SelectRequest, Selection, Want, select},
};

/// What B3 chose for a spend.
pub enum SpendSelection {
	/// These inputs cover it, and the spend may take them.
	Selected(Selection),
	/// It is covered only with held-back value, and the user has not confirmed
	/// that yet.
	AwaitsConfirmation {
		/// What the purse may take without held-back value, in cents.
		available: u64,
	},
}

/// Chooses the inputs of `spend`.
///
/// Held-back value is offered also while change is still being minted that would
/// cover the amount, as in both shipped wallets. Fails with the reason that would
/// remain after a confirmation, so the user is not asked for nothing.
pub fn select_for_spend(
	spend: &SpendRequest,
	view: &Snapshot,
	now: u64,
	params: &ChainParams,
) -> Result<SpendSelection, SelectError> {
	let without_held_back = request_without_held_back(spend);
	let available = match select(view, without_held_back, now, params) {
		Err(SelectError::InsufficientFunds { available }) => available,
		selected => return selected.map(SpendSelection::Selected),
	};
	let setting = held_back_setting(spend, view);
	if setting == HeldBackSpend::Never {
		return Err(SelectError::InsufficientFunds { available });
	}
	let with_held_back = SelectRequest { held_back: true, ..without_held_back };
	let selection = select(view, with_held_back, now, params)?;
	let is_allowed = setting == HeldBackSpend::Always || spend.confirmed;
	Ok(if is_allowed {
		SpendSelection::Selected(selection)
	} else {
		SpendSelection::AwaitsConfirmation { available }
	})
}

fn request_without_held_back(spend: &SpendRequest) -> SelectRequest {
	SelectRequest {
		purse: spend.from,
		want: Want::Amount(spend.amount),
		forms: Forms::Any,
		initiator: spend.initiator,
		held_back: false,
	}
}

/// Whether the policy lets the initiator of `spend` take held-back value. A move
/// between two purses never does.
fn held_back_setting(spend: &SpendRequest, view: &Snapshot) -> HeldBackSpend {
	spend
		.initiator
		.map_or(HeldBackSpend::Never, |initiator| view.policy().held_back_spend(initiator))
}
