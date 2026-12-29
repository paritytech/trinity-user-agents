//! The inputs that a spend takes. [`select_for_spend`] takes held-back value only when
//! the rest does not cover the amount and the policy allows it.

use super::SpendRequest;
use crate::coinage::{
	HeldBackSpend, Initiator, PrivacyPolicy,
	classification::WalletFacts,
	selection::{Forms, SelectError, SelectRequest, Selection, SpendKind, Want, select},
};

/// The inputs chosen for a spend.
pub enum SpendSelection {
	/// These inputs cover it, and the spend may take them.
	Selected(Selection),
	/// It is covered only with held-back value, and the user has not confirmed
	/// that yet.
	AwaitsConfirmation,
}

/// Chooses the inputs of `spend`.
///
/// Held-back value is offered also while change is still being minted that would
/// cover the amount, because nobody knows when that change can be spent. Fails also
/// without a confirmation when the spend would fail after one, so the user is not asked
/// in vain.
pub fn select_for_spend(
	spend: &SpendRequest,
	facts: WalletFacts<'_>,
) -> Result<SpendSelection, SelectError> {
	let without_held_back = request_without_held_back(spend);
	let available = match select(facts, without_held_back) {
		Ok(selection) => return Ok(SpendSelection::Selected(selection)),
		Err(SelectError::InsufficientFunds { available }) => available,
		Err(error @ (SelectError::ZeroAmount | SelectError::NoUnloadToken)) => return Err(error),
	};
	let setting = held_back_setting(spend.kind, facts.view.policy());
	if setting == HeldBackSpend::Never {
		return Err(SelectError::InsufficientFunds { available });
	}
	let with_held_back = SelectRequest { may_take_held_back: true, ..without_held_back };
	let selection = select(facts, with_held_back)?;
	let is_allowed = setting == HeldBackSpend::Always || spend.held_back_confirmed;
	Ok(if is_allowed {
		SpendSelection::Selected(selection)
	} else {
		SpendSelection::AwaitsConfirmation
	})
}

fn request_without_held_back(spend: &SpendRequest) -> SelectRequest {
	SelectRequest {
		purse: spend.from,
		want: Want::Amount(spend.amount),
		forms: Forms::Any,
		kind: spend.kind,
		may_take_held_back: false,
	}
}

/// Whether `policy` lets a spend of this kind take held-back value. A move between two
/// purses never does.
fn held_back_setting(kind: SpendKind, policy: &PrivacyPolicy) -> HeldBackSpend {
	match kind {
		SpendKind::User => policy.held_back_spend(Initiator::User),
		SpendKind::Product => policy.held_back_spend(Initiator::Product),
		SpendKind::PurseMove => HeldBackSpend::Never,
	}
}
