//! What a signing host still answers on keys a change replaced, the same on
//! its own transport and on one a host runs itself.
//!
//! Only the change that made the current keys gets its answer again, so a
//! pairing host whose answer was lost still completes it; a few resends in a
//! row are answered, since the first of them usually follows the replaced
//! keys' `Disconnected` within seconds. Any other change is refused as
//! [`RotateSessionError::Replaced`], once per request. Both are bounded, so a
//! copy of the replaced keys cannot spend the wallet's statement allowance
//! without limit.

use std::collections::HashSet;

use crate::host_internal::sso_messages::{RotateSessionError, RotateSessionResponse};

/// Resends of the same change answered in a row before the allowance refills.
const SAME_CHANGE_RESENDS: u32 = 4;

/// Seconds after which one more resend of the same change is answered.
const SAME_CHANGE_RESEND_REFILL_SECS: u64 = 150;

/// Other changes of replaced keys refused at most, each once.
pub const MAX_REFUSED_CHANGES: usize = 64;

/// What one replaced key has been answered so far.
#[derive(Debug, Default)]
pub struct ReplacedKeyAnswers {
	/// Resends of the same change still answered; `None` until the first.
	same_change: Option<ResendAllowance>,
	/// Request ids of the other changes refused.
	refused: HashSet<String>,
}

impl ReplacedKeyAnswers {
	/// The answer to a change sent under `request_id` at `now`, which is the
	/// change that replaced these keys when `same_change`; `None` when it gets
	/// no answer.
	pub fn answer(
		&mut self,
		request_id: &str,
		same_change: bool,
		now: u64,
	) -> Option<RotateSessionResponse> {
		if same_change {
			return self.take_resend(now).then_some(Ok(()));
		}
		if self.refused.len() >= MAX_REFUSED_CHANGES || !self.refused.insert(request_id.to_string())
		{
			return None;
		}
		Some(Err(RotateSessionError::Replaced))
	}

	/// Whether one more resend of the same change is answered at `now`.
	fn take_resend(&mut self, now: u64) -> bool {
		let allowance = self
			.same_change
			.get_or_insert(ResendAllowance { left: SAME_CHANGE_RESENDS, refilled_at: now });
		let elapsed = now.saturating_sub(allowance.refilled_at);
		let refills = elapsed / SAME_CHANGE_RESEND_REFILL_SECS;
		if refills > 0 {
			let refills = u32::try_from(refills).unwrap_or(u32::MAX);
			allowance.left = allowance.left.saturating_add(refills).min(SAME_CHANGE_RESENDS);
			allowance.refilled_at = now - elapsed % SAME_CHANGE_RESEND_REFILL_SECS;
		}
		if allowance.left == 0 {
			return false;
		}
		allowance.left -= 1;
		true
	}
}

/// Resends of the same change still answered.
#[derive(Debug)]
struct ResendAllowance {
	/// Resends answered before the next refill.
	left: u32,
	/// When `left` was last refilled.
	refilled_at: u64,
}

#[cfg(test)]
mod tests;
